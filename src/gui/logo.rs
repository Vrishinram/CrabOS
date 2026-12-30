use alloc::vec::Vec;

use super::fb::{blend_rgb_pub, lerp_rgb, Framebuffer};
use super::font;

const MAX_VERTS: usize = 48;
const MAX_XINGS: usize = 32;

/// Pure-integer cubic Bezier evaluation at parameter t / steps.
#[inline]
fn cubic_pt(
    p0: (i32, i32),
    p1: (i32, i32),
    p2: (i32, i32),
    p3: (i32, i32),
    t: i32,
    steps: i32,
) -> (i32, i32) {
    let u = steps - t;
    let s3 = (steps as i64) * (steps as i64) * (steps as i64);
    let b0 = (u as i64) * (u as i64) * (u as i64);
    let b1 = 3 * (u as i64) * (u as i64) * (t as i64);
    let b2 = 3 * (u as i64) * (t as i64) * (t as i64);
    let b3 = (t as i64) * (t as i64) * (t as i64);
    let x = (b0 * p0.0 as i64 + b1 * p1.0 as i64 + b2 * p2.0 as i64 + b3 * p3.0 as i64) / s3;
    let y = (b0 * p0.1 as i64 + b1 * p1.1 as i64 + b2 * p2.1 as i64 + b3 * p3.1 as i64) / s3;
    (x as i32, y as i32)
}

#[inline]
fn map_sub(pt: (i32, i32), x0_4: i32, y0_4: i32, w: i32, h: i32, mirror: bool) -> (i32, i32) {
    let cx = if mirror { 160 - pt.0 } else { pt.0 };
    // Map canonical 160x120 coordinates directly into 4x subpixel space
    let sx = x0_4 + (cx * w * 4) / 160;
    let sy = y0_4 + (pt.1 * h * 4) / 120;
    (sx, sy)
}

fn push_cubic(
    out: &mut [(i32, i32); MAX_VERTS],
    len: &mut usize,
    p0: (i32, i32),
    p1: (i32, i32),
    p2: (i32, i32),
    p3: (i32, i32),
    steps: i32,
    x0_4: i32,
    y0_4: i32,
    w: i32,
    h: i32,
    mirror: bool,
) {
    for t in 1..=steps {
        if *len < MAX_VERTS {
            out[*len] = map_sub(cubic_pt(p0, p1, p2, p3, t, steps), x0_4, y0_4, w, h, mirror);
            *len += 1;
        }
    }
}

