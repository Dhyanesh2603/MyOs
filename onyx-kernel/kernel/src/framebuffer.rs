use alloc::string::String;
use alloc::vec::Vec;
use bootloader_api::info::{FrameBuffer, FrameBufferInfo, PixelFormat};
use core::fmt::{self, Write};
use font8x8::{UnicodeFonts, BASIC_FONTS};
use spin::Mutex;
use x86_64::instructions::interrupts;

pub const GLYPH_SIZE: usize = 8;
pub const LINE_SPACING: usize = 3;
pub const CELL_HEIGHT: usize = GLYPH_SIZE + LINE_SPACING;
pub const BORDER_PADDING: usize = 12;
pub const STATUS_BAR_HEIGHT: usize = 24;
pub const CONSOLE_TOP: usize = STATUS_BAR_HEIGHT + 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

pub const COLOR_OBSIDIAN_BG: Rgb = Rgb::new(0x08, 0x09, 0x0A);
pub const COLOR_SURFACE: Rgb = Rgb::new(0x11, 0x12, 0x15);
pub const COLOR_CRISP_FG: Rgb = Rgb::new(0xF7, 0xF8, 0xF8);
pub const COLOR_MUTED: Rgb = Rgb::new(0x8C, 0x90, 0x99);
pub const COLOR_COBALT: Rgb = Rgb::new(0x5E, 0x6A, 0xD2);
pub const COLOR_EMERALD: Rgb = Rgb::new(0x10, 0xB9, 0x81);
pub const COLOR_AMBER: Rgb = Rgb::new(0xF5, 0x9E, 0x0B);
pub const COLOR_ROSE: Rgb = Rgb::new(0xF4, 0x3F, 0x5E);
pub const COLOR_MATRIX_FG: Rgb = Rgb::new(0x34, 0xD3, 0x99);
pub const COLOR_MATRIX_BG: Rgb = Rgb::new(0x03, 0x0A, 0x06);

pub static WRITER: Mutex<Option<FrameBufferWriter>> = Mutex::new(None);
static CAPTURE_BUF: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub struct FrameBufferWriter {
    framebuffer: &'static mut [u8],
    info: FrameBufferInfo,
    x_pos: usize,
    y_pos: usize,
    fg: Rgb,
    bg: Rgb,
}

impl FrameBufferWriter {
    pub fn new(buffer: &'static mut [u8], info: FrameBufferInfo) -> Self {
        let mut writer = Self {
            framebuffer: buffer,
            info,
            x_pos: BORDER_PADDING,
            y_pos: CONSOLE_TOP,
            fg: COLOR_CRISP_FG,
            bg: COLOR_OBSIDIAN_BG,
        };
        writer.clear();
        writer.draw_status_bar("--:--:-- UTC", "RAM --", 0);
        writer
    }

    pub fn set_color(&mut self, fg: Rgb, bg: Rgb) {
        self.fg = fg;
        self.bg = bg;
    }

    pub fn set_fg(&mut self, fg: Rgb) {
        self.fg = fg;
    }

    pub fn fg(&self) -> Rgb {
        self.fg
    }

    pub fn clear(&mut self) {
        self.x_pos = BORDER_PADDING;
        self.y_pos = CONSOLE_TOP;
        self.fill_rect(
            0,
            STATUS_BAR_HEIGHT,
            self.info.width,
            self.info.height.saturating_sub(STATUS_BAR_HEIGHT),
            self.bg,
        );
    }

