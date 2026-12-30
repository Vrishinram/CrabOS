use alloc::vec;
use alloc::vec::Vec;

use super::font::{self, FONT_H, FONT_W};
use crate::mm::frame::{align_down, align_up, PAGE_SIZE};
use crate::mm::multiboot::FramebufferInfo;
use crate::mm::paging::{self, NO_EXECUTE, PRESENT, WRITABLE, WRITE_THROUGH};

pub const FB_VIRT_START: u64 = 0x6000_0000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WallpaperStyle {
    Aurora,
    Sunset,
    Ocean,
}

impl WallpaperStyle {
    pub fn name(self) -> &'static str {
        match self {
            WallpaperStyle::Aurora => "Aurora",
            WallpaperStyle::Sunset => "Sunset",
            WallpaperStyle::Ocean => "Ocean",
        }
    }

    pub fn next(self) -> Self {
        match self {
            WallpaperStyle::Aurora => WallpaperStyle::Sunset,
            WallpaperStyle::Sunset => WallpaperStyle::Ocean,
            WallpaperStyle::Ocean => WallpaperStyle::Aurora,
        }
    }
}

/// 12x18 crisp pointer arrow: '.' transparent, 'B' dark outline, 'W' white fill
const CURSOR_ART: [&[u8; 12]; 18] = [
    b"B...........",
    b"BB..........",
    b"BWB.........",
    b"BWWB........",
    b"BWWWB.......",
    b"BWWWWB......",
    b"BWWWWWB.....",
    b"BWWWWWWB....",
    b"BWWWWWWWB...",
    b"BWWWWWWWWB..",
    b"BWWWWWWWWWBB",
    b"BWWWWWBBBBB.",
    b"BWWBWWB.....",
    b"BWB.BWWB....",
    b"BB..BWWB....",
    b"B....BWWB...",
    b".....BWWB...",
    b"......BB....",
];

#[inline(always)]
pub fn lerp_rgb(a: u32, b: u32, t: u32) -> u32 {
    let t = t.min(255);
    let inv = 255 - t;
    let ar = (a >> 16) & 0xFF;
    let ag = (a >> 8) & 0xFF;
    let ab = a & 0xFF;
    let br = (b >> 16) & 0xFF;
    let bg = (b >> 8) & 0xFF;
    let bb = b & 0xFF;
    let r = (ar * inv + br * t) / 255;
    let g = (ag * inv + bg * t) / 255;
    let bl = (ab * inv + bb * t) / 255;
    (r << 16) | (g << 8) | bl
}

#[inline(always)]
pub fn blend_rgb_pub(dst: u32, src: u32, alpha: u32) -> u32 {
    blend_rgb(dst, src, alpha)
}

#[inline(always)]
fn blend_rgb(dst: u32, src: u32, alpha: u32) -> u32 {
    if alpha >= 255 {
        return src;
    }
    if alpha == 0 {
        return dst;
    }
    let inv = 255 - alpha;
    let dr = (dst >> 16) & 0xFF;
    let dg = (dst >> 8) & 0xFF;
    let db = dst & 0xFF;
    let sr = (src >> 16) & 0xFF;
    let sg = (src >> 8) & 0xFF;
    let sb = src & 0xFF;
    let r = (sr * alpha + dr * inv) / 255;
    let g = (sg * alpha + dg * inv) / 255;
    let b = (sb * alpha + db * inv) / 255;
    (r << 16) | (g << 8) | b
}

#[inline]
fn isqrt_u32(n: u32) -> u32 {
    let mut op = n;
    let mut res = 0u32;
    let mut one = 1u32 << 30;
    while one > op {
        one >>= 2;
    }
    while one != 0 {
        if op >= res + one {
            op -= res + one;
            res = (res >> 1) + one;
        } else {
            res >>= 1;
        }
        one >>= 2;
    }
    res
}

struct Orb {
    x: i32,
    y: i32,
    r: i32,
    color: u32,
    strength: u32, // 0..255
}