/// 4x4 supersampled integer scanline polygon rasterizer (even-odd rule, vertical gradient, alpha).
fn fill_poly_aa_buf(
    buf: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    pts: &[(i32, i32)],
    top_rgb: u32,
    bot_rgb: u32,
    alpha: u8,
) {
    let n = pts.len();
    if n < 3 || alpha == 0 {
        return;
    }

    let mut min_x4 = pts[0].0;
    let mut max_x4 = pts[0].0;
    let mut min_y4 = pts[0].1;
    let mut max_y4 = pts[0].1;
    for &(px, py) in &pts[1..] {
        if px < min_x4 { min_x4 = px; }
        if px > max_x4 { max_x4 = px; }
        if py < min_y4 { min_y4 = py; }
        if py > max_y4 { max_y4 = py; }
    }

    let px_min = (min_x4 >> 2).max(0);
    let px_max = ((max_x4 + 3) >> 2).min(buf_w as i32 - 1);
    let py_min = (min_y4 >> 2).max(0);
    let py_max = ((max_y4 + 3) >> 2).min(buf_h as i32 - 1);
    if px_min > px_max || py_min > py_max {
        return;
    }

    let span_w = (px_max - px_min + 1) as usize;
    let mut cov = alloc::vec![0u8; span_w];
    let y_range = (py_max - py_min).max(1) as u32;
    let alpha_u32 = alpha as u32;

    for py in py_min..=py_max {
        cov.fill(0);
        let row_t = (((py - py_min) as u32) * 255) / y_range;
        let col = lerp_rgb(top_rgb, bot_rgb, row_t);

        for sy in 0..4 {
            let y_sub = py * 4 + sy;
            let mut xs = [0i32; MAX_XINGS];
            let mut xlen = 0usize;

            for i in 0..n {
                let a = pts[i];
                let b = pts[(i + 1) % n];
                if (a.1 <= y_sub && b.1 > y_sub) || (b.1 <= y_sub && a.1 > y_sub) {
                    let dy = (b.1 - a.1) as i64;
                    let ix = a.0 + (((y_sub - a.1) as i64 * (b.0 - a.0) as i64) / dy) as i32;
                    if xlen < MAX_XINGS {
                        xs[xlen] = ix;
                        xlen += 1;
                    }
                }
            }

            // Simple insertion sort on tiny intersection list
            for i in 1..xlen {
                let key = xs[i];
                let mut j = i;
                while j > 0 && xs[j - 1] > key {
                    xs[j] = xs[j - 1];
                    j -= 1;
                }
                xs[j] = key;
            }

            let mut k = 0usize;
            while k + 1 < xlen {
                let s4 = xs[k];
                let e4 = xs[k + 1];
                if e4 > s4 {
                    let rx0 = (s4 >> 2).max(px_min);
                    let rx1 = ((e4 + 3) >> 2).min(px_max + 1);
                    for rx in rx0..rx1 {
                        let p0 = rx * 4;
                        let p1 = p0 + 4;
                        let ov = (e4.min(p1) - s4.max(p0)).max(0) as u8;
                        cov[(rx - px_min) as usize] = cov[(rx - px_min) as usize].saturating_add(ov);
                    }
                }
                k += 2;
            }
        }

        let row_off = (py as usize) * buf_w + (px_min as usize);
        for (i, &c) in cov.iter().enumerate() {
            if c > 0 {
                let eff = ((c as u32) * alpha_u32) / 16;
                if eff > 0 {
                    buf[row_off + i] = blend_rgb_pub(buf[row_off + i], col, eff);
                }
            }
        }
    }
}

fn draw_quad(
    buf: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    q: [(i32, i32); 4],
    x0_4: i32,
    y0_4: i32,
    w: i32,
    h: i32,
    mirror: bool,
    top_rgb: u32,
    bot_rgb: u32,
    alpha: u8,
) {
    let pts = [
        map_sub(q[0], x0_4, y0_4, w, h, mirror),
        map_sub(q[1], x0_4, y0_4, w, h, mirror),
        map_sub(q[2], x0_4, y0_4, w, h, mirror),
        map_sub(q[3], x0_4, y0_4, w, h, mirror),
    ];
    fill_poly_aa_buf(buf, buf_w, buf_h, &pts, top_rgb, bot_rgb, alpha);
}

fn draw_pincer(
    buf: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    x0_4: i32,
    y0_4: i32,
    w: i32,
    h: i32,
    mirror: bool,
    top_rgb: u32,
    bot_rgb: u32,
    alpha: u8,
) {
    let mut pts = [(0i32, 0i32); MAX_VERTS];
    let mut len = 1usize;
    pts[0] = map_sub((42, 54), x0_4, y0_4, w, h, mirror);
    push_cubic(&mut pts, &mut len, (42, 54), (14, 44), (12, 12), (38, 6), 7, x0_4, y0_4, w, h, mirror);
    push_cubic(&mut pts, &mut len, (38, 6), (30, 16), (31, 30), (46, 38), 6, x0_4, y0_4, w, h, mirror);
    push_cubic(&mut pts, &mut len, (46, 38), (50, 32), (52, 24), (50, 16), 5, x0_4, y0_4, w, h, mirror);
    push_cubic(&mut pts, &mut len, (50, 16), (60, 28), (56, 48), (42, 54), 6, x0_4, y0_4, w, h, mirror);
    fill_poly_aa_buf(buf, buf_w, buf_h, &pts[..len], top_rgb, bot_rgb, alpha);
}