    /// Zero-allocation pinned top status bar (safe to call before kernel heap init).
    pub fn draw_status_bar(&mut self, time_str: &str, mem_str: &str, ticks: u64) {
        let w = self.info.width;
        self.fill_rect(0, 0, w, STATUS_BAR_HEIGHT - 1, COLOR_SURFACE);
        self.fill_rect(0, STATUS_BAR_HEIGHT - 1, w, 1, COLOR_COBALT);

        let y = (STATUS_BAR_HEIGHT - 1 - GLYPH_SIZE) / 2;
        self.draw_text_at(BORDER_PADDING, y, "ONYX KERNEL v2.0.0", COLOR_CRISP_FG, COLOR_SURFACE);
        self.draw_text_at(BORDER_PADDING + 20 * GLYPH_SIZE, y, mem_str, COLOR_EMERALD, COLOR_SURFACE);

        let mut buf = [0u8; 64];
        let mut idx = 0usize;
        for b in time_str.bytes() {
            if idx < buf.len() {
                buf[idx] = b;
                idx += 1;
            }
        }
        for &b in b" | T:" {
            if idx < buf.len() {
                buf[idx] = b;
                idx += 1;
            }
        }
        let mut tick_buf = [0u8; 20];
        let mut t = ticks;
        let mut t_len = 0usize;
        if t == 0 {
            tick_buf[0] = b'0';
            t_len = 1;
        } else {
            while t > 0 && t_len < tick_buf.len() {
                tick_buf[t_len] = b'0' + (t % 10) as u8;
                t /= 10;
                t_len += 1;
            }
        }
        for i in (0..t_len).rev() {
            if idx < buf.len() {
                buf[idx] = tick_buf[i];
                idx += 1;
            }
        }
        let right_label = core::str::from_utf8(&buf[..idx]).unwrap_or("");
        let right_w = right_label.len() * GLYPH_SIZE;
        if w > right_w + BORDER_PADDING + 34 * GLYPH_SIZE {
            self.draw_text_at(w - right_w - BORDER_PADDING, y, right_label, COLOR_MUTED, COLOR_SURFACE);
        }
    }

    pub fn draw_graphics_demo(&mut self) {
        let top = CONSOLE_TOP + 6;
        let w = self.info.width;
        let h = self.info.height;
        if w < 320 || h < 240 {
            return;
        }
        self.clear();

        let box_x = BORDER_PADDING + 8;
        let box_w = w.saturating_sub((BORDER_PADDING + 8) * 2);
        let box_h = h.saturating_sub(top + 28).min(240);
        self.fill_rect(box_x, top, box_w, box_h, COLOR_SURFACE);
        self.draw_rect_outline(box_x, top, box_w, box_h, COLOR_COBALT);

        self.draw_text_at(
            box_x + 14,
            top + 12,
            "ONYX FRAMEBUFFER GRAPHICS ENGINE v1.0.0 (RAW PIXEL OUTPUT)",
            COLOR_CRISP_FG,
            COLOR_SURFACE,
        );

        let spec_x = box_x + 14;
        let spec_y = top + 34;
        let spec_w = box_w.saturating_sub(28);
        let spec_h = 44;
        for dx in 0..spec_w {
            let t = (dx * 255) / spec_w.max(1);
            let color = Rgb::new(
                t as u8,
                ((dx * 160) / spec_w.max(1) + 40).min(255) as u8,
                (255 - t) as u8,
            );
            self.fill_rect(spec_x + dx, spec_y, 1, spec_h, color);
        }
        self.draw_rect_outline(spec_x, spec_y, spec_w, spec_h, COLOR_CRISP_FG);

        let bar_y = spec_y + spec_h + 24;
        let labels = [
            ("CPU   ", 180usize, COLOR_COBALT),
            ("MEM   ", 130usize, COLOR_EMERALD),
            ("HEAP  ", 96usize, COLOR_AMBER),
            ("NET   ", 160usize, COLOR_ROSE),
        ];
        for (i, (label, len, color)) in labels.iter().enumerate() {
            let ry = bar_y + i * 24;
            if ry + 14 >= top + box_h {
                break;
            }
            self.draw_text_at(spec_x, ry + 2, label, COLOR_MUTED, COLOR_SURFACE);
            let max_bar = spec_w.saturating_sub(80);
            let bar_len = (*len).min(max_bar);
            self.fill_rect(spec_x + 60, ry, max_bar, 12, COLOR_OBSIDIAN_BG);
            self.fill_rect(spec_x + 60, ry, bar_len, 12, *color);
            self.draw_rect_outline(spec_x + 60, ry, max_bar, 12, COLOR_MUTED);
        }

        self.x_pos = BORDER_PADDING;
        self.y_pos = top + box_h + 10;
    }