/// Precompute a smooth 4-orb iOS mesh-gradient wallpaper using pure integer math.
pub fn generate_wallpaper(width: usize, height: usize, style: WallpaperStyle) -> Vec<u32> {
    let w = width as i32;
    let h = height as i32;

    let (base_top, base_bot, orbs) = match style {
        WallpaperStyle::Aurora => (
            0x090E21u32,
            0x121833u32,
            [
                Orb { x: w / 5, y: h / 5, r: (w * 62) / 100, color: 0x2563EB, strength: 195 },
                Orb { x: (w * 82) / 100, y: h / 4, r: (w * 58) / 100, color: 0x7C3AED, strength: 190 },
                Orb { x: (w * 24) / 100, y: (h * 88) / 100, r: (w * 60) / 100, color: 0xF97316, strength: 150 },
                Orb { x: (w * 80) / 100, y: (h * 84) / 100, r: (w * 56) / 100, color: 0xEC4899, strength: 155 },
            ],
        ),
        WallpaperStyle::Sunset => (
            0x140A22u32,
            0x21112Eu32,
            [
                Orb { x: (w * 18) / 100, y: (h * 22) / 100, r: (w * 60) / 100, color: 0xF59E0B, strength: 175 },
                Orb { x: (w * 78) / 100, y: (h * 20) / 100, r: (w * 58) / 100, color: 0xFB7185, strength: 190 },
                Orb { x: (w * 26) / 100, y: (h * 86) / 100, r: (w * 62) / 100, color: 0x4F46E5, strength: 185 },
                Orb { x: (w * 84) / 100, y: (h * 82) / 100, r: (w * 58) / 100, color: 0xA855F7, strength: 180 },
            ],
        ),
        WallpaperStyle::Ocean => (
            0x061224u32,
            0x0A1F33u32,
            [
                Orb { x: (w * 18) / 100, y: (h * 20) / 100, r: (w * 60) / 100, color: 0x0EA5E9, strength: 185 },
                Orb { x: (w * 82) / 100, y: (h * 24) / 100, r: (w * 56) / 100, color: 0x1D4ED8, strength: 195 },
                Orb { x: (w * 26) / 100, y: (h * 88) / 100, r: (w * 60) / 100, color: 0x0D9488, strength: 175 },
                Orb { x: (w * 82) / 100, y: (h * 82) / 100, r: (w * 56) / 100, color: 0x10B981, strength: 155 },
            ],
        ),
    };

    let mut out = vec![0u32; width * height];
    let r2s: [i64; 4] = [
        (orbs[0].r as i64) * (orbs[0].r as i64),
        (orbs[1].r as i64) * (orbs[1].r as i64),
        (orbs[2].r as i64) * (orbs[2].r as i64),
        (orbs[3].r as i64) * (orbs[3].r as i64),
    ];

    for y in 0..height {
        let yi = y as i32;
        let vt = ((y * 255) / height.max(1)) as u32;
        let base = lerp_rgb(base_top, base_bot, vt);
        let row_start = y * width;

        for x in 0..width {
            let xi = x as i32;
            let mut acc = base;
            for i in 0..4 {
                let dx = (xi - orbs[i].x) as i64;
                let dy = (yi - orbs[i].y) as i64;
                let d2 = dx * dx + dy * dy;
                let r2 = r2s[i];
                if d2 < r2 {
                    let lin = (((r2 - d2) * 255) / r2) as u32;
                    let smooth = (lin * lin) / 255;
                    let alpha = (smooth * orbs[i].strength) / 255;
                    acc = blend_rgb(acc, orbs[i].color, alpha);
                }
            }
            out[row_start + x] = acc;
        }
    }

    let glow = match style {
        WallpaperStyle::Aurora => 0xF97316,
        WallpaperStyle::Sunset => 0xFB7185,
        WallpaperStyle::Ocean => 0x0EA5E9,
    };
    super::logo::draw_crest_on_buf(
        &mut out,
        width,
        height,
        w / 2,
        h / 2 - 22,
        248,
        186,
        142,
        glow,
    );

    out
}

pub struct Framebuffer {
    pub width: usize,
    pub height: usize,
    pitch: usize,
    bpp: u8,
    red_pos: u8,
    green_pos: u8,
    blue_pos: u8,
    is_bgrx32: bool,
    vram_ptr: *mut u8,
    back: Vec<u32>,
}

unsafe impl Send for Framebuffer {}

impl Framebuffer {
    pub fn new(info: FramebufferInfo) -> Result<Self, &'static str> {
        let width = info.width as usize;
        let height = info.height as usize;
        let pitch = info.pitch as usize;
        let byte_len = pitch.checked_mul(height).ok_or("framebuffer size overflow")?;

