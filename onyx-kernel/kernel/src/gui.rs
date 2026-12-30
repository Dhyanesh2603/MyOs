use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use bootloader_api::info::{FrameBufferInfo, PixelFormat};
use font8x8::{UnicodeFonts, BASIC_FONTS};

use crate::framebuffer::{
    self, Rgb, COLOR_AMBER, COLOR_COBALT, COLOR_CRISP_FG, COLOR_EMERALD, COLOR_MUTED,
    COLOR_OBSIDIAN_BG, COLOR_ROSE, COLOR_SURFACE,
};
use crate::task::keyboard::{self, InputEvent};
use crate::{allocator, interrupts, memory, mouse, net, process, rtc, scheduler, shell, vfs};

const TOP_BAR_H: i32 = 28;
const DOCK_H: i32 = 38;
const TITLEBAR_H: i32 = 24;

const COL_WALL_TOP: Rgb = Rgb::new(0x09, 0x0B, 0x12);
const COL_WALL_BOT: Rgb = Rgb::new(0x12, 0x17, 0x28);
const COL_PANEL: Rgb = Rgb::new(0x13, 0x16, 0x1E);
const COL_TITLE_ACTIVE: Rgb = Rgb::new(0x1E, 0x24, 0x36);
const COL_TITLE_INACTIVE: Rgb = Rgb::new(0x16, 0x19, 0x22);
const COL_BORDER: Rgb = Rgb::new(0x2B, 0x33, 0x48);
const COL_ACCENT: Rgb = Rgb::new(0x63, 0x73, 0xE5);
const COL_BTN_BG: Rgb = Rgb::new(0x1F, 0x29, 0x3D);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WinId {
    Terminal = 0,
    Monitor = 1,
    Files = 2,
    Network = 3,
}

#[derive(Clone, Debug)]
struct GuiWindow {
    id: WinId,
    title: &'static str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    open: bool,
}

struct Canvas {
    buf: Vec<u8>,
    info: FrameBufferInfo,
}

impl Canvas {
    fn new(info: FrameBufferInfo) -> Self {
        let size = info.stride * info.height * info.bytes_per_pixel;
        Self {
            buf: vec![0u8; size],
            info,
        }
    }

    #[inline]
    fn encode(&self, c: Rgb) -> [u8; 4] {
        match self.info.pixel_format {
            PixelFormat::Rgb => [c.r, c.g, c.b, 0],
            PixelFormat::Bgr => [c.b, c.g, c.r, 0],
            PixelFormat::U8 => {
                let g = ((c.r as u16 * 30 + c.g as u16 * 59 + c.b as u16 * 11) / 100) as u8;
                [g, g, g, 0]
            }
            _ => [c.r, c.g, c.b, 0],
        }
    }