    pub fn print_banner(&mut self) {
        let saved_fg = self.fg;
        let saved_bg = self.bg;
        self.fg = COLOR_COBALT;
        let lines = [
            "  ___  _   ___   ____  __   _  _______ ____  _   _ _____ _     ",
            " / _ \\| \\ | \\ \\ / /\\ \\/ /  | |/ / ____|  _ \\| \\ | | ____| |    ",
            "| | | |  \\| |\\ V /  \\  /   | ' /|  _| | |_) |  \\| |  _| | |    ",
            "| |_| | |\\  | | |   /  \\   | . \\| |___|  _ <| |\\  | |___| |___ ",
            " \\___/|_| \\_| |_|  /_/\\_\\  |_|\\_\\_____|_| \\_\\_| \\_|_____|_____|",
        ];
        for line in &lines {
            let _ = self.write_str(line);
            self.newline();
        }
        self.fg = COLOR_MUTED;
        let width = self.info.width;
        let height = self.info.height;
        let format = self.info.pixel_format;
        let _ = writeln!(
            self,
            "  Onyx Kernel v2.0.0  |  x86_64 Bare-Metal  |  {}x{} {:?}",
            width, height, format
        );
        self.fg = COLOR_COBALT;
        let _ = writeln!(
            self,
            "  -------------------------------------------------------------"
        );
        self.newline();
        self.fg = saved_fg;
        self.bg = saved_bg;
    }

    fn encode_pixel(&self, color: Rgb) -> [u8; 4] {
        match self.info.pixel_format {
            PixelFormat::Rgb => [color.r, color.g, color.b, 0],
            PixelFormat::Bgr => [color.b, color.g, color.r, 0],
            PixelFormat::U8 => {
                let gray =
                    ((color.r as u16 * 30 + color.g as u16 * 59 + color.b as u16 * 11) / 100) as u8;
                [gray, gray, gray, 0]
            }
            _ => [color.r, color.g, color.b, 0],
        }
    }

    #[inline]
    fn write_raw_pixel(&mut self, offset: usize, encoded: &[u8; 4]) {
        let bpp = self.info.bytes_per_pixel.min(4);
        if offset + bpp <= self.framebuffer.len() {
            self.framebuffer[offset..offset + bpp].copy_from_slice(&encoded[..bpp]);
        }
    }

    fn fill_rect(&mut self, x0: usize, y0: usize, w: usize, h: usize, color: Rgb) {
        let encoded = self.encode_pixel(color);
        let bpp = self.info.bytes_per_pixel;
        let stride = self.info.stride;
        let max_x = (x0 + w).min(self.info.width);
        let max_y = (y0 + h).min(self.info.height);

        for y in y0..max_y {
            let row_start = y * stride * bpp;
            for x in x0..max_x {
                self.write_raw_pixel(row_start + x * bpp, &encoded);
            }
        }
    }

    fn draw_rect_outline(&mut self, x0: usize, y0: usize, w: usize, h: usize, color: Rgb) {
        if w == 0 || h == 0 {
            return;
        }
        self.fill_rect(x0, y0, w, 1, color);
        self.fill_rect(x0, y0 + h - 1, w, 1, color);
        self.fill_rect(x0, y0, 1, h, color);
        self.fill_rect(x0 + w - 1, y0, 1, h, color);
    }

    fn draw_text_at(&mut self, mut x: usize, y: usize, s: &str, fg: Rgb, bg: Rgb) {
        let fg_enc = self.encode_pixel(fg);
        let bg_enc = self.encode_pixel(bg);
        let bpp = self.info.bytes_per_pixel;
        let stride = self.info.stride;

        for c in s.chars() {
            if x + GLYPH_SIZE > self.info.width {
                break;
            }
            let glyph = BASIC_FONTS
                .get(c)
                .or_else(|| BASIC_FONTS.get('?'))
                .unwrap_or([0; 8]);
            for (row, byte) in glyph.iter().enumerate() {
                let py = y + row;
                if py >= self.info.height {
                    break;
                }
                let row_start = py * stride * bpp;
                for col in 0..GLYPH_SIZE {
                    let px = x + col;
                    if px >= self.info.width {
                        break;
                    }
                    let enc = if (byte >> col) & 1 != 0 { &fg_enc } else { &bg_enc };
                    self.write_raw_pixel(row_start + px * bpp, enc);
                }
            }
            x += GLYPH_SIZE;
        }
    }