fn draw_shell(
    buf: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    x0_4: i32,
    y0_4: i32,
    w: i32,
    h: i32,
    top_rgb: u32,
    bot_rgb: u32,
    alpha: u8,
) {
    let mut pts = [(0i32, 0i32); MAX_VERTS];
    let mut len = 1usize;
    pts[0] = map_sub((80, 28), x0_4, y0_4, w, h, false);
    push_cubic(&mut pts, &mut len, (80, 28), (106, 28), (122, 46), (118, 68), 6, x0_4, y0_4, w, h, false);
    push_cubic(&mut pts, &mut len, (118, 68), (114, 86), (98, 96), (80, 96), 6, x0_4, y0_4, w, h, false);
    push_cubic(&mut pts, &mut len, (80, 96), (62, 96), (46, 86), (42, 68), 6, x0_4, y0_4, w, h, false);
    push_cubic(&mut pts, &mut len, (42, 68), (38, 46), (54, 28), (80, 28), 6, x0_4, y0_4, w, h, false);
    fill_poly_aa_buf(buf, buf_w, buf_h, &pts[..len], top_rgb, bot_rgb, alpha);
}

#[allow(clippy::too_many_arguments)]
fn draw_crest_core(
    buf: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    cx: i32,
    cy: i32,
    w: i32,
    h: i32,
    body_top: u32,
    body_bot: u32,
    chevron_rgb: u32,
    core_top: u32,
    core_bot: u32,
    alpha: u8,
    detail: bool,
) {
    let x0_4 = (cx - w / 2) * 4;
    let y0_4 = (cy - h / 2) * 4;

    let leg_top = [(46, 68), (16, 74), (22, 81), (49, 75)];
    let leg_mid = [(50, 78), (22, 90), (30, 96), (56, 84)];
    let leg_bot = [(58, 87), (38, 104), (48, 107), (66, 91)];

    let a90 = ((alpha as u32) * 90 / 100) as u8;
    let a80 = ((alpha as u32) * 80 / 100) as u8;

    for mirror in [false, true] {
        draw_quad(buf, buf_w, buf_h, leg_top, x0_4, y0_4, w, h, mirror, body_top, body_bot, alpha);
        draw_quad(buf, buf_w, buf_h, leg_mid, x0_4, y0_4, w, h, mirror, body_top, body_bot, a90);
        draw_quad(buf, buf_w, buf_h, leg_bot, x0_4, y0_4, w, h, mirror, body_top, body_bot, a80);
        draw_pincer(buf, buf_w, buf_h, x0_4, y0_4, w, h, mirror, body_top, body_bot, alpha);
    }

    draw_shell(buf, buf_w, buf_h, x0_4, y0_4, w, h, body_top, body_bot, alpha);

    if detail {
        // Negative-space crown chevron
        let chev = [
            map_sub((57, 52), x0_4, y0_4, w, h, false),
            map_sub((80, 39), x0_4, y0_4, w, h, false),
            map_sub((103, 52), x0_4, y0_4, w, h, false),
            map_sub((97, 59), x0_4, y0_4, w, h, false),
            map_sub((80, 49), x0_4, y0_4, w, h, false),
            map_sub((63, 59), x0_4, y0_4, w, h, false),
        ];
        let chev_a = ((alpha as u32) * 210 / 255) as u8;
        fill_poly_aa_buf(buf, buf_w, buf_h, &chev, chevron_rgb, chevron_rgb, chev_a);
    }

    // Radiant golden-coral diamond core
    let core = [
        map_sub((62, 66), x0_4, y0_4, w, h, false),
        map_sub((80, 56), x0_4, y0_4, w, h, false),
        map_sub((98, 66), x0_4, y0_4, w, h, false),
        map_sub((80, 84), x0_4, y0_4, w, h, false),
    ];
    fill_poly_aa_buf(buf, buf_w, buf_h, &core, core_top, core_bot, alpha);

    if detail {
        let shine = [
            map_sub((70, 67), x0_4, y0_4, w, h, false),
            map_sub((80, 61), x0_4, y0_4, w, h, false),
            map_sub((90, 67), x0_4, y0_4, w, h, false),
            map_sub((80, 76), x0_4, y0_4, w, h, false),
        ];
        let shine_a = ((alpha as u32) * 115 / 255) as u8;
        fill_poly_aa_buf(buf, buf_w, buf_h, &shine, 0xFFFFFF, 0xFFFFFF, shine_a);
    }
}