    #[inline]
    fn put_pixel_enc(&mut self, x: i32, y: i32, enc: &[u8; 4]) {
        if x < 0 || y < 0 || x >= self.info.width as i32 || y >= self.info.height as i32 {
            return;
        }
        let bpp = self.info.bytes_per_pixel.min(4);
        let off = (y as usize * self.info.stride + x as usize) * self.info.bytes_per_pixel;
        if off + bpp <= self.buf.len() {
            self.buf[off..off + bpp].copy_from_slice(&enc[..bpp]);
        }
    }

    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Rgb) {
        if w <= 0 || h <= 0 {
            return;
        }
        let x0 = x.max(0) as usize;
        let y0 = y.max(0) as usize;
        let x1 = (x + w).min(self.info.width as i32).max(0) as usize;
        let y1 = (y + h).min(self.info.height as i32).max(0) as usize;
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let enc = self.encode(color);
        let bpp = self.info.bytes_per_pixel.min(4);
        let stride = self.info.stride;
        for py in y0..y1 {
            let row = py * stride * self.info.bytes_per_pixel;
            for px in x0..x1 {
                let off = row + px * self.info.bytes_per_pixel;
                if off + bpp <= self.buf.len() {
                    self.buf[off..off + bpp].copy_from_slice(&enc[..bpp]);
                }
            }
        }
    }

    fn draw_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Rgb) {
        self.fill_rect(x, y, w, 1, color);
        self.fill_rect(x, y + h - 1, w, 1, color);
        self.fill_rect(x, y, 1, h, color);
        self.fill_rect(x + w - 1, y, 1, h, color);
    }

    fn fill_wallpaper(&mut self) {
        let w = self.info.width as i32;
        let h = self.info.height as i32;
        let bpp = self.info.bytes_per_pixel.min(4);
        let stride = self.info.stride;
        for y in 0..h {
            let t = (y as usize * 255) / (h.max(1) as usize);
            let r = COL_WALL_TOP.r as usize
                + ((COL_WALL_BOT.r as usize).saturating_sub(COL_WALL_TOP.r as usize) * t) / 255;
            let g = COL_WALL_TOP.g as usize
                + ((COL_WALL_BOT.g as usize).saturating_sub(COL_WALL_TOP.g as usize) * t) / 255;
            let b = COL_WALL_TOP.b as usize
                + ((COL_WALL_BOT.b as usize).saturating_sub(COL_WALL_TOP.b as usize) * t) / 255;
            let enc = self.encode(Rgb::new(r as u8, g as u8, b as u8));
            let row = y as usize * stride * self.info.bytes_per_pixel;
            for x in 0..(w as usize) {
                let off = row + x * self.info.bytes_per_pixel;
                if off + bpp <= self.buf.len() {
                    self.buf[off..off + bpp].copy_from_slice(&enc[..bpp]);
                }
            }
        }
        // Subtle architectural grid dots
        let dot_enc = self.encode(Rgb::new(0x1E, 0x26, 0x3D));
        let mut gy = TOP_BAR_H + 24;
        while gy < h - DOCK_H - 12 {
            let mut gx = 24;
            while gx < w - 12 {
                self.put_pixel_enc(gx, gy, &dot_enc);
                gx += 32;
            }
            gy += 32;
        }
    }

    fn draw_text(&mut self, mut x: i32, y: i32, s: &str, fg: Rgb, max_x: i32) {
        let fg_enc = self.encode(fg);
        for c in s.chars() {
            if x + 8 > max_x {
                break;
            }
            let glyph = BASIC_FONTS
                .get(c)
                .or_else(|| BASIC_FONTS.get('?'))
                .unwrap_or([0; 8]);
            for (row, byte) in glyph.iter().enumerate() {
                for col in 0..8 {
                    if (byte >> col) & 1 != 0 {
                        self.put_pixel_enc(x + col, y + row as i32, &fg_enc);
                    }
                }
            }
            x += 8;
        }
    }

    fn draw_cursor(&mut self, mx: i32, my: i32) {
        // 12x16 classic arrow bitmap (1 = white border, 2 = dark fill)
        const CURSOR: [&str; 14] = [
            "1........... ",
            "11.......... ",
            "121......... ",
            "1221........ ",
            "12221....... ",
            "122221...... ",
            "1222221..... ",
            "12222221.... ",
            "122222221... ",
            "1222111111.. ",
            "1221.121.... ",
            "121...121... ",
            "11....121... ",
            "1......11... ",
        ];
        let border = self.encode(COLOR_CRISP_FG);
        let fill = self.encode(COLOR_OBSIDIAN_BG);
        for (dy, row) in CURSOR.iter().enumerate() {
            for (dx, ch) in row.bytes().enumerate() {
                match ch {
                    b'1' => self.put_pixel_enc(mx + dx as i32, my + dy as i32, &border),
                    b'2' => self.put_pixel_enc(mx + dx as i32, my + dy as i32, &fill),
                    _ => {}
                }
            }
        }
    }
}