    fn scroll_up(&mut self) {
        let bpp = self.info.bytes_per_pixel;
        let row_bytes = self.info.stride * bpp;
        let shift_rows = CELL_HEIGHT;
        let region_start = CONSOLE_TOP * row_bytes;
        let src_start = (CONSOLE_TOP + shift_rows) * row_bytes;
        let total_bytes = (self.info.height * row_bytes).min(self.framebuffer.len());

        if src_start < total_bytes && region_start < src_start {
            self.framebuffer.copy_within(src_start..total_bytes, region_start);
        }

        let clear_start_y = self.info.height.saturating_sub(shift_rows + BORDER_PADDING);
        self.fill_rect(
            0,
            clear_start_y,
            self.info.width,
            self.info.height.saturating_sub(clear_start_y),
            self.bg,
        );

        if self.y_pos >= CONSOLE_TOP + shift_rows {
            self.y_pos -= shift_rows;
        } else {
            self.y_pos = CONSOLE_TOP;
        }
    }

    fn newline(&mut self) {
        self.y_pos += CELL_HEIGHT;
        self.x_pos = BORDER_PADDING;
        if self.y_pos + GLYPH_SIZE + BORDER_PADDING > self.info.height {
            self.scroll_up();
        }
    }

    fn backspace(&mut self) {
        if self.x_pos >= BORDER_PADDING + GLYPH_SIZE {
            self.x_pos -= GLYPH_SIZE;
            self.fill_rect(self.x_pos, self.y_pos, GLYPH_SIZE, GLYPH_SIZE, self.bg);
        }
    }

    fn write_char(&mut self, c: char) {
        match c {
            '\n' => self.newline(),
            '\r' => self.x_pos = BORDER_PADDING,
            '\x08' => self.backspace(),
            '\t' => {
                for _ in 0..4 {
                    self.write_char(' ');
                }
            }
            c => {
                if self.x_pos + GLYPH_SIZE + BORDER_PADDING > self.info.width {
                    self.newline();
                }
                if self.y_pos + GLYPH_SIZE + BORDER_PADDING > self.info.height {
                    self.scroll_up();
                }

                let glyph = BASIC_FONTS
                    .get(c)
                    .or_else(|| BASIC_FONTS.get('?'))
                    .unwrap_or([0; 8]);
                let fg_enc = self.encode_pixel(self.fg);
                let bg_enc = self.encode_pixel(self.bg);
                let bpp = self.info.bytes_per_pixel;
                let stride = self.info.stride;

                for (row, byte) in glyph.iter().enumerate() {
                    let y = self.y_pos + row;
                    if y >= self.info.height {
                        break;
                    }
                    let row_start = y * stride * bpp;
                    for col in 0..GLYPH_SIZE {
                        let x = self.x_pos + col;
                        if x >= self.info.width {
                            break;
                        }
                        let enc = if (byte >> col) & 1 != 0 { &fg_enc } else { &bg_enc };
                        self.write_raw_pixel(row_start + x * bpp, enc);
                    }
                }
                self.x_pos += GLYPH_SIZE;
            }
        }
    }
}

impl Write for FrameBufferWriter {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for c in s.chars() {
            self.write_char(c);
        }
        Ok(())
    }
}

pub fn init(framebuffer: &'static mut FrameBuffer) {
    let info = framebuffer.info();
    let buffer = framebuffer.buffer_mut();
    let mut writer = FrameBufferWriter::new(buffer, info);
    writer.print_banner();
    interrupts::without_interrupts(|| {
        *WRITER.lock() = Some(writer);
    });
}

pub fn start_capture() {
    interrupts::without_interrupts(|| {
        CAPTURE_BUF.lock().push(String::new());
    });
}

pub fn stop_capture() -> String {
    interrupts::without_interrupts(|| CAPTURE_BUF.lock().pop().unwrap_or_default())
}

pub fn panic_print(info: &core::panic::PanicInfo) {
    if let Some(mut guard) = WRITER.try_lock() {
        if let Some(writer) = guard.as_mut() {
            let prev = writer.fg();
            writer.set_fg(COLOR_ROSE);
            let _ = write!(writer, "\n[KERNEL PANIC] ");
            writer.set_fg(prev);
            let _ = writeln!(writer, "{}", info);
        }
    }
    if let Some(mut serial) = crate::serial::SERIAL1.try_lock() {
        let _ = writeln!(serial, "\n[KERNEL PANIC] {}", info);
    }
}

