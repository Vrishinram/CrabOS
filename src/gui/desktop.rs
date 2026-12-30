use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use super::fb::{generate_wallpaper, Framebuffer, WallpaperStyle};
use super::logo;
use crate::arch::{io, pit};
use crate::drivers::mouse::MouseSnapshot;
use crate::drivers::{e1000, rtc};
use crate::fs::{self, fat32, DirEntry};
use crate::mm::{frame, heap};
use crate::task::executor;

const STATUS_H: i32 = 28;
const TITLE_H: i32 = 32;
const WIN_RADIUS: i32 = 12;
const DOCK_W: i32 = 452;
const DOCK_H: i32 = 60;
const DOCK_MARGIN_BOT: i32 = 12;
const CC_W: i32 = 238;
const CC_H: i32 = 198;
const ABOUT_W: i32 = 348;
const ABOUT_H: i32 = 312;

const WIN_COUNT: usize = 5;
const TERM_COLS: usize = 72;
const TERM_ROWS: usize = 39;

const TRAFFIC_RED: u32 = 0xFF5F57;
const TRAFFIC_YELLOW: u32 = 0xFEBC2E;
const TRAFFIC_GREEN: u32 = 0x28C840;
const IOS_BLUE: u32 = 0x0A84FF;
const IOS_CYAN: u32 = 0x38BDF8;
const IOS_EMERALD: u32 = 0x30D158;
const IOS_CORAL: u32 = 0xFF7A2F;
const IOS_AMBER: u32 = 0xFFD60A;
const IOS_ROSE: u32 = 0xFF453A;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
}

impl Theme {
    pub fn name(self) -> &'static str {
        match self {
            Theme::Dark => "Dark",
            Theme::Light => "Light",
        }
    }

    pub fn is_dark(self) -> bool {
        matches!(self, Theme::Dark)
    }
}

struct Palette {
    status_bg: u32,
    status_alpha: u8,
    win_bg: u32,
    win_alpha: u8,
    panel_bg: u32,
    panel_alpha: u8,
    term_bg: u32,
    term_alpha: u8,
    rim_active: u32,
    rim_idle: u32,
    rim_alpha_active: u8,
    rim_alpha_idle: u8,
    text: u32,
    muted: u32,
    dock_bg: u32,
    dock_alpha: u8,
    track: u32,
    divider: u32,
    tile_bg: u32,
}

fn theme_palette(theme: Theme) -> Palette {
    match theme {
        Theme::Dark => Palette {
            status_bg: 0x0B1120,
            status_alpha: 150,
            win_bg: 0x101728,
            win_alpha: 236,
            panel_bg: 0x182238,
            panel_alpha: 215,
            term_bg: 0x070C18,
            term_alpha: 244,
            rim_active: 0xFFFFFF,
            rim_idle: 0xFFFFFF,
            rim_alpha_active: 78,
            rim_alpha_idle: 36,
            text: 0xF1F5F9,
            muted: 0x94A3B8,
            dock_bg: 0xFFFFFF,
            dock_alpha: 42,
            track: 0x26344B,
            divider: 0xFFFFFF,
            tile_bg: 0x1E2A40,
        },
        Theme::Light => Palette {
            status_bg: 0xF8FAFC,
            status_alpha: 195,
            win_bg: 0xF1F5F9,
            win_alpha: 222,
            panel_bg: 0xFFFFFF,
            panel_alpha: 210,
            term_bg: 0x0F172A,
            term_alpha: 232,
            rim_active: 0x0A84FF,
            rim_idle: 0x0F172A,
            rim_alpha_active: 145,
            rim_alpha_idle: 45,
            text: 0x0F172A,
            muted: 0x475569,
            dock_bg: 0xFFFFFF,
            dock_alpha: 148,
            track: 0xCBD5E1,
            divider: 0x0F172A,
            tile_bg: 0xE2E8F0,
        },
    }
}

#[allow(dead_code)]
pub struct MonitorData {
    pub vendor: String,
    pub model: String,
    pub total_kib: u64,
    pub free_kib: u64,
    pub used_kib: u64,
    pub heap_total: usize,
    pub heap_used: usize,
    pub heap_allocs: u64,
    pub slab_hits: u64,
    pub ticks: u64,
    pub uptime_ms: u64,
    pub idle_hlt: u64,
    pub rtc_hour: u8,
    pub rtc_min: u8,
    pub disk_mounted: bool,
    pub net_up: bool,
    pub net_rx: u64,
    pub net_tx: u64,
    pub tasks: Vec<executor::TaskInfo>,
}

impl MonitorData {
    pub fn capture() -> Self {
        let vendor_bytes = io::cpuid_vendor();
        let vendor = String::from(core::str::from_utf8(&vendor_bytes).unwrap_or("Unknown"));
        let (brand_buf, brand_len) = io::cpuid_brand();
        let model = String::from(core::str::from_utf8(&brand_buf[..brand_len]).unwrap_or("x86_64"));
        let f = frame::stats();
        let h = heap::stats();
        let (_, idle_hlt) = executor::cpu_stats();
        let dt = rtc::read();
        let (rx, tx) = e1000::stats();
        Self {
            vendor,
            model,
            total_kib: f.usable_kib,
            free_kib: (f.free_frames as u64) * 4,
            used_kib: (f.used_frames as u64) * 4,
            heap_total: h.total_bytes,
            heap_used: h.used_bytes,
            heap_allocs: h.alloc_count,
            slab_hits: h.slab_hits,
            ticks: pit::ticks(),
            uptime_ms: pit::uptime_ms(),
            idle_hlt,
            rtc_hour: dt.hour,
            rtc_min: dt.minute,
            disk_mounted: fat32::is_mounted(),
            net_up: e1000::is_present(),
            net_rx: rx,
            net_tx: tx,
            tasks: executor::list_tasks(),
        }
    }
}

#[derive(Clone, Copy)]
struct Window {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    saved: (i32, i32, i32, i32),
    maximized: bool,
    visible: bool,
    title: &'static str,
}

impl Window {
    fn contains(&self, px: i32, py: i32) -> bool {
        self.visible && px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    fn in_titlebar(&self, px: i32, py: i32) -> bool {
        self.visible && px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + TITLE_H
    }

    fn traffic_hit(&self, px: i32, py: i32) -> Option<u8> {
        if !self.visible {
            return None;
        }
        let cy = self.y + TITLE_H / 2;
        if (py - cy).abs() > 7 {
            return None;
        }
        if (px - (self.x + 18)).abs() <= 7 {
            return Some(0);
        }
        if (px - (self.x + 36)).abs() <= 7 {
            return Some(1);
        }
        if (px - (self.x + 54)).abs() <= 7 {
            return Some(2);
        }
        None
    }
}

struct TerminalBuf {
    cells: Vec<u8>,
    row: usize,
    col: usize,
    esc_state: u8,
}

impl TerminalBuf {
    fn new() -> Self {
        Self {
            cells: vec![b' '; TERM_COLS * TERM_ROWS],
            row: 0,
            col: 0,
            esc_state: 0,
        }
    }

    fn clear(&mut self) {
        self.cells.fill(b' ');
        self.row = 0;
        self.col = 0;
    }

    fn scroll_up(&mut self) {
        self.cells.copy_within(TERM_COLS..TERM_COLS * TERM_ROWS, 0);
        let last = (TERM_ROWS - 1) * TERM_COLS;
        self.cells[last..last + TERM_COLS].fill(b' ');
        self.row = TERM_ROWS - 1;
    }