        let phys_start = align_down(info.addr, PAGE_SIZE);
        let phys_end = align_up(info.addr.saturating_add(byte_len as u64), PAGE_SIZE);
        let offset = (info.addr - phys_start) as usize;

        let mut phys = phys_start;
        let mut virt = FB_VIRT_START;
        let flags = PRESENT | WRITABLE | NO_EXECUTE | WRITE_THROUGH;
        while phys < phys_end {
            paging::map_page(virt, phys, flags)?;
            phys += PAGE_SIZE;
            virt += PAGE_SIZE;
        }

        let is_bgrx32 = info.bpp == 32 && info.red_pos == 16 && info.green_pos == 8 && info.blue_pos == 0;
        let back = vec![0x0009_0E21u32; width * height];

        Ok(Self {
            width,
            height,
            pitch,
            bpp: info.bpp,
            red_pos: info.red_pos,
            green_pos: info.green_pos,
            blue_pos: info.blue_pos,
            is_bgrx32,
            vram_ptr: (FB_VIRT_START as usize + offset) as *mut u8,
            back,
        })
    }

    pub fn blit_wallpaper(&mut self, wp: &[u32]) {
        if wp.len() == self.back.len() {
            self.back.copy_from_slice(wp);
        }
    }

    #[inline(always)]
    pub fn put_pixel(&mut self, x: i32, y: i32, rgb: u32) {
        if x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height {
            self.back[(y as usize) * self.width + (x as usize)] = rgb;
        }
    }

    #[inline(always)]
    pub fn blend_pixel(&mut self, x: i32, y: i32, rgb: u32, alpha: u8) {
        if alpha == 0 || x < 0 || y < 0 || (x as usize) >= self.width || (y as usize) >= self.height {
            return;
        }
        let idx = (y as usize) * self.width + (x as usize);
        self.back[idx] = blend_rgb(self.back[idx], rgb, alpha as u32);
    }

    #[inline]
    fn blend_span(&mut self, y: i32, x0: i32, x1: i32, rgb: u32, alpha: u8) {
        if alpha == 0 || y < 0 || (y as usize) >= self.height {
            return;
        }
        let sx = x0.max(0) as usize;
        let ex = x1.min(self.width as i32).max(0) as usize;
        if sx >= ex {
            return;
        }
        let row = (y as usize) * self.width;
        if alpha == 255 {
            self.back[row + sx..row + ex].fill(rgb);
        } else {
            let a = alpha as u32;
            for p in &mut self.back[row + sx..row + ex] {
                *p = blend_rgb(*p, rgb, a);
            }
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        self.fill_rect_alpha(x, y, w, h, rgb, 255);
    }

    pub fn fill_rect_alpha(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32, alpha: u8) {
        if w <= 0 || h <= 0 || alpha == 0 {
            return;
        }
        let y0 = y.max(0);
        let y1 = (y + h).min(self.height as i32);
        for py in y0..y1 {
            self.blend_span(py, x, x + w, rgb, alpha);
        }
    }

    pub fn draw_hline_alpha(&mut self, x: i32, y: i32, w: i32, rgb: u32, alpha: u8) {
        self.blend_span(y, x, x + w, rgb, alpha);
    }

    pub fn draw_vline_alpha(&mut self, x: i32, y: i32, h: i32, rgb: u32, alpha: u8) {
        if h <= 0 || alpha == 0 {
            return;
        }
        let y0 = y.max(0);
        let y1 = (y + h).min(self.height as i32);
        for py in y0..y1 {
            self.blend_pixel(x, py, rgb, alpha);
        }
    }

    /// Computes anti-aliased signed-distance coverage (0..=255) for a rounded rectangle pixel.
    #[inline]
    fn rrect_cov(px: i32, py: i32, x: i32, y: i32, w: i32, h: i32, r: i32) -> u32 {
        let r = r.max(0).min(w / 2).min(h / 2);
        if r == 0 {
            return 255;
        }
        let cx = if px < x + r {
            x + r - px - 1
        } else if px >= x + w - r {
            px - (x + w - r)
        } else {
            return 255;
        };
        let cy = if py < y + r {
            y + r - py - 1
        } else if py >= y + h - r {
            py - (y + h - r)
        } else {
            return 255;
        };

        let dx = cx * 16 + 8;
        let dy = cy * 16 + 8;
        let d = isqrt_u32((dx * dx + dy * dy) as u32) as i32;
        let outer = r * 16;
        if d <= outer - 8 {
            255
        } else if d >= outer + 8 {
            0
        } else {
            (((outer + 8 - d) * 255) / 16) as u32
        }
    }

    pub fn fill_rrect_alpha(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, rgb: u32, alpha: u8) {
        if w <= 0 || h <= 0 || alpha == 0 {
            return;
        }
        let r = r.max(0).min(w / 2).min(h / 2);
        if r == 0 {
            self.fill_rect_alpha(x, y, w, h, rgb, alpha);
            return;
        }
        let a_u32 = alpha as u32;
        // Middle solid band
        for py in (y + r)..(y + h - r) {
            self.blend_span(py, x, x + w, rgb, alpha);
        }
        // Top and bottom corner bands with smooth AA
        for py in y..(y + r) {
            self.blend_span(py, x + r, x + w - r, rgb, alpha);
            for px in x..(x + r) {
                let cov = Self::rrect_cov(px, py, x, y, w, h, r);
                let eff = ((cov * a_u32) / 255) as u8;
                self.blend_pixel(px, py, rgb, eff);
            }
            for px in (x + w - r)..(x + w) {
                let cov = Self::rrect_cov(px, py, x, y, w, h, r);
                let eff = ((cov * a_u32) / 255) as u8;
                self.blend_pixel(px, py, rgb, eff);
            }
        }
        for py in (y + h - r)..(y + h) {
            self.blend_span(py, x + r, x + w - r, rgb, alpha);
            for px in x..(x + r) {
                let cov = Self::rrect_cov(px, py, x, y, w, h, r);
                let eff = ((cov * a_u32) / 255) as u8;
                self.blend_pixel(px, py, rgb, eff);
            }
            for px in (x + w - r)..(x + w) {
                let cov = Self::rrect_cov(px, py, x, y, w, h, r);
                let eff = ((cov * a_u32) / 255) as u8;
                self.blend_pixel(px, py, rgb, eff);
            }
        }
    }

    pub fn fill_rrect_gradient_v(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        r: i32,
        top_rgb: u32,
        bot_rgb: u32,
    ) {
        if w <= 0 || h <= 0 {
            return;
        }
        let r = r.max(0).min(w / 2).min(h / 2);
        let denom = (h - 1).max(1) as u32;
        for row in 0..h {
            let py = y + row;
            let t = ((row as u32) * 255) / denom;
            let col = lerp_rgb(top_rgb, bot_rgb, t);
            if row >= r && row < h - r {
                self.blend_span(py, x, x + w, col, 255);
            } else {
                self.blend_span(py, x + r, x + w - r, col, 255);
                for px in x..(x + r) {
                    let cov = Self::rrect_cov(px, py, x, y, w, h, r) as u8;
                    self.blend_pixel(px, py, col, cov);
                }
                for px in (x + w - r)..(x + w) {
                    let cov = Self::rrect_cov(px, py, x, y, w, h, r) as u8;
                    self.blend_pixel(px, py, col, cov);
                }
            }
        }
        // Subtle glossy top highlight like iOS squircle icons
        self.draw_hline_alpha(x + r, y + 1, w - 2 * r, 0xFFFFFF, 68);
    }

    /// Crisp 1px anti-aliased rounded glass rim outline.
    pub fn draw_rrect_outline_alpha(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, rgb: u32, alpha: u8) {
        if w <= 2 || h <= 2 || alpha == 0 {
            return;
        }
        let r = r.max(0).min(w / 2).min(h / 2);
        self.blend_span(y, x + r, x + w - r, rgb, alpha);
        self.blend_span(y + h - 1, x + r, x + w - r, rgb, alpha);
        self.draw_vline_alpha(x, y + r, h - 2 * r, rgb, alpha);
        self.draw_vline_alpha(x + w - 1, y + r, h - 2 * r, rgb, alpha);

        let outer = r * 16;
        let inner = outer - 16;
        let a_u32 = alpha as u32;
        for corner in 0..4 {
            let (xs, ys) = match corner {
                0 => (x..x + r, y..y + r),
                1 => (x + w - r..x + w, y..y + r),
                2 => (x..x + r, y + h - r..y + h),
                _ => (x + w - r..x + w, y + h - r..y + h),
            };
            for py in ys {
                for px in xs.clone() {
                    let cx = if px < x + r { x + r - px - 1 } else { px - (x + w - r) };
                    let cy = if py < y + r { y + r - py - 1 } else { py - (y + h - r) };
                    let dx = cx * 16 + 8;
                    let dy = cy * 16 + 8;
                    let d = isqrt_u32((dx * dx + dy * dy) as u32) as i32;
                    let dist_to_ring = (d - (outer - 8)).abs();
                    if d <= outer + 8 && d >= inner - 8 && dist_to_ring < 12 {
                        let cov = (((12 - dist_to_ring) * 255) / 12) as u32;
                        let eff = ((cov * a_u32) / 255) as u8;
                        self.blend_pixel(px, py, rgb, eff);
                    }
                }
            }
        }
    }

    pub fn draw_rrect_shadow(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32) {
        self.fill_rrect_alpha(x - 2, y + 6, w + 4, h + 4, r + 3, 0x000000, 32);
        self.fill_rrect_alpha(x, y + 4, w, h + 2, r + 1, 0x000000, 48);
    }

    pub fn draw_aa_circle(&mut self, cx: i32, cy: i32, r: i32, rgb: u32) {
        let outer = r * 16;
        for dy in -r..=r {
            for dx in -r..=r {
                let d = isqrt_u32(((dx * 16) * (dx * 16) + (dy * 16) * (dy * 16)) as u32) as i32;
                if d <= outer - 8 {
                    self.put_pixel(cx + dx, cy + dy, rgb);
                } else if d < outer + 8 {
                    let cov = (((outer + 8 - d) * 255) / 16) as u8;
                    self.blend_pixel(cx + dx, cy + dy, rgb, cov);
                }
            }
        }
    }

    pub fn draw_wifi_icon(&mut self, x: i32, y: i32, rgb: u32) {
        // 3 clean stepped arcs + dot
        self.draw_hline_alpha(x + 2, y + 1, 10, rgb, 230);
        self.draw_hline_alpha(x + 1, y + 2, 2, rgb, 230);
        self.draw_hline_alpha(x + 11, y + 2, 2, rgb, 230);

        self.draw_hline_alpha(x + 4, y + 4, 6, rgb, 230);
        self.put_pixel(x + 3, y + 5, rgb);
        self.put_pixel(x + 10, y + 5, rgb);

        self.draw_hline_alpha(x + 5, y + 7, 4, rgb, 230);
        self.fill_rect(x + 6, y + 9, 2, 2, rgb);
    }

    pub fn draw_battery_icon(&mut self, x: i32, y: i32, fg: u32, fill: u32) {
        self.draw_rrect_outline_alpha(x, y, 22, 11, 3, fg, 210);
        self.fill_rect_alpha(x + 22, y + 3, 2, 5, fg, 190);
        self.fill_rrect_alpha(x + 2, y + 2, 16, 7, 1, fill, 240);
    }

    pub fn draw_folder_mini(&mut self, x: i32, y: i32, rgb: u32) {
        self.fill_rect(x, y + 1, 5, 2, rgb);
        self.fill_rrect_alpha(x, y + 2, 12, 8, 1, rgb, 235);
        self.draw_hline_alpha(x + 1, y + 3, 10, 0xFFFFFF, 65);
    }

    #[inline]
    pub fn back_mut(&mut self) -> &mut Vec<u32> {
        &mut self.back
    }

    pub fn draw_dock_icon_glyph(&mut self, kind: usize, x: i32, y: i32) {
        match kind {
            // CrabOS Brand Squircle: glossy coral-to-rose gradient + Crest emblem
            0 => {
                self.fill_rrect_gradient_v(x, y, 42, 42, 10, 0xFB923C, 0xE11D48);
                self.draw_rrect_outline_alpha(x, y, 42, 42, 10, 0xFFFFFF, 68);
                super::logo::draw_crest_on_fb(self, x + 21, y + 21, 34, 26, 255);
            }
            // Terminal: emerald ">_"
            1 => {
                self.fill_rrect_gradient_v(x, y, 42, 42, 10, 0x263244, 0x0F172A);
                self.draw_rrect_outline_alpha(x, y, 42, 42, 10, 0xFFFFFF, 45);
                self.draw_str(x + 10, y + 14, ">", 0x34D399, 2);
                self.fill_rect(x + 24, y + 27, 9, 3, 0xE2E8F0);
            }
            // Monitor: sky-to-blue gradient + crisp pulse bars
            2 => {
                self.fill_rrect_gradient_v(x, y, 42, 42, 10, 0x38BDF8, 0x1D4ED8);
                self.draw_rrect_outline_alpha(x, y, 42, 42, 10, 0xFFFFFF, 55);
                self.fill_rrect_alpha(x + 9, y + 22, 5, 11, 2, 0xFFFFFF, 235);
                self.fill_rrect_alpha(x + 17, y + 13, 5, 20, 2, 0xFFFFFF, 245);
                self.fill_rrect_alpha(x + 25, y + 18, 5, 15, 2, 0xFFFFFF, 235);
                self.fill_rrect_alpha(x + 33, y + 10, 3, 23, 1, 0xFFFFFF, 190);
            }
            // Files: Apple blue gradient + white folder
            3 => {
                self.fill_rrect_gradient_v(x, y, 42, 42, 10, 0x60A5FA, 0x2563EB);
                self.draw_rrect_outline_alpha(x, y, 42, 42, 10, 0xFFFFFF, 55);
                self.fill_rrect_alpha(x + 9, y + 12, 11, 6, 2, 0xFFFFFF, 230);
                self.fill_rrect_alpha(x + 9, y + 15, 24, 17, 3, 0xFFFFFF, 245);
                self.draw_hline_alpha(x + 10, y + 18, 22, 0x93C5FD, 180);
            }
            // Notes: classic Apple Notes yellow cap + white ruled paper
            4 => {
                self.fill_rrect_gradient_v(x, y, 42, 42, 10, 0xFFFFFF, 0xE2E8F0);
                self.fill_rrect_alpha(x + 1, y + 1, 40, 12, 9, 0xFBBF24, 255);
                self.fill_rect(x + 1, y + 8, 40, 5, 0xF59E0B);
                self.draw_hline_alpha(x + 8, y + 19, 26, 0x94A3B8, 180);
                self.draw_hline_alpha(x + 8, y + 25, 26, 0x94A3B8, 180);
                self.draw_hline_alpha(x + 8, y + 31, 18, 0x94A3B8, 180);
                self.draw_rrect_outline_alpha(x, y, 42, 42, 10, 0xFFFFFF, 65);
            }
            // Calculator: dark slate body + 4 mini iOS keys including coral '='
            5 => {
                self.fill_rrect_gradient_v(x, y, 42, 42, 10, 0x334155, 0x0F172A);
                self.draw_rrect_outline_alpha(x, y, 42, 42, 10, 0xFFFFFF, 50);
                self.fill_rrect_alpha(x + 8, y + 7, 26, 8, 3, 0x020617, 230);
                self.draw_aa_circle(x + 13, y + 22, 4, 0x64748B);
                self.draw_aa_circle(x + 25, y + 22, 4, 0x64748B);
                self.draw_aa_circle(x + 13, y + 32, 4, 0x64748B);
                self.fill_rrect_alpha(x + 21, y + 28, 13, 8, 4, 0xFF7A2F, 250);
            }
            // Control Center: indigo-to-violet gradient + dual toggle pills
            6 => {
                self.fill_rrect_gradient_v(x, y, 42, 42, 10, 0x818CF8, 0x4F46E5);
                self.draw_rrect_outline_alpha(x, y, 42, 42, 10, 0xFFFFFF, 55);
                self.fill_rrect_alpha(x + 9, y + 11, 24, 9, 4, 0xFFFFFF, 110);
                self.draw_aa_circle(x + 28, y + 15, 4, 0xFFFFFF);
                self.fill_rrect_alpha(x + 9, y + 23, 24, 9, 4, 0xFFFFFF, 110);
                self.draw_aa_circle(x + 14, y + 27, 4, 0xFFFFFF);
            }
            // Wallpaper cycler: teal-to-violet prism gradient + sun
            _ => {
                self.fill_rrect_gradient_v(x, y, 42, 42, 10, 0x0EA5E9, 0x7C3AED);
                self.draw_rrect_outline_alpha(x, y, 42, 42, 10, 0xFFFFFF, 55);
                self.draw_aa_circle(x + 21, y + 21, 7, 0xFFFFFF);
                self.fill_rect(x + 20, y + 8, 2, 4, 0xFFFFFF);
                self.fill_rect(x + 20, y + 30, 2, 4, 0xFFFFFF);
                self.fill_rect(x + 8, y + 20, 4, 2, 0xFFFFFF);
                self.fill_rect(x + 30, y + 20, 4, 2, 0xFFFFFF);
            }
        }
    }

    pub fn draw_char(&mut self, x: i32, y: i32, ch: u8, fg: u32, scale: usize) {
        if scale == 0 || ch < 0x20 || ch > 0x7E {
            return;
        }
        let g = font::glyph(ch);
        for (ry, &bits) in g.iter().enumerate() {
            if bits == 0 {
                continue;
            }
            for rx in 0..FONT_W {
                if (bits & (0x80 >> rx)) != 0 {
                    if scale == 1 {
                        self.put_pixel(x + rx as i32, y + ry as i32, fg);
                    } else {
                        self.fill_rect(
                            x + (rx * scale) as i32,
                            y + (ry * scale) as i32,
                            scale as i32,
                            scale as i32,
                            fg,
                        );
                    }
                }
            }
        }
    }

    pub fn draw_str(&mut self, x: i32, y: i32, s: &str, fg: u32, scale: usize) {
        let step = (FONT_W * scale) as i32;
        let mut cx = x;
        for b in s.bytes() {
            if b == b'\n' {
                break;
            }
            self.draw_char(cx, y, b, fg, scale);
            cx += step;
            if cx >= self.width as i32 {
                break;
            }
        }
    }

    pub fn draw_str_clipped(&mut self, x: i32, y: i32, max_chars: usize, s: &str, fg: u32) {
        let mut cx = x;
        for (i, b) in s.bytes().enumerate() {
            if i >= max_chars || b == b'\n' {
                break;
            }
            self.draw_char(cx, y, b, fg, 1);
            cx += FONT_W as i32;
        }
    }

    pub fn draw_cursor(&mut self, mx: i32, my: i32) {
        for (ry, row) in CURSOR_ART.iter().enumerate() {
            for (rx, &px) in row.iter().enumerate() {
                if px != b'.' {
                    self.blend_pixel(mx + rx as i32 + 2, my + ry as i32 + 2, 0x000000, 95);
                }
            }
        }
        for (ry, row) in CURSOR_ART.iter().enumerate() {
            for (rx, &px) in row.iter().enumerate() {
                match px {
                    b'B' => self.put_pixel(mx + rx as i32, my + ry as i32, 0x0B1021),
                    b'W' => self.put_pixel(mx + rx as i32, my + ry as i32, 0xFFFFFF),
                    _ => {}
                }
            }
        }
    }

    pub fn present(&self) {
        unsafe {
            if self.is_bgrx32 {
                if self.pitch == self.width * 4 {
                    core::ptr::copy_nonoverlapping(
                        self.back.as_ptr() as *const u8,
                        self.vram_ptr,
                        self.back.len() * 4,
                    );
                } else {
                    for y in 0..self.height {
                        let src = self.back.as_ptr().add(y * self.width) as *const u8;
                        let dst = self.vram_ptr.add(y * self.pitch);
                        core::ptr::copy_nonoverlapping(src, dst, self.width * 4);
                    }
                }
            } else if self.bpp == 32 {
                for y in 0..self.height {
                    let row_dst = self.vram_ptr.add(y * self.pitch) as *mut u32;
                    let row_src = &self.back[y * self.width..(y + 1) * self.width];
                    for (x, &rgb) in row_src.iter().enumerate() {
                        let r = (rgb >> 16) & 0xFF;
                        let g = (rgb >> 8) & 0xFF;
                        let b = rgb & 0xFF;
                        let packed = (r << self.red_pos) | (g << self.green_pos) | (b << self.blue_pos);
                        row_dst.add(x).write_volatile(packed);
                    }
                }
            } else if self.bpp == 24 {
                for y in 0..self.height {
                    let row_dst = self.vram_ptr.add(y * self.pitch);
                    let row_src = &self.back[y * self.width..(y + 1) * self.width];
                    for (x, &rgb) in row_src.iter().enumerate() {
                        let p = row_dst.add(x * 3);
                        p.write_volatile((rgb & 0xFF) as u8);
                        p.add(1).write_volatile(((rgb >> 8) & 0xFF) as u8);
                        p.add(2).write_volatile(((rgb >> 16) & 0xFF) as u8);
                    }
                }
            }
        }
    }

    #[allow(dead_code)]
    pub const fn font_height(&self) -> usize {
        FONT_H
    }
}