pub fn clear() {
    interrupts::without_interrupts(|| {
        if let Some(writer) = WRITER.lock().as_mut() {
            writer.clear();
        }
    });
}

pub fn set_palette(fg: Rgb, bg: Rgb) {
    interrupts::without_interrupts(|| {
        if let Some(writer) = WRITER.lock().as_mut() {
            writer.set_color(fg, bg);
            writer.clear();
        }
    });
}

pub fn update_status_bar(time_str: &str, mem_str: &str, ticks: u64) {
    interrupts::without_interrupts(|| {
        if let Some(writer) = WRITER.lock().as_mut() {
            writer.draw_status_bar(time_str, mem_str, ticks);
        }
    });
}

pub fn draw_graphics_demo() {
    interrupts::without_interrupts(|| {
        if let Some(writer) = WRITER.lock().as_mut() {
            writer.draw_graphics_demo();
        }
    });
}

pub fn fb_info() -> Option<FrameBufferInfo> {
    interrupts::without_interrupts(|| WRITER.lock().as_ref().map(|w| w.info))
}

pub fn blit_backbuffer(src: &[u8]) {
    interrupts::without_interrupts(|| {
        if let Some(writer) = WRITER.lock().as_mut() {
            let len = src.len().min(writer.framebuffer.len());
            writer.framebuffer[..len].copy_from_slice(&src[..len]);
        }
    });
}

pub fn status_ok(subsystem: &str, detail: &str) {
    interrupts::without_interrupts(|| {
        if let Some(writer) = WRITER.lock().as_mut() {
            let prev = writer.fg();
            writer.set_fg(COLOR_MUTED);
            let _ = write!(writer, "[ ");
            writer.set_fg(COLOR_EMERALD);
            let _ = write!(writer, "OK");
            writer.set_fg(COLOR_MUTED);
            let _ = write!(writer, " ] ");
            writer.set_fg(COLOR_CRISP_FG);
            let _ = write!(writer, "{:<24}", subsystem);
            writer.set_fg(COLOR_MUTED);
            let _ = writeln!(writer, "{}", detail);
            writer.set_fg(prev);
        }
    });
    crate::serial_println!("[ OK ] {:<24}{}", subsystem, detail);
    if crate::allocator::is_initialized() {
        crate::dmesg::log(&alloc::format!("{}: {}", subsystem, detail));
    }
}

#[doc(hidden)]
pub fn _print(args: fmt::Arguments) {
    interrupts::without_interrupts(|| {
        if let Some(cap) = CAPTURE_BUF.lock().last_mut() {
            let _ = cap.write_fmt(args);
            return;
        }
        if let Some(writer) = WRITER.lock().as_mut() {
            let _ = writer.write_fmt(args);
        }
        let _ = crate::serial::SERIAL1.lock().write_fmt(args);
    });
}

#[doc(hidden)]
pub fn _print_colored(color: Rgb, args: fmt::Arguments) {
    interrupts::without_interrupts(|| {
        if let Some(cap) = CAPTURE_BUF.lock().last_mut() {
            let _ = cap.write_fmt(args);
            return;
        }
        if let Some(writer) = WRITER.lock().as_mut() {
            let prev = writer.fg();
            writer.set_fg(color);
            let _ = writer.write_fmt(args);
            writer.set_fg(prev);
        }
        let _ = crate::serial::SERIAL1.lock().write_fmt(args);
    });
}

#[macro_export]
macro_rules! kprint {
    ($($arg:tt)*) => {
        $crate::framebuffer::_print(format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! kprintln {
    () => ($crate::kprint!("\n"));
    ($fmt:expr) => ($crate::kprint!(concat!($fmt, "\n")));
    ($fmt:expr, $($arg:tt)*) => ($crate::kprint!(concat!($fmt, "\n"), $($arg)*));
}

#[macro_export]
macro_rules! kprint_colored {
    ($color:expr, $($arg:tt)*) => {
        $crate::framebuffer::_print_colored($color, format_args!($($arg)*))
    };
}