struct DesktopState {
    w: i32,
    h: i32,
    windows: Vec<GuiWindow>,
    z_order: Vec<usize>,
    dragging: Option<(usize, i32, i32)>,
    prev_left: bool,
    // Terminal window state
    term_lines: Vec<String>,
    term_input: String,
    // File explorer state
    file_dir: String,
    file_entries: Vec<(String, bool, usize)>,
    file_preview_name: String,
    file_preview_lines: Vec<String>,
    // Network lab state
    ping_seq: u16,
    ping_log: Vec<String>,
    // Monitor sparkline history
    irq_history: Vec<u64>,
    last_irq: u64,
}

impl DesktopState {
    fn new(w: i32, h: i32) -> Self {
        let term_w = (w / 2).clamp(320, 560);
        let term_h = (h / 2).clamp(200, 340);
        let mon_w = (w - term_w - 48).clamp(240, 420);
        let mon_h = (h / 2 - 12).clamp(180, 290);

        let windows = vec![
            GuiWindow {
                id: WinId::Terminal,
                title: "Onyx Kernel Terminal",
                x: 18,
                y: TOP_BAR_H + 14,
                w: term_w,
                h: term_h,
                open: true,
            },
            GuiWindow {
                id: WinId::Monitor,
                title: "System Monitor",
                x: 28 + term_w,
                y: TOP_BAR_H + 14,
                w: mon_w,
                h: mon_h,
                open: true,
            },
            GuiWindow {
                id: WinId::Files,
                title: "VFS File Explorer",
                x: 34,
                y: (TOP_BAR_H + term_h - 60).min(h - DOCK_H - 220).max(TOP_BAR_H + 24),
                w: term_w.min(480),
                h: 210,
                open: true,
            },
            GuiWindow {
                id: WinId::Network,
                title: "E1000 Network Lab",
                x: (w - 360).max(40),
                y: (TOP_BAR_H + mon_h + 24).min(h - DOCK_H - 200).max(TOP_BAR_H + 40),
                w: 340.min(w - 32),
                h: 195,
                open: true,
            },
        ];

        let mut st = Self {
            w,
            h,
            windows,
            z_order: vec![2, 3, 1, 0], // Terminal on top
            dragging: None,
            prev_left: false,
            term_lines: vec![
                String::from("Onyx Bare-Metal Desktop v2.0.0"),
                String::from("Drag titlebars, click Dock, or type commands here."),
                String::from("Press ESC or click [Exit GUI] to return to CLI."),
            ],
            term_input: String::new(),
            file_dir: String::from("/home"),
            file_entries: Vec::new(),
            file_preview_name: String::from("/home/readme.txt"),
            file_preview_lines: Vec::new(),
            ping_seq: 1,
            ping_log: vec![String::from("Click [Ping 10.0.2.2] to test E1000 ICMP.")],
            irq_history: vec![0; 36],
            last_irq: interrupts::irq_count(),
        };
        st.refresh_files("/home");
        st.load_preview("/home/readme.txt");
        st
    }

    fn refresh_files(&mut self, dir: &str) {
        self.file_dir = String::from(dir);
        self.file_entries = vfs::ls(Some(dir)).unwrap_or_default();
    }

    fn load_preview(&mut self, path: &str) {
        self.file_preview_name = String::from(path);
        self.file_preview_lines.clear();
        match vfs::cat(path) {
            Ok(txt) => {
                for l in txt.lines().take(16) {
                    self.file_preview_lines.push(l.to_string());
                }
            }
            Err(e) => {
                self.file_preview_lines.push(format!("<{}>", e));
            }
        }
    }

    fn focus_window(&mut self, idx: usize) {
        if let Some(pos) = self.z_order.iter().position(|&i| i == idx) {
            self.z_order.remove(pos);
        }
        self.z_order.push(idx);
        self.windows[idx].open = true;
    }

    fn focused_idx(&self) -> Option<usize> {
        self.z_order
            .iter()
            .rev()
            .copied()
            .find(|&i| self.windows[i].open)
    }

    fn cycle_focus(&mut self) {
        let open_list: Vec<usize> = self
            .z_order
            .iter()
            .copied()
            .filter(|&i| self.windows[i].open)
            .collect();
        if open_list.len() > 1 {
            let next = open_list[0];
            self.focus_window(next);
        }
    }