/// Renders the soft radial glow + Crest emblem + spaced CRABOS wordmark directly into a wallpaper buffer.
pub fn draw_crest_on_buf(
    buf: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    cx: i32,
    cy: i32,
    w: i32,
    h: i32,
    alpha: u8,
    glow_rgb: u32,
) {
    // Soft radial halo glow behind wallpaper emblem
    let gr = (w * 72) / 100;
    let gr2 = (gr as i64) * (gr as i64);
    let y0 = (cy - gr).max(0);
    let y1 = (cy + gr).min(buf_h as i32 - 1);
    let x0 = (cx - gr).max(0);
    let x1 = (cx + gr).min(buf_w as i32 - 1);
    for py in y0..=y1 {
        let dy = (py - cy) as i64;
        let row = (py as usize) * buf_w;
        for px in x0..=x1 {
            let dx = (px - cx) as i64;
            let d2 = dx * dx + dy * dy;
            if d2 < gr2 {
                let lin = (((gr2 - d2) * 255) / gr2) as u32;
                let ga = ((lin * lin) / 255) * 65 / 255;
                buf[row + (px as usize)] = blend_rgb_pub(buf[row + (px as usize)], glow_rgb, ga);
            }
        }
    }

    draw_crest_core(
        buf, buf_w, buf_h, cx, cy, w, h, 0xFFFFFF, 0xFFE4E6, 0x1E1B2E, 0xFDE047, 0xF97316, alpha, true,
    );

    // Subtle centered "CRABOS" wordmark below emblem (precomputed into wallpaper)
    let word = b"CRABOS";
    let scale = 2usize;
    let gap = 10i32;
    let total_w = (word.len() as i32) * (8 * scale as i32) + ((word.len() as i32 - 1) * gap);
    let mut tx = cx - total_w / 2;
    let ty = cy + h / 2 + 12;
    for &ch in word {
        let g = font::glyph(ch);
        for (ry, &bits) in g.iter().enumerate() {
            if bits == 0 {
                continue;
            }
            for rx in 0..8 {
                if (bits & (0x80 >> rx)) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = tx + (rx * scale + sx) as i32;
                            let py = ty + (ry * scale + sy) as i32;
                            if px >= 0 && py >= 0 && (px as usize) < buf_w && (py as usize) < buf_h {
                                let idx = (py as usize) * buf_w + (px as usize);
                                buf[idx] = blend_rgb_pub(buf[idx], 0xFFFFFF, 138);
                            }
                        }
                    }
                }
            }
        }
        tx += (8 * scale as i32) + gap;
    }
}

/// Draws the full-color Crest logo onto the Framebuffer backbuffer (Dock squircle & About Hero).
pub fn draw_crest_on_fb(fb: &mut Framebuffer, cx: i32, cy: i32, w: i32, h: i32, alpha: u8) {
    let bw = fb.width;
    let bh = fb.height;
    let back: &mut Vec<u32> = fb.back_mut();
    draw_crest_core(
        back, bw, bh, cx, cy, w, h, 0xFFFFFF, 0xFFE4E6, 0x1E1B2E, 0xFDE047, 0xF97316, alpha, true,
    );
}

/// Draws the compact coral-and-gold Crest mark for the top-left Status Bar.
pub fn draw_crest_mini(fb: &mut Framebuffer, cx: i32, cy: i32, w: i32, h: i32) {
    let bw = fb.width;
    let bh = fb.height;
    let back: &mut Vec<u32> = fb.back_mut();
    draw_crest_core(
        back, bw, bh, cx, cy, w, h, 0xFB923C, 0xF43F5E, 0x1E1B2E, 0xFDE047, 0xF97316, 255, false,
    );
}
