use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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

    println!("[2/3] Creating UEFI bootable disk image...");
    bootloader::UefiBoot::new(&kernel_elf)
        .create_disk_image(&uefi_img)
        .expect("failed to create UEFI disk image");

    println!("[3/3] Creating BIOS bootable disk image...");
    bootloader::BiosBoot::new(&kernel_elf)
        .create_disk_image(&bios_img)
        .expect("failed to create BIOS disk image");

    print_artifact(&uefi_img, "UEFI");
    print_artifact(&bios_img, "BIOS");

    let bios_wsl = to_wsl_path(&bios_img);
    let uefi_wsl = to_wsl_path(&uefi_img);

    println!("\nBoot with QEMU (Native):");
    println!(
        "  BIOS: qemu-system-x86_64 -drive format=raw,file=\"{}\" -serial stdio -m 256M",
        bios_img.display()
    );
    println!(
        "  UEFI: qemu-system-x86_64 -bios <OVMF.fd> -drive format=raw,file=\"{}\" -serial stdio -m 256M",
        uefi_img.display()
    );
    println!("\nBoot with QEMU (WSL Ubuntu-22.04):");
    println!(
        "  BIOS: wsl -d Ubuntu-22.04 -- qemu-system-x86_64 -drive format=raw,file={} -display none -serial stdio -no-reboot -m 256M",
        bios_wsl
    );
    println!(
        "  UEFI: wsl -d Ubuntu-22.04 -- qemu-system-x86_64 -bios /usr/share/ovmf/OVMF.fd -drive format=raw,file={} -display none -serial stdio -no-reboot -m 256M",
        uefi_wsl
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
            cmd.arg("-drive")
                .arg(format!("format=raw,file={}", img.display()))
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
                .arg(format!("format=raw,file={}", wsl_img))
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