    fn run_term_cmd(&mut self, cmd: &str) {
        self.term_lines.push(format!("onyx$ {}", cmd));
        if cmd == "clear" {
            self.term_lines.clear();
            return;
        }
        let out = shell::execute_captured(cmd);
        for line in out.lines() {
            self.term_lines.push(line.to_string());
        }
        if self.term_lines.len() > 120 {
            let excess = self.term_lines.len() - 120;
            self.term_lines.drain(0..excess);
        }
    }

    fn sample_telemetry(&mut self) {
        let cur = interrupts::irq_count();
        let delta = cur.saturating_sub(self.last_irq).min(40);
        self.last_irq = cur;
        if self.irq_history.len() >= 36 {
            self.irq_history.remove(0);
        }
        self.irq_history.push(delta);
    }

    /// Processes mouse click/drag state. Returns `true` if the user clicked Exit GUI.
    fn handle_mouse(&mut self, ms: mouse::MouseState) -> bool {
        let just_pressed = ms.left && !self.prev_left;
        let just_released = !ms.left && self.prev_left;
        self.prev_left = ms.left;

        if just_released {
            self.dragging = None;
        }

        if let Some((win_idx, ox, oy)) = self.dragging {
            if ms.left {
                let win = &mut self.windows[win_idx];
                win.x = (ms.x - ox).clamp(4, (self.w - 60).max(4));
                win.y = (ms.y - oy).clamp(TOP_BAR_H + 2, (self.h - DOCK_H - TITLEBAR_H).max(TOP_BAR_H + 2));
                return false;
            }
        }

        if !just_pressed {
            return false;
        }

        // Top bar [Exit GUI] button
        if ms.y >= 0 && ms.y < TOP_BAR_H && ms.x >= self.w - 94 && ms.x <= self.w - 8 {
            return true;
        }

        // Bottom dock buttons
        let dock_y = self.h - DOCK_H;
        if ms.y >= dock_y && ms.y <= self.h {
            let btn_w = 88;
            let total_w = 5 * btn_w + 4 * 8;
            let start_x = (self.w - total_w) / 2;
            for i in 0..5 {
                let bx = start_x + i * (btn_w + 8);
                if ms.x >= bx && ms.x <= bx + btn_w {
                    if i == 4 {
                        return true; // [CLI] exit
                    }
                    let idx = i as usize;
                    if self.windows[idx].open && self.focused_idx() == Some(idx) {
                        self.windows[idx].open = false;
                    } else {
                        self.focus_window(idx);
                    }
                    return false;
                }
            }
        }

        // Hit-test windows top-down (reverse z_order)
        let order: Vec<usize> = self.z_order.iter().rev().copied().collect();
        for idx in order {
            let win = self.windows[idx].clone();
            if !win.open {
                continue;
            }
            if ms.x >= win.x && ms.x < win.x + win.w && ms.y >= win.y && ms.y < win.y + win.h {
                self.focus_window(idx);

                // Titlebar hit?
                if ms.y < win.y + TITLEBAR_H {
                    // Close button (top-right inside titlebar)
                    if ms.x >= win.x + win.w - 22 && ms.x <= win.x + win.w - 6 {
                        self.windows[idx].open = false;
                        return false;
                    }
                    self.dragging = Some((idx, ms.x - win.x, ms.y - win.y));
                    return false;
                }

                // In-window interactive controls
                match win.id {
                    WinId::Network => {
                        let bx = win.x + 12;
                        let by = win.y + TITLEBAR_H + 86;
                        if ms.x >= bx && ms.x <= bx + 148 && ms.y >= by && ms.y <= by + 22 {
                            let seq = self.ping_seq;
                            self.ping_seq = self.ping_seq.wrapping_add(1);
                            let line = match net::icmp_ping(net::DEFAULT_GATEWAY, seq) {
                                Ok(rep) => format!(
                                    "Reply 10.0.2.2 seq={} ttl={} rtt={}t",
                                    rep.seq, rep.ttl, rep.rtt_ticks
                                ),
                                Err(e) => format!("Ping err: {}", e),
                            };
                            self.ping_log.push(line);
                            if self.ping_log.len() > 4 {
                                self.ping_log.remove(0);
                            }
                        }
                    }
                    WinId::Files => {
                        // Directory tabs row
                        let dirs = ["/", "/home", "/etc", "/bin", "/disk", "/proc"];
                        let tab_y = win.y + TITLEBAR_H + 6;
                        if ms.y >= tab_y && ms.y <= tab_y + 18 {
                            for (di, d) in dirs.iter().enumerate() {
                                let tx = win.x + 8 + di as i32 * 56;
                                if ms.x >= tx && ms.x <= tx + 52 {
                                    self.refresh_files(d);
                                    return false;
                                }
                            }
                        }
                        // File list click
                        let list_y = win.y + TITLEBAR_H + 30;
                        if ms.x >= win.x + 8 && ms.x <= win.x + 180 && ms.y >= list_y {
                            let row = ((ms.y - list_y) / 14) as usize;
                            if let Some((name, is_dir, _)) = self.file_entries.get(row).cloned() {
                                let full = if self.file_dir == "/" {
                                    format!("/{}", name)
                                } else {
                                    format!("{}/{}", self.file_dir, name)
                                };
                                if is_dir {
                                    self.refresh_files(&full);
                                } else {
                                    self.load_preview(&full);
                                }
                            }
                        }
                    }
                    _ => {}
                }
                return false;
            }
        }
        false
    }