    fn write_byte(&mut self, b: u8) {
        if self.esc_state == 1 {
            self.esc_state = if b == b'[' { 2 } else { 0 };
            return;
        }
        if self.esc_state == 2 {
            if b == b'J' {
                self.clear();
            }
            if (0x40..=0x7E).contains(&b) {
                self.esc_state = 0;
            }
            return;
        }

        match b {
            0x1B => self.esc_state = 1,
            b'\n' => {
                self.col = 0;
                self.row += 1;
                if self.row >= TERM_ROWS {
                    self.scroll_up();
                }
            }
            b'\r' => {
                self.col = 0;
            }
            0x08 => {
                if self.col > 0 {
                    self.col -= 1;
                    self.cells[self.row * TERM_COLS + self.col] = b' ';
                }
            }
            b'\t' => {
                let next = (self.col + 4) & !3;
                while self.col < next && self.col < TERM_COLS {
                    self.write_byte(b' ');
                }
            }
            0x20..=0x7E => {
                if self.col >= TERM_COLS {
                    self.col = 0;
                    self.row += 1;
                    if self.row >= TERM_ROWS {
                        self.scroll_up();
                    }
                }
                self.cells[self.row * TERM_COLS + self.col] = b;
                self.col += 1;
            }
            _ => {}
        }
    }

    fn write_str(&mut self, s: &str) {
        for b in s.bytes() {
            self.write_byte(b);
        }
    }
}

struct NotesApp {
    path: String,
    text: String,
    dirty: bool,
    status: &'static str,
}

impl NotesApp {
    fn new() -> Self {
        let mut n = Self {
            path: String::from("/disk/notes.txt"),
            text: String::new(),
            dirty: false,
            status: "Ready",
        };
        n.reload();
        n
    }

    fn reload(&mut self) {
        if let Ok(bytes) = fs::read_file("/disk/notes.txt") {
            self.path = String::from("/disk/notes.txt");
            self.text = String::from(core::str::from_utf8(&bytes).unwrap_or(""));
            self.dirty = false;
            self.status = "Loaded";
        } else if let Ok(bytes) = fs::read_file("/etc/motd") {
            self.path = String::from("/disk/notes.txt");
            self.text = String::from(core::str::from_utf8(&bytes).unwrap_or(""));
            self.dirty = false;
            self.status = "New note";
        } else {
            self.text = String::from("CrabOS Notes\n");
            self.dirty = false;
            self.status = "New note";
        }
    }

    fn save(&mut self) {
        if fs::write_file(&self.path, self.text.as_bytes()).is_ok() {
            self.dirty = false;
            self.status = "Saved!";
        } else {
            self.status = "No /disk";
        }
    }

    fn handle_key(&mut self, b: u8) {
        match b {
            0x08 => {
                if self.text.pop().is_some() {
                    self.dirty = true;
                    self.status = "Edited";
                }
            }
            b'\n' => {
                if self.text.len() < 1200 {
                    self.text.push('\n');
                    self.dirty = true;
                    self.status = "Edited";
                }
            }
            0x20..=0x7E => {
                if self.text.len() < 1200 {
                    self.text.push(b as char);
                    self.dirty = true;
                    self.status = "Edited";
                }
            }
            _ => {}
        }
    }
}

struct CalcApp {
    acc: i64,
    input: i64,
    pending_op: Option<char>,
    fresh: bool,
    err: bool,
}

impl CalcApp {
    fn new() -> Self {
        Self {
            acc: 0,
            input: 0,
            pending_op: None,
            fresh: true,
            err: false,
        }
    }

    fn display(&self) -> String {
        if self.err {
            String::from("Error")
        } else if self.fresh {
            format!("{}", self.acc)
        } else {
            format!("{}", self.input)
        }
    }

    fn expr_hint(&self) -> String {
        match self.pending_op {
            Some(op) => format!("{} {}", self.acc, op),
            None => String::new(),
        }
    }

    fn apply_op(a: i64, b: i64, op: char) -> Result<i64, ()> {
        match op {
            '+' => Ok(a.saturating_add(b)),
            '-' => Ok(a.saturating_sub(b)),
            '*' => Ok(a.saturating_mul(b)),
            '/' => {
                if b == 0 {
                    Err(())
                } else {
                    Ok(a / b)
                }
            }
            '%' => {
                if b == 0 {
                    Err(())
                } else {
                    Ok(a % b)
                }
            }
            _ => Ok(b),
        }
    }

    fn press(&mut self, key: &str) {
        if self.err && key != "C" {
            return;
        }
        match key {
            "C" => {
                *self = Self::new();
            }
            "+/-" => {
                if self.fresh {
                    self.acc = self.acc.saturating_neg();
                } else {
                    self.input = self.input.saturating_neg();
                }
            }
            "<-" => {
                if !self.fresh {
                    self.input /= 10;
                }
            }
            "+" | "-" | "*" | "/" | "%" => {
                let op = key.as_bytes()[0] as char;
                if let Some(prev) = self.pending_op {
                    if !self.fresh {
                        match Self::apply_op(self.acc, self.input, prev) {
                            Ok(v) => self.acc = v,
                            Err(()) => {
                                self.err = true;
                                return;
                            }
                        }
                    }
                } else if !self.fresh {
                    self.acc = self.input;
                }
                self.pending_op = Some(op);
                self.fresh = true;
                self.input = 0;
            }
            "=" => {
                if let Some(op) = self.pending_op.take() {
                    let rhs = if self.fresh { self.acc } else { self.input };
                    match Self::apply_op(self.acc, rhs, op) {
                        Ok(v) => self.acc = v,
                        Err(()) => {
                            self.err = true;
                            return;
                        }
                    }
                    self.fresh = true;
                    self.input = 0;
                } else if !self.fresh {
                    self.acc = self.input;
                    self.fresh = true;
                }
            }
            digit => {
                if let Some(d) = digit.bytes().next().and_then(|c| (c as char).to_digit(10)) {
                    if self.fresh {
                        self.input = d as i64;
                        self.fresh = false;
                    } else if self.input.abs() < 100_000_000 {
                        let sign = if self.input < 0 { -1 } else { 1 };
                        self.input = self.input.saturating_mul(10) + sign * (d as i64);
                    }
                }
            }
        }
    }
}

pub struct Desktop {
    pub fb: Framebuffer,
    wallpaper: Vec<u32>,
    wallpaper_style: WallpaperStyle,
    theme: Theme,
    windows: [Window; WIN_COUNT],
    z_order: [usize; WIN_COUNT],
    term: TerminalBuf,
    notes: NotesApp,
    calc: CalcApp,
    files_cwd: String,
    files_entries: Vec<DirEntry>,
    preview_path: String,
    preview_lines: Vec<String>,
    control_center_open: bool,
    about_open: bool,
    dragging: Option<(usize, i32, i32)>,
    prev_left: bool,
    mouse_x: i32,
    mouse_y: i32,
    cursor_blink: bool,
}

fn default_windows(w: i32, h: i32) -> [Window; WIN_COUNT] {
    let right_w = 356.min((w / 3).max(300));
    let term_w = (w - right_w - 52).max(400);
    let stage_top = STATUS_H + 10;
    let stage_bot = h - DOCK_H - DOCK_MARGIN_BOT - 12;
    let avail_h = (stage_bot - stage_top).max(300);
    let mon_h = (avail_h - 14) / 2;
    let files_h = avail_h - mon_h - 14;

    [
        Window {
            x: 18,
            y: stage_top,
            w: term_w,
            h: avail_h,
            saved: (18, stage_top, term_w, avail_h),
            maximized: false,
            visible: true,
            title: "Terminal",
        },
        Window {
            x: 34 + term_w,
            y: stage_top,
            w: right_w,
            h: mon_h,
            saved: (34 + term_w, stage_top, right_w, mon_h),
            maximized: false,
            visible: true,
            title: "System Monitor",
        },
        Window {
            x: 34 + term_w,
            y: stage_top + mon_h + 14,
            w: right_w,
            h: files_h,
            saved: (34 + term_w, stage_top + mon_h + 14, right_w, files_h),
            maximized: false,
            visible: true,
            title: "Files",
        },
        Window {
            x: 118,
            y: 96,
            w: 420,
            h: 446,
            saved: (118, 96, 420, 446),
            maximized: false,
            visible: false,
            title: "Notes",
        },
        Window {
            x: 590,
            y: 122,
            w: 256,
            h: 378,
            saved: (590, 122, 256, 378),
            maximized: false,
            visible: false,
            title: "Calculator",
        },
    ]
}

impl Desktop {
    pub fn new(fb: Framebuffer) -> Self {
        let w = fb.width as i32;
        let h = fb.height as i32;
        let wallpaper_style = WallpaperStyle::Aurora;
        let wallpaper = generate_wallpaper(fb.width, fb.height, wallpaper_style);
        let windows = default_windows(w, h);

        let mut d = Self {
            fb,
            wallpaper,
            wallpaper_style,
            theme: Theme::Dark,
            windows,
            z_order: [4, 3, 2, 1, 0],
            term: TerminalBuf::new(),
            notes: NotesApp::new(),
            calc: CalcApp::new(),
            files_cwd: String::from("/"),
            files_entries: Vec::new(),
            preview_path: String::from("/etc/motd"),
            preview_lines: Vec::new(),
            control_center_open: false,
            about_open: false,
            dragging: None,
            prev_left: false,
            mouse_x: w / 2 + 72,
            mouse_y: h / 2 + 44,
            cursor_blink: true,
        };
        d.refresh_files();
        d.load_preview("/etc/motd");
        d
    }

