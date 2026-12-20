use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;

const DATA_DISK_BYTES: u64 = 16 * 1024 * 1024; // 16 MiB persistent ATA OnyxFS image

fn main() {
    let args: Vec<String> = env::args().collect();
    let should_run = args.iter().any(|a| a == "--run");
    let headless = args.iter().any(|a| a == "--headless");
    let use_uefi = args.iter().any(|a| a == "--uefi");

    let builder_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root_dir = builder_dir
        .parent()
        .expect("builder directory must have a parent");
    let kernel_dir = root_dir.join("kernel");
    let dist_dir = root_dir.join("dist");

    fs::create_dir_all(&dist_dir).expect("failed to create dist directory");

    println!("[1/3] Building bare-metal kernel (x86_64-unknown-none, release)...");
    let status = Command::new("cargo")
        .current_dir(&kernel_dir)
        .args(["build", "--release", "--target", "x86_64-unknown-none"])
        .status()
        .expect("failed to execute cargo build for kernel");

    if !status.success() {
        eprintln!("Error: kernel build failed with status {}", status);
        std::process::exit(status.code().unwrap_or(1));
    }

    let kernel_elf = kernel_dir
        .join("target")
        .join("x86_64-unknown-none")
        .join("release")
        .join("onyx-kernel");

    if !kernel_elf.exists() {
        eprintln!("Error: kernel ELF not found at {}", kernel_elf.display());
        std::process::exit(1);
    }

    let uefi_img = dist_dir.join("onyx-uefi.img");
    let bios_img = dist_dir.join("onyx-bios.img");
    let data_img = dist_dir.join("onyx-data.img");

    println!("[2/3] Creating UEFI bootable disk image...");
    bootloader::UefiBoot::new(&kernel_elf)
        .create_disk_image(&uefi_img)
        .expect("failed to create UEFI disk image");

    println!("[3/3] Creating BIOS bootable disk image...");
    bootloader::BiosBoot::new(&kernel_elf)
        .create_disk_image(&bios_img)
        .expect("failed to create BIOS disk image");

    if !data_img.exists() {
        let f = File::create(&data_img).expect("failed to create onyx-data.img");
        f.set_len(DATA_DISK_BYTES)
            .expect("failed to size onyx-data.img");
    }

    print_artifact(&uefi_img, "UEFI");
    print_artifact(&bios_img, "BIOS");
    print_artifact(&data_img, "DATA");

    let bios_wsl = to_wsl_path(&bios_img);
    let uefi_wsl = to_wsl_path(&uefi_img);
    let data_wsl = to_wsl_path(&data_img);

    println!("\nBoot with QEMU (WSL Ubuntu-22.04):");
    println!(
        "  BIOS: wsl -d Ubuntu-22.04 -- qemu-system-x86_64 -drive format=raw,file={},index=0,media=disk -drive format=raw,file={},index=1,media=disk -netdev user,id=net0 -device e1000,netdev=net0 -display none -serial stdio -no-reboot -m 256M",
        bios_wsl, data_wsl
    );
    println!(
        "  UEFI: wsl -d Ubuntu-22.04 -- qemu-system-x86_64 -bios /usr/share/ovmf/OVMF.fd -drive format=raw,file={},index=0,media=disk -drive format=raw,file={},index=1,media=disk -netdev user,id=net0 -device e1000,netdev=net0 -display none -serial stdio -no-reboot -m 256M",
        uefi_wsl, data_wsl
    );

    if should_run {
        let img = if use_uefi { &uefi_img } else { &bios_img };
        let wsl_img = if use_uefi { &uefi_wsl } else { &bios_wsl };

        let native_ok = Command::new("qemu-system-x86_64")
            .arg("--version")
            .status()
            .map(|s| s.success())
            .unwrap_or(false);

        let status = if native_ok {
            println!("\nLaunching native qemu-system-x86_64 with {}...", img.display());
            let mut cmd = Command::new("qemu-system-x86_64");
            if use_uefi {
                let ovmf_path = std::env::var("OVMF_PATH")
                    .ok()
                    .filter(|p| Path::new(p).exists())
                    .or_else(|| {
                        [
                            "/usr/share/ovmf/OVMF.fd",
                            "/usr/share/OVMF/OVMF_CODE.fd",
                            "/usr/share/edk2/x64/OVMF.fd",
                        ]
                        .into_iter()
                        .find(|p| Path::new(p).exists())
                        .map(String::from)
                    });
                match ovmf_path {
                    Some(p) => {
                        cmd.args(["-bios", &p]);
                    }
                    None => {
                        eprintln!(
                            "OVMF firmware not found for native --uefi run. Set OVMF_PATH to your OVMF.fd file."
                        );
                        std::process::exit(1);
                    }
                }
            }
            cmd.arg("-drive")
                .arg(format!("format=raw,file={},index=0,media=disk", img.display()))
                .arg("-drive")
                .arg(format!("format=raw,file={},index=1,media=disk", data_img.display()))
                .args(["-netdev", "user,id=net0", "-device", "e1000,netdev=net0"])
                .arg("-serial")
                .arg("stdio")
                .arg("-no-reboot")
                .arg("-m")
                .arg("256M");
            if headless {
                cmd.arg("-display").arg("none");
            }
            cmd.status()
        } else {
            println!("\nLaunching WSL Ubuntu-22.04 qemu-system-x86_64 with {}...", wsl_img);
            let mut cmd = Command::new("wsl");
            cmd.args(["-d", "Ubuntu-22.04", "--", "qemu-system-x86_64"]);
            if use_uefi {
                cmd.args(["-bios", "/usr/share/ovmf/OVMF.fd"]);
            }
            cmd.arg("-drive")
                .arg(format!("format=raw,file={},index=0,media=disk", wsl_img))
                .arg("-drive")
                .arg(format!("format=raw,file={},index=1,media=disk", data_wsl))
                .args(["-netdev", "user,id=net0", "-device", "e1000,netdev=net0"])
                .arg("-serial")
                .arg("stdio")
                .arg("-no-reboot")
                .arg("-m")
                .arg("256M");
            if headless {
                cmd.arg("-display").arg("none");
            }
            cmd.status()
        };

        match status {
            Ok(s) => std::process::exit(s.code().unwrap_or(0)),
            Err(e) => {
                eprintln!("Could not launch QEMU: {}", e);
                std::process::exit(1);
            }
        }
    }
}

fn to_wsl_path(path: &Path) -> String {
    let s = path.display().to_string();
    if s.len() >= 3 && s.as_bytes()[1] == b':' {
        let drive = (s.as_bytes()[0] as char).to_ascii_lowercase();
        let rest = s[2..].replace('\\', "/");
        format!("/mnt/{}{}", drive, rest)
    } else {
        s.replace('\\', "/")
    }
}

fn print_artifact(path: &Path, label: &str) {
    let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let mib = size as f64 / (1024.0 * 1024.0);
    println!(
        "  [ OK ] {:<4} {} ({:.2} MiB / {} bytes)",
        label,
        path.display(),
        mib,
        size
    );
}