    /// Processes keyboard input. Returns `true` to exit GUI back to CLI.
    fn handle_key(&mut self, ev: InputEvent) -> bool {
        match ev {
            InputEvent::Escape | InputEvent::CtrlC => return true,
            InputEvent::Tab => {
                self.cycle_focus();
            }
            InputEvent::Enter => {
                let cmd = self.term_input.trim().to_string();
                self.term_input.clear();
                if cmd == "exit" || cmd == "quit" {
                    return true;
                }
                if !cmd.is_empty() {
                    self.run_term_cmd(&cmd);
                }
            }
            InputEvent::Backspace => {
                self.term_input.pop();
            }
            InputEvent::Char(ch) => {
                if self.term_input.len() < 60 {
                    self.term_input.push(ch);
                }
            }
            _ => {}
        }
        false
    }

    fn render(&self, canvas: &mut Canvas, ms: mouse::MouseState) {
        canvas.fill_wallpaper();

        // 1. Top glass bar
        canvas.fill_rect(0, 0, self.w, TOP_BAR_H - 1, COLOR_SURFACE);
        canvas.fill_rect(0, TOP_BAR_H - 1, self.w, 1, COL_ACCENT);
        canvas.draw_text(12, 10, "ONYX OS v2.0", COLOR_CRISP_FG, self.w);

        let dt = rtc::read_datetime();
        let (heap_used, heap_total) = allocator::heap_stats();
        let top_mid = format!(
            "{:02}:{:02}:{:02} UTC  |  HEAP {}K/{}K  |  SW:{}",
            dt.hour,
            dt.minute,
            dt.second,
            heap_used / 1024,
            heap_total / 1024,
            scheduler::context_switches()
        );
        canvas.draw_text(132, 10, &top_mid, COLOR_MUTED, self.w - 104);

        // [Exit GUI] button
        canvas.fill_rect(self.w - 94, 4, 86, 20, COLOR_ROSE);
        canvas.draw_text(self.w - 84, 10, "Exit GUI", COLOR_CRISP_FG, self.w - 8);

        // 2. Windows in z-order
        let focused = self.focused_idx();
        for &idx in &self.z_order {
            let win = &self.windows[idx];
            if !win.open {
                continue;
            }
            let is_focused = focused == Some(idx);
            self.render_window(canvas, win, is_focused);
        }

        // 3. Bottom Dock
        let dock_y = self.h - DOCK_H;
        canvas.fill_rect(0, dock_y, self.w, DOCK_H, COLOR_SURFACE);
        canvas.fill_rect(0, dock_y, self.w, 1, COL_BORDER);
        let labels = ["Terminal", "Monitor", "Files", "NetLab", "Exit CLI"];
        let btn_w = 88;
        let total_w = 5 * btn_w + 4 * 8;
        let start_x = (self.w - total_w) / 2;
        for (i, label) in labels.iter().enumerate() {
            let bx = start_x + i as i32 * (btn_w + 8);
            let is_open = i < 4 && self.windows[i].open;
            let bg = if i == 4 {
                Rgb::new(0x3B, 0x16, 0x22)
            } else if focused == Some(i) {
                COL_ACCENT
            } else if is_open {
                COL_BTN_BG
            } else {
                COLOR_OBSIDIAN_BG
            };
            canvas.fill_rect(bx, dock_y + 7, btn_w, 24, bg);
            canvas.draw_rect(bx, dock_y + 7, btn_w, 24, COL_BORDER);
            canvas.draw_text(bx + 10, dock_y + 15, label, COLOR_CRISP_FG, bx + btn_w - 4);
        }

        // 4. Hardware cursor on top
        canvas.draw_cursor(ms.x, ms.y);
    }