    pub fn theme_name(&self) -> &'static str {
        self.theme.name()
    }

    pub fn wallpaper_name(&self) -> &'static str {
        self.wallpaper_style.name()
    }

    pub fn set_theme(&mut self, dark: bool) {
        self.theme = if dark { Theme::Dark } else { Theme::Light };
    }

    pub fn set_wallpaper(&mut self, style: WallpaperStyle) {
        if self.wallpaper_style != style {
            self.wallpaper_style = style;
            self.wallpaper = generate_wallpaper(self.fb.width, self.fb.height, style);
        }
    }

    pub fn cycle_wallpaper(&mut self) {
        self.set_wallpaper(self.wallpaper_style.next());
    }

    pub fn toggle_control_center(&mut self) {
        self.control_center_open = !self.control_center_open;
    }

    pub fn toggle_about(&mut self) {
        self.about_open = !self.about_open;
    }

    pub fn hide_all_windows(&mut self) {
        for win in &mut self.windows {
            win.visible = false;
        }
        self.control_center_open = false;
    }

    pub fn reset_layout(&mut self) {
        self.windows = default_windows(self.fb.width as i32, self.fb.height as i32);
        self.z_order = [4, 3, 2, 1, 0];
        self.control_center_open = false;
        self.about_open = false;
    }

    pub fn terminal_write(&mut self, s: &str) {
        self.term.write_str(s);
    }

    pub fn terminal_clear(&mut self) {
        self.term.clear();
    }

    pub fn focus_window(&mut self, idx: usize) {
        if idx >= WIN_COUNT {
            return;
        }
        let was_hidden = !self.windows[idx].visible;
        self.windows[idx].visible = true;
        if idx == 3 && was_hidden {
            self.notes.reload();
        }
        if let Some(pos) = self.z_order.iter().position(|&v| v == idx) {
            for i in pos..WIN_COUNT - 1 {
                self.z_order[i] = self.z_order[i + 1];
            }
            self.z_order[WIN_COUNT - 1] = idx;
        }
    }

    pub fn handle_key_if_app_focused(&mut self, b: u8) -> bool {
        // Ignore function keys so F1..F4 always switch windows
        if (0x84..=0x87).contains(&b) {
            return false;
        }
        let top = self.z_order[WIN_COUNT - 1];
        if top == 3 && self.windows[3].visible {
            self.notes.handle_key(b);
            return true;
        }
        false
    }

    pub fn set_blink(&mut self, blink: bool) {
        self.cursor_blink = blink;
    }

    pub fn refresh_files(&mut self) {
        if let Ok(list) = fs::list(&self.files_cwd) {
            self.files_entries = list;
        }
    }

    fn toggle_maximize(&mut self, idx: usize) {
        let w = self.fb.width as i32;
        let h = self.fb.height as i32;
        let win = &mut self.windows[idx];
        if win.maximized {
            win.x = win.saved.0;
            win.y = win.saved.1;
            win.w = win.saved.2;
            win.h = win.saved.3;
            win.maximized = false;
        } else {
            win.saved = (win.x, win.y, win.w, win.h);
            win.x = 14;
            win.y = STATUS_H + 8;
            win.w = w - 28;
            win.h = h - STATUS_H - DOCK_H - DOCK_MARGIN_BOT - 18;
            win.maximized = true;
        }
    }

    fn load_preview(&mut self, abs_path: &str) {
        self.preview_path = String::from(abs_path);
        self.preview_lines.clear();
        if abs_path.starts_with("/bin/") {
            let sz = fs::read_file(abs_path).map(|v| v.len()).unwrap_or(0);
            self.preview_lines.push(String::from("ELF64 Ring 3 executable"));
            self.preview_lines.push(format!("Size: {} bytes", sz));
            self.preview_lines.push(format!("Run:  exec {}", abs_path));
            return;
        }
        let wrap_cols = 37usize;
        match fs::read_file(abs_path) {
            Ok(bytes) => {
                let text = core::str::from_utf8(&bytes).unwrap_or("<binary data>");
                for raw in text.lines() {
                    if raw.is_empty() {
                        self.preview_lines.push(String::new());
                        continue;
                    }
                    let mut rem = raw;
                    while !rem.is_empty() && self.preview_lines.len() < 10 {
                        if rem.len() <= wrap_cols {
                            self.preview_lines.push(String::from(rem));
                            break;
                        }
                        let cut = rem[..wrap_cols].rfind(' ').unwrap_or(wrap_cols);
                        let (head, tail) = rem.split_at(cut);
                        self.preview_lines.push(String::from(head));
                        rem = tail.trim_start();
                    }
                }
            }
            Err(e) => {
                self.preview_lines.push(format!("(error: {})", e));
            }
        }
    }

    fn dock_rect(&self) -> (i32, i32, i32, i32) {
        let x = ((self.fb.width as i32) - DOCK_W) / 2;
        let y = (self.fb.height as i32) - DOCK_H - DOCK_MARGIN_BOT;
        (x, y, DOCK_W, DOCK_H)
    }

    fn cc_rect(&self) -> (i32, i32, i32, i32) {
        ((self.fb.width as i32) - CC_W - 14, STATUS_H + 6, CC_W, CC_H)
    }

    fn about_rect(&self) -> (i32, i32, i32, i32) {
        let x = ((self.fb.width as i32) - ABOUT_W) / 2;
        let y = ((self.fb.height as i32) - ABOUT_H - DOCK_H) / 2 + 12;
        (x, y, ABOUT_W, ABOUT_H)
    }

    pub fn handle_mouse(&mut self, m: MouseSnapshot) -> bool {
        let mut changed = m.x != self.mouse_x || m.y != self.mouse_y;
        self.mouse_x = m.x;
        self.mouse_y = m.y;

        let pressed = m.left && !self.prev_left;
        let released = !m.left && self.prev_left;
        self.prev_left = m.left;

        if released {
            self.dragging = None;
        }

        if let Some((idx, ox, oy)) = self.dragging {
            let nx = (m.x - ox).clamp(0, (self.fb.width as i32) - 80);
            let ny = (m.y - oy).clamp(STATUS_H, (self.fb.height as i32) - DOCK_H - TITLE_H);
            if self.windows[idx].x != nx || self.windows[idx].y != ny {
                self.windows[idx].x = nx;
                self.windows[idx].y = ny;
                changed = true;
            }
            return changed;
        }

        if !pressed {
            return changed;
        }

        if m.y < STATUS_H {
            if m.x < 110 {
                self.toggle_about();
                return true;
            }
            if m.x >= (self.fb.width as i32) - 180 {
                self.toggle_control_center();
                return true;
            }
            return changed;
        }

        if self.about_open {
            let (ax, ay, aw, ah) = self.about_rect();
            if m.x >= ax && m.x < ax + aw && m.y >= ay && m.y < ay + ah {
                if (m.x - (ax + 18)).abs() <= 8 && (m.y - (ay + 18)).abs() <= 8 {
                    self.about_open = false;
                } else if m.y >= ay + ah - 46 && m.y < ay + ah - 14 && (m.x - (ax + aw / 2)).abs() <= 54 {
                    self.about_open = false;
                }
                return true;
            }
            self.about_open = false;
            changed = true;
        }

        if self.control_center_open {
            let (cx, cy, cw, ch) = self.cc_rect();
            if m.x >= cx && m.x < cx + cw && m.y >= cy && m.y < cy + ch {
                self.handle_cc_click(m.x - cx, m.y - cy);
                return true;
            }
            self.control_center_open = false;
            changed = true;
        }

        // 8-icon floating iOS Dock
        let (dx, dy, dw, dh) = self.dock_rect();
        if m.x >= dx && m.x < dx + dw && m.y >= dy && m.y < dy + dh {
            let offsets = [16, 68, 120, 172, 224, 276, 328, 394];
            for (i, &ox) in offsets.iter().enumerate() {
                if m.x >= dx + ox && m.x < dx + ox + 42 && m.y >= dy + 7 && m.y < dy + 49 {
                    match i {
                        0 => self.toggle_about(),
                        1 => self.focus_window(0),
                        2 => self.focus_window(1),
                        3 => self.focus_window(2),
                        4 => self.focus_window(3),
                        5 => self.focus_window(4),
                        6 => self.toggle_control_center(),
                        7 => self.cycle_wallpaper(),
                        _ => {}
                    }
                    return true;
                }
            }
            return true;
        }

        for k in (0..WIN_COUNT).rev() {
            let idx = self.z_order[k];
            if self.windows[idx].contains(m.x, m.y) {
                self.focus_window(idx);
                if let Some(btn) = self.windows[idx].traffic_hit(m.x, m.y) {
                    match btn {
                        0 | 1 => self.windows[idx].visible = false,
                        2 if idx != 4 => self.toggle_maximize(idx),
                        _ => {}
                    }
                    return true;
                }
                if self.windows[idx].in_titlebar(m.x, m.y) && !self.windows[idx].maximized {
                    let ox = m.x - self.windows[idx].x;
                    let oy = m.y - self.windows[idx].y;
                    self.dragging = Some((idx, ox, oy));
                    return true;
                }
                match idx {
                    2 => self.handle_files_click(m.x, m.y),
                    3 => self.handle_notes_click(m.x, m.y),
                    4 => self.handle_calc_click(m.x, m.y),
                    _ => {}
                }
                return true;
            }
        }

        changed
    }

    fn handle_cc_click(&mut self, rx: i32, ry: i32) {
        if !(12..CC_W - 12).contains(&rx) {
            return;
        }
        if (34..68).contains(&ry) {
            self.theme = if self.theme.is_dark() { Theme::Light } else { Theme::Dark };
        } else if (76..110).contains(&ry) {
            self.cycle_wallpaper();
        } else if (118..152).contains(&ry) {
            self.reset_layout();
        } else if (160..190).contains(&ry) {
            io::qemu_shutdown();
        }
    }

    fn handle_files_click(&mut self, mx: i32, my: i32) {
        let win = self.windows[2];
        let body_y = win.y + TITLE_H + 8;
        if my >= body_y && my < body_y + 20 && mx >= win.x + 12 && mx < win.x + 48 {
            let parent = fs::canonicalize(&self.files_cwd, "..");
            self.files_cwd = parent;
            self.refresh_files();
            return;
        }
        let list_y = body_y + 26;
        if my >= list_y && my < list_y + 6 * 19 {
            let row_idx = ((my - list_y) / 19) as usize;
            if let Some(entry) = self.files_entries.get(row_idx).cloned() {
                let target = fs::canonicalize(&self.files_cwd, &entry.name);
                if entry.is_dir {
                    self.files_cwd = target;
                    self.refresh_files();
                } else {
                    self.load_preview(&target);
                }
            }
        }
    }

    fn handle_notes_click(&mut self, mx: i32, my: i32) {
        let win = self.windows[3];
        let by = win.y + TITLE_H + 8;
        if my >= by && my < by + 24 {
            if mx >= win.x + 12 && mx < win.x + 70 {
                self.notes.save();
                self.refresh_files();
            } else if mx >= win.x + 78 && mx < win.x + 148 {
                self.notes.reload();
            }
        }
    }

    fn handle_calc_click(&mut self, mx: i32, my: i32) {
        let win = self.windows[4];
        let gx = win.x + 16;
        let gy = win.y + TITLE_H + 74;
        let bw = 50;
        let bh = 46;
        let gap = 8;

        let rows: [[&str; 4]; 4] = [
            ["C", "+/-", "%", "/"],
            ["7", "8", "9", "*"],
            ["4", "5", "6", "-"],
            ["1", "2", "3", "+"],
        ];

        for (r, row) in rows.iter().enumerate() {
            for (c, &label) in row.iter().enumerate() {
                let bx = gx + (c as i32) * (bw + gap);
                let by = gy + (r as i32) * (bh + gap);
                if mx >= bx && mx < bx + bw && my >= by && my < by + bh {
                    self.calc.press(label);
                    return;
                }
            }
        }

        // Bottom row: wide '0', '<-', '='
        let by = gy + 4 * (bh + gap);
        if my >= by && my < by + bh {
            if mx >= gx && mx < gx + bw * 2 + gap {
                self.calc.press("0");
            } else if mx >= gx + 2 * (bw + gap) && mx < gx + 2 * (bw + gap) + bw {
                self.calc.press("<-");
            } else if mx >= gx + 3 * (bw + gap) && mx < gx + 3 * (bw + gap) + bw {
                self.calc.press("=");
            }
        }
    }

    pub fn render(&mut self, mon: &MonitorData) {
        let pal = theme_palette(self.theme);
        self.fb.blit_wallpaper(&self.wallpaper);
        self.draw_status_bar(&pal, mon);

        let top_idx = self.z_order[WIN_COUNT - 1];
        for i in 0..WIN_COUNT {
            let idx = self.z_order[i];
            if !self.windows[idx].visible {
                continue;
            }
            let active = idx == top_idx;
            match idx {
                0 => self.draw_terminal_window(&pal, active),
                1 => self.draw_monitor_window(&pal, active, mon),
                2 => self.draw_files_window(&pal, active),
                3 => self.draw_notes_window(&pal, active),
                4 => self.draw_calc_window(&pal, active),
                _ => {}
            }
        }

        self.draw_dock(&pal);

        if self.control_center_open {
            self.draw_control_center(&pal);
        }
        if self.about_open {
            self.draw_about_sheet(&pal, mon);
        }

        self.fb.draw_cursor(self.mouse_x, self.mouse_y);
        self.fb.present();
    }

    fn draw_status_bar(&mut self, pal: &Palette, mon: &MonitorData) {
        let w = self.fb.width as i32;
        self.fb.fill_rect_alpha(0, 0, w, STATUS_H, pal.status_bg, pal.status_alpha);
        self.fb.draw_hline_alpha(0, STATUS_H - 1, w, pal.divider, 30);

        // Left: Crest logo + CrabOS + live CMOS RTC clock
        let rtc_clock = format!("{:02}:{:02}", mon.rtc_hour, mon.rtc_min);
        logo::draw_crest_mini(&mut self.fb, 20, 14, 22, 16);
        self.fb.draw_str(35, 10, "CrabOS", pal.text, 1);
        self.fb.draw_str(92, 10, &rtc_clock, pal.muted, 1);

        // Center: Dynamic Island pill
        let di_w = 204i32;
        let di_h = 20i32;
        let di_x = (w - di_w) / 2;
        let di_y = 4i32;
        self.fb.fill_rrect_alpha(di_x, di_y, di_w, di_h, 10, 0x05070E, 245);
        self.fb.draw_rrect_outline_alpha(di_x, di_y, di_w, di_h, 10, 0xFFFFFF, 42);
        let dot_col = if self.cursor_blink { IOS_EMERALD } else { 0x16A34A };
        self.fb.draw_aa_circle(di_x + 14, di_y + 10, 3, dot_col);
        let active_title = self.windows[self.z_order[WIN_COUNT - 1]].title;
        let island_txt = format!("{} * {} tasks", active_title, mon.tasks.len());
        let tw = (island_txt.len() as i32) * 8;
        let tx = (di_x + 24 + (di_w - 30 - tw) / 2).max(di_x + 24);
        self.fb.draw_str_clipped(tx, di_y + 6, 21, &island_txt, 0xF1F5F9);

        // Right: RAM readout + Wi-Fi (emerald when e1000 NIC is up!) + Battery
        let used_mb = mon.used_kib / 1024;
        let total_mb = mon.total_kib / 1024;
        let ram_txt = format!("RAM {}/{}M", used_mb, total_mb);
        let rtw = (ram_txt.len() as i32) * 8;
        self.fb.draw_str(w - 68 - rtw, 10, &ram_txt, pal.text, 1);
        self.fb.draw_wifi_icon(w - 60, 8, if mon.net_up { IOS_EMERALD } else { pal.muted });
        self.fb.draw_battery_icon(w - 39, 9, pal.text, IOS_EMERALD);
    }

    fn draw_window_frame(&mut self, pal: &Palette, win: Window, active: bool) {
        self.fb.draw_rrect_shadow(win.x, win.y, win.w, win.h, WIN_RADIUS);
        self.fb.fill_rrect_alpha(win.x, win.y, win.w, win.h, WIN_RADIUS, pal.win_bg, pal.win_alpha);
        self.fb.fill_rrect_alpha(win.x + 1, win.y + 1, win.w - 2, TITLE_H, WIN_RADIUS - 1, 0xFFFFFF, if active { 18 } else { 9 });
        self.fb.draw_hline_alpha(win.x + 10, win.y + TITLE_H, win.w - 20, pal.divider, 26);

        let rim = if active { pal.rim_active } else { pal.rim_idle };
        let rim_a = if active { pal.rim_alpha_active } else { pal.rim_alpha_idle };
        self.fb.draw_rrect_outline_alpha(win.x, win.y, win.w, win.h, WIN_RADIUS, rim, rim_a);

        let cy = win.y + TITLE_H / 2;
        self.fb.draw_aa_circle(win.x + 18, cy, 5, if active { TRAFFIC_RED } else { 0x64748B });
        self.fb.draw_aa_circle(win.x + 36, cy, 5, if active { TRAFFIC_YELLOW } else { 0x64748B });
        self.fb.draw_aa_circle(win.x + 54, cy, 5, if active { TRAFFIC_GREEN } else { 0x64748B });

        let title_w = (win.title.len() * 8) as i32;
        let tx = win.x + (win.w - title_w) / 2;
        self.fb.draw_str(tx, win.y + 12, win.title, if active { pal.text } else { pal.muted }, 1);
    }

    fn draw_terminal_window(&mut self, pal: &Palette, active: bool) {
        let win = self.windows[0];
        self.draw_window_frame(pal, win, active);

        let tx = win.x + 10;
        let ty = win.y + TITLE_H + 8;
        let tw = win.w - 20;
        let th = win.h - TITLE_H - 18;
        self.fb.fill_rrect_alpha(tx, ty, tw, th, 8, pal.term_bg, pal.term_alpha);
        self.fb.draw_rrect_outline_alpha(tx, ty, tw, th, 8, 0xFFFFFF, 22);

        let line_h = 15i32;
        let pad_x = tx + 10;
        let pad_y = ty + 8;
        let max_rows = ((th - 12) / line_h).min(TERM_ROWS as i32) as usize;
        let max_cols = ((tw - 18) / 8).min(TERM_COLS as i32) as usize;

        for r in 0..max_rows {
            let start = r * TERM_COLS;
            let row_slice = &self.term.cells[start..start + TERM_COLS];
            let Ok(line) = core::str::from_utf8(row_slice) else {
                continue;
            };
            let trimmed = line.trim_end();
            if trimmed.is_empty() {
                continue;
            }
            let color = if trimmed.starts_with("crabos:") {
                IOS_AMBER
            } else if trimmed.starts_with("[PASS]") || trimmed.starts_with("SELFTEST: ALL PASSED") {
                IOS_EMERALD
            } else if trimmed.starts_with("[FAIL]") || trimmed.starts_with("!!! KERNEL PANIC") {
                IOS_ROSE
            } else if trimmed.starts_with("[boot]")
                || trimmed.starts_with("[mm]")
                || trimmed.starts_with("[arch]")
                || trimmed.starts_with("[fs]")
                || trimmed.starts_with("[sched]")
                || trimmed.starts_with("[gui]")
                || trimmed.starts_with("[net]")
                || trimmed.starts_with("[exec]")
            {
                IOS_CYAN
            } else if trimmed.starts_with("CrabOS v") {
                IOS_CORAL
            } else {
                0xE2E8F0
            };
            self.fb.draw_str_clipped(pad_x, pad_y + (r as i32) * line_h, max_cols, trimmed, color);
        }

        if self.cursor_blink && self.term.row < max_rows {
            let cx = pad_x + (self.term.col.min(max_cols - 1) as i32) * 8;
            let cy = pad_y + (self.term.row as i32) * line_h - 1;
            self.fb.fill_rrect_alpha(cx, cy, 8, 11, 2, IOS_CORAL, 240);
        }
    }

    fn draw_pill_bar(&mut self, pal: &Palette, x: i32, y: i32, w: i32, h: i32, pct: u32, fill: u32) {
        self.fb.fill_rrect_alpha(x, y, w, h, h / 2, pal.track, 210);
        let fw = ((w as u64 * pct.min(100) as u64) / 100) as i32;
        if fw >= h {
            self.fb.fill_rrect_alpha(x, y, fw, h, h / 2, fill, 245);
        } else if fw > 2 {
            self.fb.fill_rrect_alpha(x, y, h, h, h / 2, fill, 245);
        }
    }

    fn draw_monitor_window(&mut self, pal: &Palette, active: bool, mon: &MonitorData) {
        let win = self.windows[1];
        self.draw_window_frame(pal, win, active);

        let x = win.x + 12;
        let inner_w = win.w - 24;
        let max_chars = (inner_w / 8).max(10) as usize;
        let mut y = win.y + TITLE_H + 10;

        // CPU + Disk/Net card
        self.fb.fill_rrect_alpha(x, y, inner_w, 42, 8, pal.panel_bg, pal.panel_alpha);
        self.fb.draw_rrect_outline_alpha(x, y, inner_w, 42, 8, pal.divider, 26);
        let short_model = mon.model.replace("(R)", "").replace("(TM)", "").replace("11th Gen ", "");
        self.fb.draw_str_clipped(x + 10, y + 7, max_chars - 2, &short_model, pal.text);
        let hw = format!(
            "DISK:{}  NET:{} ({}/{})",
            if mon.disk_mounted { "FAT32" } else { "RAM" },
            if mon.net_up { "UP" } else { "OFF" },
            mon.net_rx,
            mon.net_tx
        );
        self.fb.draw_str_clipped(x + 10, y + 23, max_chars - 2, &hw, if mon.net_up { IOS_EMERALD } else { pal.muted });
        y += 50;

        // Physical RAM bar
        let ram_pct = if mon.total_kib > 0 {
            ((mon.used_kib * 100) / mon.total_kib) as u32
        } else {
            0
        };
        self.fb.draw_str(x + 2, y, "PHYSICAL RAM", pal.muted, 1);
        let ram_lbl = format!("{}%", ram_pct);
        self.fb.draw_str(x + inner_w - (ram_lbl.len() as i32 * 8) - 2, y, &ram_lbl, IOS_EMERALD, 1);
        y += 12;
        self.draw_pill_bar(pal, x, y, inner_w, 8, ram_pct, IOS_EMERALD);
        y += 12;
        self.fb.draw_str_clipped(
            x + 2,
            y,
            max_chars,
            &format!("{} / {} KiB used", mon.used_kib, mon.total_kib),
            pal.text,
        );
        y += 18;

        // Kernel Heap bar
        let heap_pct = if mon.heap_total > 0 {
            ((mon.heap_used * 100) / mon.heap_total) as u32
        } else {
            0
        };
        let slab_pct = if mon.heap_allocs > 0 {
            (mon.slab_hits * 100) / mon.heap_allocs
        } else {
            100
        };
        self.fb.draw_str(x + 2, y, "KERNEL HEAP (SLAB)", pal.muted, 1);
        let h_lbl = format!("{}% slab", slab_pct);
        self.fb.draw_str(x + inner_w - (h_lbl.len() as i32 * 8) - 2, y, &h_lbl, IOS_BLUE, 1);
        y += 12;
        self.draw_pill_bar(pal, x, y, inner_w, 8, heap_pct.max(if mon.heap_used > 0 { 3 } else { 0 }), IOS_BLUE);
        y += 12;
        self.fb.draw_str_clipped(
            x + 2,
            y,
            max_chars,
            &format!("{} / {} KiB ({} allocs)", mon.heap_used / 1024, mon.heap_total / 1024, mon.heap_allocs),
            pal.text,
        );
        y += 18;

        // Processes card
        let proc_h = (win.y + win.h - y - 10).max(52);
        self.fb.fill_rrect_alpha(x, y, inner_w, proc_h, 8, pal.panel_bg, pal.panel_alpha);
        self.fb.draw_rrect_outline_alpha(x, y, inner_w, proc_h, 8, pal.divider, 26);

        let stats_line = format!("TASKS   Ticks:{}  HLT:{}", mon.ticks, mon.idle_hlt);
        self.fb.draw_str_clipped(x + 10, y + 7, max_chars - 2, &stats_line, pal.muted);
        let mut ty = y + 22;
        for t in mon.tasks.iter().take(5) {
            if ty + 14 > y + proc_h - 4 {
                break;
            }
            let (badge_col, badge_txt) = match t.state {
                executor::TaskState::Running => (IOS_EMERALD, "RUN"),
                executor::TaskState::Ready => (IOS_BLUE, "RDY"),
            };
            self.fb.fill_rrect_alpha(x + 10, ty - 2, 34, 13, 6, badge_col, 220);
            self.fb.draw_str(x + 15, ty + 1, badge_txt, 0xFFFFFF, 1);
            let row_txt = format!("{}  ({} polls)", t.name, t.polls);
            self.fb.draw_str_clipped(x + 52, ty + 1, max_chars.saturating_sub(8), &row_txt, pal.text);
            ty += 16;
        }
    }

    fn draw_files_window(&mut self, pal: &Palette, active: bool) {
        let win = self.windows[2];
        self.draw_window_frame(pal, win, active);

        let x = win.x + 12;
        let inner_w = win.w - 24;
        let max_chars = (inner_w / 8).max(10) as usize;
        let mut y = win.y + TITLE_H + 8;

        self.fb.fill_rrect_alpha(x, y, 36, 20, 10, pal.panel_bg, 220);
        self.fb.draw_rrect_outline_alpha(x, y, 36, 20, 10, pal.divider, 36);
        self.fb.draw_str(x + 14, y + 6, "<", pal.text, 1);
        self.fb.draw_str_clipped(x + 46, y + 6, max_chars.saturating_sub(6), &self.files_cwd, IOS_CYAN);
        y += 26;

        let list_h = 6 * 19 + 8;
        self.fb.fill_rrect_alpha(x, y, inner_w, list_h, 8, pal.panel_bg, pal.panel_alpha);
        self.fb.draw_rrect_outline_alpha(x, y, inner_w, list_h, 8, pal.divider, 26);

        for (i, entry) in self.files_entries.iter().take(6).enumerate() {
            let ry = y + 4 + (i as i32) * 19;
            let full = fs::canonicalize(&self.files_cwd, &entry.name);
            let selected = full == self.preview_path;
            if selected {
                self.fb.fill_rrect_alpha(x + 4, ry, inner_w - 8, 17, 6, IOS_BLUE, 220);
            }
            let txt_col = if selected { 0xFFFFFF } else { pal.text };
            if entry.is_dir {
                self.fb.draw_folder_mini(x + 10, ry + 3, if selected { 0xFFFFFF } else { IOS_BLUE });
                self.fb.draw_str_clipped(x + 28, ry + 5, max_chars - 5, &format!("{}/", entry.name), txt_col);
            } else {
                let sz = format!("{}B", entry.size);
                self.fb.draw_str_clipped(x + 12, ry + 5, max_chars - sz.len() - 4, &entry.name, txt_col);
                self.fb.draw_str(
                    x + inner_w - (sz.len() as i32 * 8) - 10,
                    ry + 5,
                    &sz,
                    if selected { 0xDBEAFE } else { pal.muted },
                    1,
                );
            }
        }
        y += list_h + 10;

        let prev_h = (win.y + win.h - y - 10).max(48);
        self.fb.fill_rrect_alpha(x, y, inner_w, prev_h, 8, pal.term_bg, pal.term_alpha);
        self.fb.draw_rrect_outline_alpha(x, y, inner_w, prev_h, 8, 0xFFFFFF, 22);
        self.fb.draw_str_clipped(
            x + 10,
            y + 7,
            max_chars - 2,
            &format!("Quick Look: {}", self.preview_path),
            IOS_CORAL,
        );
        self.fb.draw_hline_alpha(x + 8, y + 20, inner_w - 16, 0xFFFFFF, 28);

        let mut py = y + 26;
        for line in &self.preview_lines {
            if py + 10 > y + prev_h - 4 {
                break;
            }
            self.fb.draw_str_clipped(x + 10, py, max_chars - 2, line, 0xE2E8F0);
            py += 13;
        }
    }

    fn draw_notes_window(&mut self, pal: &Palette, active: bool) {
        let win = self.windows[3];
        self.draw_window_frame(pal, win, active);

        let x = win.x + 12;
        let inner_w = win.w - 24;
        let by = win.y + TITLE_H + 8;

        // Toolbar: Save + Reload + Status pill
        self.fb.fill_rrect_alpha(x, by, 58, 22, 11, IOS_BLUE, 240);
        self.fb.draw_str(x + 13, by + 7, "Save", 0xFFFFFF, 1);

        self.fb.fill_rrect_alpha(x + 66, by, 68, 22, 11, pal.panel_bg, 220);
        self.fb.draw_rrect_outline_alpha(x + 66, by, 68, 22, 11, pal.divider, 36);
        self.fb.draw_str(x + 76, by + 7, "Reload", pal.text, 1);

        let st_col = if self.notes.dirty { IOS_AMBER } else { IOS_EMERALD };
        self.fb.draw_str(x + 146, by + 7, self.notes.status, st_col, 1);
        let ptxt = &self.notes.path;
        let pw = (ptxt.len() as i32) * 8;
        self.fb.draw_str(win.x + win.w - 14 - pw, by + 7, ptxt, pal.muted, 1);

        // Editor panel
        let ey = by + 30;
        let eh = (win.y + win.h - ey - 12).max(80);
        self.fb.fill_rrect_alpha(x, ey, inner_w, eh, 10, pal.term_bg, pal.term_alpha);
        self.fb.draw_rrect_outline_alpha(x, ey, inner_w, eh, 10, if active { IOS_AMBER } else { 0xFFFFFF }, if active { 75 } else { 24 });

        let max_cols = ((inner_w - 20) / 8).max(10) as usize;
        let max_rows = ((eh - 18) / 15).max(1) as usize;
        let mut row = 0usize;
        let mut col = 0usize;
        for ch in self.notes.text.chars() {
            if ch == '\n' {
                row += 1;
                col = 0;
                continue;
            }
            if row >= max_rows {
                break;
            }
            if col >= max_cols {
                row += 1;
                col = 0;
                if row >= max_rows {
                    break;
                }
            }
            self.fb.draw_char(x + 10 + (col as i32) * 8, ey + 10 + (row as i32) * 15, ch as u8, 0xF1F5F9, 1);
            col += 1;
        }
        if active && self.cursor_blink && row < max_rows {
            self.fb.fill_rrect_alpha(x + 10 + (col as i32) * 8, ey + 9 + (row as i32) * 15, 2, 11, 1, IOS_AMBER, 250);
        }
    }

    fn draw_calc_window(&mut self, pal: &Palette, active: bool) {
        let win = self.windows[4];
        self.draw_window_frame(pal, win, active);

        let dx = win.x + 16;
        let dy = win.y + TITLE_H + 8;
        let dw = win.w - 32;

        // Readout display
        self.fb.fill_rrect_alpha(dx, dy, dw, 56, 12, pal.term_bg, 225);
        self.fb.draw_rrect_outline_alpha(dx, dy, dw, 56, 12, 0xFFFFFF, 26);
        let hint = self.calc.expr_hint();
        if !hint.is_empty() {
            let hw = (hint.len() as i32) * 8;
            self.fb.draw_str(dx + dw - hw - 10, dy + 8, &hint, pal.muted, 1);
        }
        let val = self.calc.display();
        let vw = (val.len() as i32) * 16;
        let vx = (dx + dw - vw - 10).max(dx + 8);
        self.fb.draw_str(vx, dy + 28, &val, 0xFFFFFF, 2);

        let gx = dx;
        let gy = dy + 66;
        let bw = 50;
        let bh = 46;
        let gap = 8;

        let rows: [[(&str, u32, u32); 4]; 4] = [
            [("C", 0x94A3B8, 0x0F172A), ("+/-", 0x94A3B8, 0x0F172A), ("%", 0x94A3B8, 0x0F172A), ("/", IOS_CORAL, 0xFFFFFF)],
            [("7", 0x263244, 0xFFFFFF), ("8", 0x263244, 0xFFFFFF), ("9", 0x263244, 0xFFFFFF), ("*", IOS_CORAL, 0xFFFFFF)],
            [("4", 0x263244, 0xFFFFFF), ("5", 0x263244, 0xFFFFFF), ("6", 0x263244, 0xFFFFFF), ("-", IOS_CORAL, 0xFFFFFF)],
            [("1", 0x263244, 0xFFFFFF), ("2", 0x263244, 0xFFFFFF), ("3", 0x263244, 0xFFFFFF), ("+", IOS_CORAL, 0xFFFFFF)],
        ];

        for (r, row) in rows.iter().enumerate() {
            for (c, &(label, bg, fg)) in row.iter().enumerate() {
                let bx = gx + (c as i32) * (bw + gap);
                let by = gy + (r as i32) * (bh + gap);
                self.fb.fill_rrect_alpha(bx, by, bw, bh, 23, bg, 235);
                self.fb.draw_rrect_outline_alpha(bx, by, bw, bh, 23, 0xFFFFFF, 32);
                let lw = (label.len() * 8) as i32;
                self.fb.draw_str(bx + (bw - lw) / 2, by + (bh - 8) / 2, label, fg, 1);
            }
        }

        // Bottom row: wide '0', '<-', '='
        let by = gy + 4 * (bh + gap);
        self.fb.fill_rrect_alpha(gx, by, bw * 2 + gap, bh, 23, 0x263244, 235);
        self.fb.draw_rrect_outline_alpha(gx, by, bw * 2 + gap, bh, 23, 0xFFFFFF, 32);
        self.fb.draw_str(gx + 22, by + (bh - 8) / 2, "0", 0xFFFFFF, 1);

        let b2x = gx + 2 * (bw + gap);
        self.fb.fill_rrect_alpha(b2x, by, bw, bh, 23, 0x263244, 235);
        self.fb.draw_rrect_outline_alpha(b2x, by, bw, bh, 23, 0xFFFFFF, 32);
        self.fb.draw_str(b2x + (bw - 16) / 2, by + (bh - 8) / 2, "<-", 0xFFFFFF, 1);

        let b3x = gx + 3 * (bw + gap);
        self.fb.fill_rrect_alpha(b3x, by, bw, bh, 23, IOS_CORAL, 248);
        self.fb.draw_rrect_outline_alpha(b3x, by, bw, bh, 23, 0xFFFFFF, 45);
        self.fb.draw_str(b3x + (bw - 8) / 2, by + (bh - 8) / 2, "=", 0xFFFFFF, 1);
    }

    fn draw_dock(&mut self, pal: &Palette) {
        let (dx, dy, dw, dh) = self.dock_rect();
        self.fb.draw_rrect_shadow(dx, dy, dw, dh, 18);
        self.fb.fill_rrect_alpha(dx, dy, dw, dh, 18, pal.dock_bg, pal.dock_alpha);
        self.fb.draw_rrect_outline_alpha(dx, dy, dw, dh, 18, 0xFFFFFF, 78);

        let offsets = [16, 68, 120, 172, 224, 276, 328, 394];
        for (i, &ox) in offsets.iter().enumerate() {
            let ix = dx + ox;
            let iy = dy + 7;
            self.fb.draw_dock_icon_glyph(i, ix, iy);

            let is_open = match i {
                0 => self.about_open,
                1..=5 => self.windows[i - 1].visible,
                6 => self.control_center_open,
                _ => false,
            };
            if is_open {
                let dot_col = if (i == 0 && self.about_open)
                    || ((1..=5).contains(&i) && (i - 1) == self.z_order[WIN_COUNT - 1])
                {
                    0xFFFFFF
                } else {
                    0xCBD5E1
                };
                self.fb.draw_aa_circle(ix + 21, dy + 54, 2, dot_col);
            }
        }

        self.fb.draw_vline_alpha(dx + 381, dy + 12, 36, pal.divider, 60);
    }

    fn draw_about_sheet(&mut self, pal: &Palette, mon: &MonitorData) {
        let (ax, ay, aw, ah) = self.about_rect();
        self.fb.draw_rrect_shadow(ax, ay, aw, ah, 18);
        self.fb.fill_rrect_alpha(ax, ay, aw, ah, 18, pal.win_bg, 232);
        self.fb.fill_rrect_alpha(ax + 1, ay + 1, aw - 2, 118, 17, 0xFFFFFF, 14);
        self.fb.draw_rrect_outline_alpha(ax, ay, aw, ah, 18, 0xFFFFFF, 82);

        self.fb.draw_aa_circle(ax + 18, ay + 18, 5, TRAFFIC_RED);

        let ecx = ax + aw / 2;
        let ecy = ay + 66;
        self.fb.fill_rrect_alpha(ecx - 58, ecy - 46, 116, 92, 22, 0x0A0F1E, 210);
        self.fb.fill_rrect_alpha(ecx - 58, ecy - 46, 116, 92, 22, 0xF97316, 28);
        self.fb.draw_rrect_outline_alpha(ecx - 58, ecy - 46, 116, 92, 22, 0xFFFFFF, 42);
        logo::draw_crest_on_fb(&mut self.fb, ecx, ecy + 1, 102, 76, 255);

        let title = "CrabOS";
        self.fb.draw_str(ecx - (title.len() as i32 * 16) / 2, ay + 124, title, pal.text, 2);
        let sub = "v1.0.0  x86_64 Pure Rust OS";
        self.fb.draw_str(ecx - (sub.len() as i32 * 8) / 2, ay + 146, sub, IOS_CORAL, 1);

        let card_x = ax + 18;
        let card_w = aw - 36;
        let card_y = ay + 168;
        self.fb.fill_rrect_alpha(card_x, card_y, card_w, 86, 12, pal.panel_bg, 210);
        self.fb.draw_rrect_outline_alpha(card_x, card_y, card_w, 86, 12, pal.divider, 32);

        extern "C" {
            static __kernel_start: u8;
            static __kernel_end: u8;
        }
        let k_kib = (core::ptr::addr_of!(__kernel_end) as usize
            - core::ptr::addr_of!(__kernel_start) as usize)
            / 1024;
        let short_model = mon.model.replace("(R)", "").replace("(TM)", "").replace("11th Gen ", "");
        let row1 = format!("Kernel : {} KiB  |  Heap : 16 MiB", k_kib);
        let row2 = format!("Disk   : {}  |  Net: {}", if mon.disk_mounted { "FAT32" } else { "RAMFS" }, if mon.net_up { "e1000" } else { "off" });
        let row3 = format!("CPU    : {}", short_model);
        let row4 = format!("Ring3  : ELF64 /bin  |  Wall: {}", self.wallpaper_style.name());
        self.fb.draw_str_clipped(card_x + 12, card_y + 10, 36, &row1, pal.text);
        self.fb.draw_str_clipped(card_x + 12, card_y + 28, 36, &row2, IOS_EMERALD);
        self.fb.draw_str_clipped(card_x + 12, card_y + 46, 36, &row3, pal.muted);
        self.fb.draw_str_clipped(card_x + 12, card_y + 64, 36, &row4, IOS_CYAN);

        let bx = ecx - 48;
        let by = ay + ah - 42;
        self.fb.fill_rrect_alpha(bx, by, 96, 28, 14, IOS_BLUE, 245);
        self.fb.draw_rrect_outline_alpha(bx, by, 96, 28, 14, 0xFFFFFF, 55);
        self.fb.draw_str(ecx - 16, by + 10, "Done", 0xFFFFFF, 1);
    }

    fn draw_control_center(&mut self, pal: &Palette) {
        let (cx, cy, cw, ch) = self.cc_rect();
        self.fb.draw_rrect_shadow(cx, cy, cw, ch, 16);
        self.fb.fill_rrect_alpha(cx, cy, cw, ch, 16, pal.win_bg, 224);
        self.fb.draw_rrect_outline_alpha(cx, cy, cw, ch, 16, 0xFFFFFF, 68);

        self.fb.draw_str(cx + 14, cy + 12, "Control Center", pal.text, 1);

        let tiles = [
            (34, format!("Theme: {}", self.theme.name()), IOS_BLUE),
            (76, format!("Wallpaper: {}", self.wallpaper_style.name()), IOS_CORAL),
            (118, String::from("Reset Layout"), IOS_EMERALD),
            (160, String::from("Shut Down"), IOS_ROSE),
        ];

        for (ry, label, dot) in tiles {
            let h = if ry == 160 { 28 } else { 32 };
            self.fb.fill_rrect_alpha(cx + 12, cy + ry, cw - 24, h, 10, pal.tile_bg, 220);
            self.fb.draw_rrect_outline_alpha(cx + 12, cy + ry, cw - 24, h, 10, pal.divider, 26);
            self.fb.draw_aa_circle(cx + 26, cy + ry + h / 2, 5, dot);
            self.fb.draw_str_clipped(cx + 38, cy + ry + (h - 8) / 2, 22, &label, pal.text);
        }
    }
}