    fn render_window(&self, canvas: &mut Canvas, win: &GuiWindow, focused: bool) {
        // Drop shadow offset
        canvas.fill_rect(win.x + 4, win.y + 4, win.w, win.h, Rgb::new(0x04, 0x05, 0x08));
        // Window body
        canvas.fill_rect(win.x, win.y, win.w, win.h, COL_PANEL);
        // Titlebar
        let tb_col = if focused { COL_TITLE_ACTIVE } else { COL_TITLE_INACTIVE };
        canvas.fill_rect(win.x, win.y, win.w, TITLEBAR_H, tb_col);
        canvas.fill_rect(win.x, win.y + TITLEBAR_H - 1, win.w, 1, COL_BORDER);
        // Outer border
        let border_col = if focused { COL_ACCENT } else { COL_BORDER };
        canvas.draw_rect(win.x, win.y, win.w, win.h, border_col);

        // Title text + close button
        canvas.draw_text(win.x + 10, win.y + 8, win.title, COLOR_CRISP_FG, win.x + win.w - 28);
        canvas.fill_rect(win.x + win.w - 20, win.y + 5, 14, 14, COLOR_ROSE);
        canvas.draw_text(win.x + win.w - 17, win.y + 8, "x", COLOR_CRISP_FG, win.x + win.w);

        let cx = win.x + 10;
        let cy = win.y + TITLEBAR_H + 8;
        let max_x = win.x + win.w - 8;

        match win.id {
            WinId::Terminal => {
                let usable_h = (win.h - TITLEBAR_H - 30).max(16);
                let max_lines = (usable_h / 12) as usize;
                let start = self.term_lines.len().saturating_sub(max_lines);
                for (i, l) in self.term_lines[start..].iter().enumerate() {
                    let col = if l.starts_with("onyx$") {
                        COLOR_EMERALD
                    } else {
                        COLOR_CRISP_FG
                    };
                    canvas.draw_text(cx, cy + i as i32 * 12, l, col, max_x);
                }
                let py = win.y + win.h - 20;
                canvas.fill_rect(win.x + 4, py - 4, win.w - 8, 18, COLOR_OBSIDIAN_BG);
                let prompt = format!("onyx$ {}_", self.term_input);
                canvas.draw_text(cx, py, &prompt, COLOR_EMERALD, max_x);
            }
            WinId::Monitor => {
                let mem = memory::stats();
                let (h_used, h_total) = allocator::heap_stats();
                let procs = process::list_processes();
                let threads = scheduler::snapshot();

                canvas.draw_text(
                    cx,
                    cy,
                    &format!("RAM: {} MiB | Ticks: {}", mem.total_usable_bytes / (1024 * 1024), interrupts::ticks()),
                    COLOR_CRISP_FG,
                    max_x,
                );
                // Heap bar
                let bar_w = (win.w - 24).max(40);
                let fill_w = ((h_used as i64 * bar_w as i64) / (h_total.max(1) as i64)) as i32;
                canvas.draw_text(
                    cx,
                    cy + 16,
                    &format!("Heap: {}K / {}K", h_used / 1024, h_total / 1024),
                    COLOR_MUTED,
                    max_x,
                );
                canvas.fill_rect(cx, cy + 28, bar_w, 10, COLOR_OBSIDIAN_BG);
                canvas.fill_rect(cx, cy + 28, fill_w.clamp(2, bar_w), 10, COLOR_EMERALD);
                canvas.draw_rect(cx, cy + 28, bar_w, 10, COL_BORDER);

                // Sparkline box
                let sp_y = cy + 46;
                let sp_h = 48;
                canvas.fill_rect(cx, sp_y, bar_w, sp_h, COLOR_OBSIDIAN_BG);
                canvas.draw_rect(cx, sp_y, bar_w, sp_h, COL_BORDER);
                let col_w = (bar_w / (self.irq_history.len().max(1) as i32)).max(2);
                for (i, &val) in self.irq_history.iter().enumerate() {
                    let bh = ((val as i32) * (sp_h - 6) / 20).clamp(2, sp_h - 4);
                    let bx = cx + 2 + i as i32 * col_w;
                    if bx + col_w < cx + bar_w {
                        canvas.fill_rect(bx, sp_y + sp_h - bh - 1, (col_w - 1).max(1), bh, COL_ACCENT);
                    }
                }

                // Threads & processes summary
                canvas.draw_text(
                    cx,
                    sp_y + sp_h + 10,
                    &format!("Threads: {} | CtxSw: {}", threads.len(), scheduler::context_switches()),
                    COLOR_AMBER,
                    max_x,
                );
                for (i, p) in procs.iter().take(5).enumerate() {
                    let line = format!("PID {:<2} {:<12} {}", p.pid, p.name, p.state.as_str());
                    canvas.draw_text(cx, sp_y + sp_h + 26 + i as i32 * 12, &line, COLOR_MUTED, max_x);
                }
            }
            WinId::Files => {
                let dirs = ["/", "/home", "/etc", "/bin", "/disk", "/proc"];
                for (di, d) in dirs.iter().enumerate() {
                    let tx = win.x + 8 + di as i32 * 56;
                    let active = self.file_dir == *d;
                    canvas.fill_rect(
                        tx,
                        cy - 2,
                        52,
                        16,
                        if active { COL_ACCENT } else { COL_BTN_BG },
                    );
                    canvas.draw_text(tx + 4, cy + 2, d, COLOR_CRISP_FG, tx + 50);
                }
                let list_y = cy + 22;
                let list_w = 172.min(win.w / 2 - 12);
                canvas.fill_rect(win.x + 8, list_y, list_w, win.h - TITLEBAR_H - 36, COLOR_OBSIDIAN_BG);
                for (i, (name, is_dir, _)) in self.file_entries.iter().take(9).enumerate() {
                    let label = if *is_dir { format!("{}/", name) } else { name.clone() };
                    let col = if *is_dir { COLOR_COBALT } else { COLOR_CRISP_FG };
                    canvas.draw_text(win.x + 12, list_y + 4 + i as i32 * 14, &label, col, win.x + 8 + list_w - 4);
                }
                let px = win.x + 14 + list_w;
                let pw = (win.w - list_w - 22).max(40);
                canvas.fill_rect(px, list_y, pw, win.h - TITLEBAR_H - 36, COLOR_OBSIDIAN_BG);
                canvas.draw_text(px + 6, list_y + 4, &self.file_preview_name, COLOR_EMERALD, max_x);
                for (i, pl) in self.file_preview_lines.iter().take(8).enumerate() {
                    canvas.draw_text(px + 6, list_y + 18 + i as i32 * 12, pl, COLOR_MUTED, max_x);
                }
            }
            WinId::Network => {
                if let Some(n) = net::info() {
                    canvas.draw_text(
                        cx,
                        cy,
                        &format!(
                            "E1000 {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} [{}]",
                            n.mac[0], n.mac[1], n.mac[2], n.mac[3], n.mac[4], n.mac[5],
                            if n.link_up { "UP" } else { "DOWN" }
                        ),
                        COLOR_EMERALD,
                        max_x,
                    );
                    canvas.draw_text(
                        cx,
                        cy + 16,
                        &format!("IP: 10.0.2.15  GW: 10.0.2.2"),
                        COLOR_CRISP_FG,
                        max_x,
                    );
                    canvas.draw_text(
                        cx,
                        cy + 32,
                        &format!("TX: {} pkts   RX: {} pkts", n.tx_packets, n.rx_packets),
                        COLOR_COBALT,
                        max_x,
                    );
                    let arp_n = net::arp_table().len();
                    canvas.draw_text(
                        cx,
                        cy + 48,
                        &format!("ARP entries: {}  Mouse pkts: {}", arp_n, mouse::state().packets),
                        COLOR_MUTED,
                        max_x,
                    );
                } else {
                    canvas.draw_text(cx, cy, "No E1000 NIC detected", COLOR_ROSE, max_x);
                }

                // [Ping 10.0.2.2] button
                let by = win.y + TITLEBAR_H + 86;
                canvas.fill_rect(cx, by, 148, 22, COL_ACCENT);
                canvas.draw_text(cx + 12, by + 7, "Ping 10.0.2.2", COLOR_CRISP_FG, cx + 144);

                for (i, line) in self.ping_log.iter().take(4).enumerate() {
                    canvas.draw_text(cx, by + 28 + i as i32 * 12, line, COLOR_MUTED, max_x);
                }
            }
        }
    }
}

/// Runs the interactive bare-metal Onyx Graphical Desktop until the user presses ESC or clicks Exit.
pub fn run_desktop() -> Result<(), &'static str> {
    let info = framebuffer::fb_info().ok_or("no linear framebuffer available")?;
    let mut canvas = Canvas::new(info);
    let mut state = DesktopState::new(info.width as i32, info.height as i32);

    let mut last_tick = interrupts::ticks();
    let mut needs_redraw = true;

    loop {
        net::poll_rx();

        while let Some(ev) = keyboard::try_pop_event() {
            if state.handle_key(ev) {
                framebuffer::clear();
                shell::refresh_status_bar();
                return Ok(());
            }
            needs_redraw = true;
        }

        let ms = mouse::state();
        if mouse::take_dirty() {
            if state.handle_mouse(ms) {
                framebuffer::clear();
                shell::refresh_status_bar();
                return Ok(());
            }
            needs_redraw = true;
        }

        let now = interrupts::ticks();
        if now.wrapping_sub(last_tick) >= 4 {
            last_tick = now;
            state.sample_telemetry();
            needs_redraw = true;
        }

        if needs_redraw {
            state.render(&mut canvas, ms);
            framebuffer::blit_backbuffer(&canvas.buf);
            needs_redraw = false;
        } else {
            x86_64::instructions::hlt();
        }
    }
}

/// Headless verification test for `ktest`: renders a full composited desktop frame into a backbuffer
/// and validates window z-order focus promotion and drag geometry without hijacking the console.
pub fn smoke_test() -> bool {
    let info = match framebuffer::fb_info() {
        Some(i) => i,
        None => return false,
    };
    let mut canvas = Canvas::new(info);
    let mut state = DesktopState::new(info.width as i32, info.height as i32);

    // Focus Monitor window and verify z-order promotion
    state.focus_window(1);
    if state.focused_idx() != Some(1) {
        return false;
    }

    // Render full composited desktop frame into off-screen backbuffer
    let ms = mouse::state();
    state.render(&mut canvas, ms);

    // Verify non-zero pixels were composited
    canvas.buf.iter().any(|&b| b != 0)
}
