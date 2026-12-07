//! Pure-Rust Windows resource generator (zero external crates or rc.exe required).
//! Embeds a crisp multi-resolution (16/24/32/48/64px DIB + 256px compressed PNG)
//! pure transparent lightbulb icon (matching the System Tray icon) and Windows
//! `VS_VERSION_INFO` metadata into both `SmartBulbLAN.exe` and `SmartBulbLAN-CLI.exe`.

use std::env;
use std::fs;
use std::path::PathBuf;

const DIB_ICON_SIZES: &[u32] = &[16, 24, 32, 48, 64];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let pkg_ver = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "1.0.0".to_string());

    let gui_res = out_dir.join("smartbulb_gui.res");
    let cli_res = out_dir.join("smartbulb_cli.res");

    let mut gui_icons: Vec<(u32, Vec<u8>)> = Vec::with_capacity(DIB_ICON_SIZES.len() + 1);
    let mut cli_icons: Vec<(u32, Vec<u8>)> = Vec::with_capacity(DIB_ICON_SIZES.len() + 1);
    for &sz in DIB_ICON_SIZES {
        gui_icons.push((sz, render_icon_dib(sz, false)));
        cli_icons.push((sz, render_icon_dib(sz, true)));
    }
    gui_icons.push((256, render_icon_png(256, false)));
    cli_icons.push((256, render_icon_png(256, true)));

    let gui_bytes = build_win32_res(
        &gui_icons,
        &pkg_ver,
        "SmartBulb-LAN — Local Wi-Fi, BYOK Cloud & BLE Smart Bulb Controller",
        "SmartBulbLAN",
        "SmartBulbLAN.exe",
        true,
    );
    let cli_bytes = build_win32_res(
        &cli_icons,
        &pkg_ver,
        "SmartBulb-LAN CLI — Scriptable Smart Bulb Controller (LAN / Cloud / BLE)",
        "SmartBulbLAN-CLI",
        "SmartBulbLAN-CLI.exe",
        false,
    );

    fs::write(&gui_res, gui_bytes).expect("Failed to write smartbulb_gui.res");
    fs::write(&cli_res, cli_bytes).expect("Failed to write smartbulb_cli.res");

    println!("cargo:rustc-link-arg-bin=SmartBulbLAN={}", gui_res.display());
    println!("cargo:rustc-link-arg-bin=SmartBulbLAN-CLI={}", cli_res.display());
}

// =========================================================================
// PROCEDURAL SUPERSAMPLED PURE-LIGHTBULB RENDERER (MATCHES SYSTEM TRAY)
// =========================================================================

#[derive(Clone, Copy)]
struct Rgba {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

impl Rgba {
    const TRANSPARENT: Self = Self { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    #[inline]
    fn from_u8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: a as f32 / 255.0,
        }
    }

    #[inline]
    fn over(src: Self, dst: Self) -> Self {
        let out_a = src.a + dst.a * (1.0 - src.a);
        if out_a <= 1e-6 {
            return Self::TRANSPARENT;
        }
        Self {
            r: (src.r * src.a + dst.r * dst.a * (1.0 - src.a)) / out_a,
            g: (src.g * src.a + dst.g * dst.a * (1.0 - src.a)) / out_a,
            b: (src.b * src.a + dst.b * dst.a * (1.0 - src.a)) / out_a,
            a: out_a,
        }
    }
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn sd_rounded_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

#[inline]
fn dist_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len2 = vx * vx + vy * vy;
    let t = if len2 > 1e-8 {
        ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = px - (ax + t * vx);
    let dy = py - (ay + t * vy);
    (dx * dx + dy * dy).sqrt()
}

/// Evaluates the pure transparent lightbulb artwork (exact System Tray silhouette & palette,
/// analytically anti-aliased so it stays razor-sharp from 16px all the way up to 256px).
/// When `is_cli == true`, adds a crisp emerald `>_` terminal badge in the bottom-right corner
/// while keeping the lightbulb silhouette completely transparent (no background box).
fn sample_bulb_icon(fx: f32, fy: f32, is_cli: bool) -> Rgba {
    let dx = fx - 16.0;
    let dy = fy - 12.2;
    let dist = (dx * dx + dy * dy).sqrt();

    let mut col = Rgba::TRANSPARENT;

    // 1. Soft outer golden glow halo around the lit glass dome
    if dist > 9.0 && dist < 15.0 {
        let t = (1.0 - (dist - 9.2).max(0.0) / 5.8).clamp(0.0, 1.0);
        let alpha = (t * t * 155.0) as u8;
        col = Rgba::from_u8(250, 204, 21, alpha);
    }

    // 2. Smooth union of glass dome (circle r=9.4) + tapered neck (y=17.5..23.0)
    let neck_half_w = 5.6 - ((fy - 18.0).clamp(0.0, 5.0)) * 0.25;
    let d_dome = dist - 9.4;
    let d_neck_x = dx.abs() - neck_half_w;
    let d_neck_y = (17.6 - fy).max(fy - 23.0);
    let d_neck = d_neck_x.max(d_neck_y);
    let d_glass = d_dome.min(d_neck);

    if d_glass <= 0.35 {
        let cov = 1.0 - smoothstep(-0.25, 0.35, d_glass);
        // Inner amber rim (~1.25 units thick) blending smoothly into warm 3D glass interior
        let rim_t = smoothstep(-1.45, -0.95, d_glass);
        let hx = fx - 13.0;
        let hy = fy - 9.0;
        let hd = (hx * hx + hy * hy).sqrt();
        let hl = (1.0 - hd / 10.2).clamp(0.0, 1.0);

        let ir = 252.0f32;
        let ig = (186.0 + hl * 66.0).min(255.0);
        let ib = (28.0 + hl * 155.0).min(255.0);

        let r = (ir * (1.0 - rim_t) + 217.0 * rim_t).round() as u8;
        let g = (ig * (1.0 - rim_t) + 119.0 * rim_t).round() as u8;
        let b = (ib * (1.0 - rim_t) + 6.0 * rim_t).round() as u8;
        let a = (cov * 255.0).round() as u8;
        col = Rgba::over(Rgba::from_u8(r, g, b, a), col);
    }

    // 3. Metallic screw base (y=23..28) with crisp smooth ridges + rounded bottom contact (y=28..30)
    let d_base_x = dx.abs() - 4.35;
    let d_base_y = (23.0 - fy).max(fy - 27.9);
    let d_base = d_base_x.max(d_base_y);
    if d_base <= 0.30 {
        let cov = 1.0 - smoothstep(-0.25, 0.30, d_base);
        let wave = ((fy - 23.0) * std::f32::consts::PI).sin();
        let ridge_t = smoothstep(-0.35, 0.35, wave);
        let shade = 1.0 - (dx.abs() / 5.5).clamp(0.0, 0.25);
        let r = ((100.0 + 62.0 * ridge_t) * shade).round() as u8;
        let g = ((116.0 + 60.0 * ridge_t) * shade).round() as u8;
        let b = ((139.0 + 58.0 * ridge_t) * shade).round() as u8;
        let a = (cov * 255.0).round() as u8;
        col = Rgba::over(Rgba::from_u8(r, g, b, a), col);
    }

    let tip_half_w = (2.7 - ((fy - 27.9).clamp(0.0, 2.2)) * 0.45).max(0.8);
    let d_tip = (dx.abs() - tip_half_w).max((27.85 - fy).max(fy - 29.85));
    if d_tip <= 0.30 {
        let cov = 1.0 - smoothstep(-0.25, 0.30, d_tip);
        let a = (cov * 255.0).round() as u8;
        col = Rgba::over(Rgba::from_u8(71, 85, 105, a), col);
    }

    // 4. Optional sleek CLI `>_` terminal badge in bottom-right corner (transparent background preserved!)
    if is_cli {
        let d_badge = sd_rounded_box(fx, fy, 23.8, 24.4, 6.7, 5.4, 1.8);
        if d_badge <= 0.35 {
            let cov = 1.0 - smoothstep(-0.22, 0.35, d_badge);
            let border_t = smoothstep(-1.15, -0.70, d_badge);
            let r = (11.0 * (1.0 - border_t) + 34.0 * border_t).round() as u8;
            let g = (22.0 * (1.0 - border_t) + 197.0 * border_t).round() as u8;
            let b = (34.0 * (1.0 - border_t) + 94.0 * border_t).round() as u8;
            let a = (cov * 250.0).round() as u8;
            col = Rgba::over(Rgba::from_u8(r, g, b, a), col);

            // Crisp `>` chevron and `_` cursor in terminal green (#4ADE80)
            let d_gt1 = dist_segment(fx, fy, 19.7, 22.1, 22.9, 24.4);
            let d_gt2 = dist_segment(fx, fy, 22.9, 24.4, 19.7, 26.7);
            let d_us = dist_segment(fx, fy, 24.1, 26.7, 27.9, 26.7);
            let d_glyph = d_gt1.min(d_gt2).min(d_us) - 0.72;
            if d_glyph <= 0.30 {
                let gcov = 1.0 - smoothstep(-0.22, 0.30, d_glyph);
                col = Rgba::over(Rgba::from_u8(74, 222, 128, (gcov * 255.0).round() as u8), col);
            }
        }
    }

    col
}

/// Samples a `size x size` top-down RGBA pixel grid with 4x4 supersampling.
fn render_rgba_top_down(size: u32, is_cli: bool) -> Vec<u8> {
    let w = size as usize;
    let h = size as usize;
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let mut ar = 0.0f32;
            let mut ag = 0.0f32;
            let mut ab = 0.0f32;
            let mut aa = 0.0f32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = x as f32 + (sx as f32 + 0.5) * 0.25;
                    let py = y as f32 + (sy as f32 + 0.5) * 0.25;
                    let fx = (px / w as f32) * 32.0;
                    let fy = (py / h as f32) * 32.0;
                    let s = sample_bulb_icon(fx, fy, is_cli);
                    ar += s.r * s.a;
                    ag += s.g * s.a;
                    ab += s.b * s.a;
                    aa += s.a;
                }
            }
            let a = (aa / 16.0).clamp(0.0, 1.0);
            let (r, g, b) = if aa > 1e-5 {
                (
                    ((ar / aa).clamp(0.0, 1.0) * 255.0).round() as u8,
                    ((ag / aa).clamp(0.0, 1.0) * 255.0).round() as u8,
                    ((ab / aa).clamp(0.0, 1.0) * 255.0).round() as u8,
                )
            } else {
                (0, 0, 0)
            };
            rgba.push(r);
            rgba.push(g);
            rgba.push(b);
            rgba.push((a * 255.0).round() as u8);
        }
    }
    rgba
}

/// Renders one `size x size` icon entry as a Win32 32-bit DIB (`BITMAPINFOHEADER` + bottom-up BGRA + AND mask).
fn render_icon_dib(size: u32, is_cli: bool) -> Vec<u8> {
    let rgba = render_rgba_top_down(size, is_cli);
    let w = size as usize;
    let h = size as usize;
    let xor_len = w * h * 4;
    let and_row_bytes = (size.div_ceil(32) * 4) as usize;
    let and_len = and_row_bytes * h;

    let mut dib = Vec::with_capacity(40 + xor_len + and_len);
    push_u32(&mut dib, 40); // biSize
    push_u32(&mut dib, size); // biWidth
    push_u32(&mut dib, size * 2); // biHeight (XOR + AND)
    push_u16(&mut dib, 1); // biPlanes
    push_u16(&mut dib, 32); // biBitCount
    push_u32(&mut dib, 0); // biCompression (BI_RGB)
    push_u32(&mut dib, (xor_len + and_len) as u32); // biSizeImage
    push_u32(&mut dib, 0);
    push_u32(&mut dib, 0);
    push_u32(&mut dib, 0);
    push_u32(&mut dib, 0);

    let mut and_mask = vec![0u8; and_len];
    for row_idx in 0..h {
        let src_y = h - 1 - row_idx;
        let row_off = src_y * w * 4;
        for x in 0..w {
            let idx = row_off + x * 4;
            let r = rgba[idx];
            let g = rgba[idx + 1];
            let b = rgba[idx + 2];
            let a = rgba[idx + 3];
            dib.push(b);
            dib.push(g);
            dib.push(r);
            dib.push(a);
            if a < 16 {
                let byte_idx = row_idx * and_row_bytes + (x / 8);
                and_mask[byte_idx] |= 0x80 >> (x % 8);
            }
        }
    }
    dib.extend_from_slice(&and_mask);
    dib
}

// =========================================================================
// PURE-RUST COMPRESSED 32-BIT RGBA PNG ENCODER FOR 256x256 VISTA+ ICON
// (PNG Sub filter + RFC 1951 Fixed-Huffman LZ77 RLE -> ~15 KB for 256x256!)
// =========================================================================

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65_521;
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + byte as u32) % MOD_ADLER;
        b = (b + a) % MOD_ADLER;
    }
    (b << 16) | a
}

struct BitWriter {
    bytes: Vec<u8>,
    cur: u32,
    nbits: u8,
}

impl BitWriter {
    fn new(cap: usize) -> Self {
        Self { bytes: Vec::with_capacity(cap), cur: 0, nbits: 0 }
    }

    #[inline]
    fn write_bits_lsb(&mut self, val: u32, count: u8) {
        self.cur |= val << self.nbits;
        self.nbits += count;
        while self.nbits >= 8 {
            self.bytes.push((self.cur & 0xFF) as u8);
            self.cur >>= 8;
            self.nbits -= 8;
        }
    }

    #[inline]
    fn write_bits_msb(&mut self, val: u32, count: u8) {
        for i in (0..count).rev() {
            self.write_bits_lsb((val >> i) & 1, 1);
        }
    }

    #[inline]
    fn write_fixed_lit(&mut self, sym: u16) {
        if sym <= 143 {
            self.write_bits_msb(0b0011_0000 + sym as u32, 8);
        } else if sym <= 255 {
            self.write_bits_msb(0b1_1001_0000 + (sym - 144) as u32, 9);
        } else if sym <= 279 {
            self.write_bits_msb(sym as u32 - 256, 7);
        } else {
            self.write_bits_msb(0b1100_0000 + (sym - 280) as u32, 8);
        }
    }

    fn write_match(&mut self, len: usize, dist: usize) {
        const LEN_BASE: [usize; 29] = [
            3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99,
            115, 131, 163, 195, 227, 258,
        ];
        const LEN_EXTRA: [u8; 29] = [
            0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
        ];
        const DIST_BASE: [usize; 30] = [
            1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025,
            1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
        ];
        const DIST_EXTRA: [u8; 30] = [
            0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12,
            12, 13, 13,
        ];

        let mut li = 28;
        for i in 0..28 {
            if len < LEN_BASE[i + 1] {
                li = i;
                break;
            }
        }
        self.write_fixed_lit(257 + li as u16);
        if LEN_EXTRA[li] > 0 {
            self.write_bits_lsb((len - LEN_BASE[li]) as u32, LEN_EXTRA[li]);
        }

        let mut di = 29;
        for i in 0..29 {
            if dist < DIST_BASE[i + 1] {
                di = i;
                break;
            }
        }
        self.write_bits_msb(di as u32, 5);
        if DIST_EXTRA[di] > 0 {
            self.write_bits_lsb((dist - DIST_BASE[di]) as u32, DIST_EXTRA[di]);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.nbits > 0 {
            self.bytes.push((self.cur & 0xFF) as u8);
        }
        self.bytes
    }
}

/// Fast RFC 1950 zlib + RFC 1951 Fixed-Huffman LZ77 compressor (shrinks 256x256 RGBA PNG to ~12-18 KB).
fn zlib_compress_fixed(raw: &[u8], row_stride: usize) -> Vec<u8> {
    let mut bw = BitWriter::new(raw.len() / 8 + 64);
    bw.bytes.push(0x78); // CMF
    bw.bytes.push(0x01); // FLG
    bw.write_bits_lsb(1, 1); // BFINAL = 1
    bw.write_bits_lsb(1, 2); // BTYPE = 01 (Fixed Huffman)

    let cand_dists = [1usize, 4, row_stride, row_stride * 2];
    let mut i = 0usize;
    let n = raw.len();
    while i < n {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        if i + 3 <= n {
            for &d in &cand_dists {
                if d == 0 || d > i || d > 32_768 {
                    continue;
                }
                let max_l = (n - i).min(258);
                let mut l = 0usize;
                while l < max_l && raw[i - d + l] == raw[i + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_dist = d;
                    if best_len == 258 {
                        break;
                    }
                }
            }
        }
        if best_len >= 3 {
            bw.write_match(best_len, best_dist);
            i += best_len;
        } else {
            bw.write_fixed_lit(raw[i] as u16);
            i += 1;
        }
    }
    bw.write_fixed_lit(256); // End of block
    let mut out = bw.finish();
    out.extend_from_slice(&adler32(raw).to_be_bytes());
    out
}

fn png_chunk(kind: &[u8; 4], data: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_in = Vec::with_capacity(4 + data.len());
    crc_in.extend_from_slice(kind);
    crc_in.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
}

fn render_icon_png(size: u32, is_cli: bool) -> Vec<u8> {
    let rgba = render_rgba_top_down(size, is_cli);
    let w = size as usize;
    let h = size as usize;
    let row_bytes = w * 4;
    let row_stride = 1 + row_bytes;
    let mut raw = Vec::with_capacity(row_stride * h);
    for y in 0..h {
        raw.push(1u8); // PNG Filter type 1 (Sub — makes smooth gradients & transparent spans ultra-compressible)
        let row = &rgba[y * row_bytes..(y + 1) * row_bytes];
        for x in 0..row_bytes {
            let left = if x >= 4 { row[x - 4] } else { 0 };
            raw.push(row[x].wrapping_sub(left));
        }
    }
    let zlib = zlib_compress_fixed(&raw, row_stride);

    let mut png = Vec::with_capacity(64 + zlib.len());
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // color type 6 = RGBA
    ihdr.push(0); // deflate
    ihdr.push(0); // adaptive filter
    ihdr.push(0); // no interlace
    png_chunk(b"IHDR", &ihdr, &mut png);
    png_chunk(b"IDAT", &zlib, &mut png);
    png_chunk(b"IEND", &[], &mut png);
    png
}

// =========================================================================
// WIN32 BINARY .RES FORMAT WRITER (RT_ICON + RT_GROUP_ICON + RT_VERSION)
// =========================================================================

fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn pad4(buf: &mut Vec<u8>) {
    while !buf.len().is_multiple_of(4) {
        buf.push(0);
    }
}

fn write_res_entry(out: &mut Vec<u8>, res_type: u16, res_id: u16, data: &[u8]) {
    push_u32(out, data.len() as u32);
    push_u32(out, 32);
    push_u16(out, 0xFFFF);
    push_u16(out, res_type);
    push_u16(out, 0xFFFF);
    push_u16(out, res_id);
    push_u32(out, 0);
    push_u16(out, 0x1030);
    push_u16(out, 0x0409);
    push_u32(out, 0);
    push_u32(out, 0);
    out.extend_from_slice(data);
    pad4(out);
}

fn build_ver_block(key: &str, w_type: u16, value_bytes: &[u8], value_len_field: u16, children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = Vec::new();
    push_u16(&mut b, 0);
    push_u16(&mut b, value_len_field);
    push_u16(&mut b, w_type);
    for u in key.encode_utf16() {
        push_u16(&mut b, u);
    }
    push_u16(&mut b, 0);
    pad4(&mut b);
    if !value_bytes.is_empty() {
        b.extend_from_slice(value_bytes);
        pad4(&mut b);
    }
    for ch in children {
        b.extend_from_slice(ch);
        pad4(&mut b);
    }
    let total_len = b.len() as u16;
    b[0..2].copy_from_slice(&total_len.to_le_bytes());
    b
}

fn build_ver_string(key: &str, val: &str) -> Vec<u8> {
    let mut val_utf16 = Vec::new();
    let mut char_count = 0u16;
    for u in val.encode_utf16() {
        push_u16(&mut val_utf16, u);
        char_count += 1;
    }
    push_u16(&mut val_utf16, 0);
    char_count += 1;
    build_ver_block(key, 1, &val_utf16, char_count, &[])
}

fn parse_ver_parts(ver: &str) -> (u16, u16, u16, u16) {
    let mut nums = ver
        .split('.')
        .map(|p| p.split(['-', '+']).next().unwrap_or("0").parse::<u16>().unwrap_or(0));
    (
        nums.next().unwrap_or(1),
        nums.next().unwrap_or(0),
        nums.next().unwrap_or(0),
        nums.next().unwrap_or(0),
    )
}

fn build_version_info(pkg_ver: &str, file_desc: &str, internal_name: &str, orig_filename: &str) -> Vec<u8> {
    let (maj, min, pat, bld) = parse_ver_parts(pkg_ver);
    let ver_ms = ((maj as u32) << 16) | (min as u32);
    let ver_ls = ((pat as u32) << 16) | (bld as u32);
    let ver_dotted = format!("{maj}.{min}.{pat}.{bld}");

    let mut ffi = Vec::with_capacity(52);
    push_u32(&mut ffi, 0xFEEF_04BD);
    push_u32(&mut ffi, 0x0001_0000);
    push_u32(&mut ffi, ver_ms);
    push_u32(&mut ffi, ver_ls);
    push_u32(&mut ffi, ver_ms);
    push_u32(&mut ffi, ver_ls);
    push_u32(&mut ffi, 0x0000_003F);
    push_u32(&mut ffi, 0);
    push_u32(&mut ffi, 0x0004_0004);
    push_u32(&mut ffi, 0x0000_0001);
    push_u32(&mut ffi, 0);
    push_u32(&mut ffi, 0);
    push_u32(&mut ffi, 0);

    let strings = vec![
        build_ver_string("CompanyName", "Jaefferson Queiroz (Open-Source MIT)"),
        build_ver_string("FileDescription", file_desc),
        build_ver_string("FileVersion", &ver_dotted),
        build_ver_string("InternalName", internal_name),
        build_ver_string("LegalCopyright", "Copyright (c) 2026 Jaefferson Queiroz (MIT License)"),
        build_ver_string("OriginalFilename", orig_filename),
        build_ver_string("ProductName", "SmartBulb-LAN"),
        build_ver_string("ProductVersion", pkg_ver),
    ];
    let string_table = build_ver_block("040904b0", 1, &[], 0, &strings);
    let string_file_info = build_ver_block("StringFileInfo", 1, &[], 0, &[string_table]);

    let mut trans_val = Vec::with_capacity(4);
    push_u16(&mut trans_val, 0x0409);
    push_u16(&mut trans_val, 0x04B0);
    let translation = build_ver_block("Translation", 0, &trans_val, 4, &[]);
    let var_file_info = build_ver_block("VarFileInfo", 1, &[], 0, &[translation]);

    build_ver_block("VS_VERSION_INFO", 0, &ffi, 52, &[string_file_info, var_file_info])
}

fn build_gui_manifest(pkg_ver: &str) -> Vec<u8> {
    let (maj, min, pat, bld) = parse_ver_parts(pkg_ver);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="{maj}.{min}.{pat}.{bld}" processorArchitecture="*" name="v87bo.SmartBulbLAN" type="win32"/>
  <description>SmartBulb-LAN Native Windows Controller</description>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2, PerMonitor</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#
    )
    .into_bytes()
}

fn build_win32_res(
    icons: &[(u32, Vec<u8>)],
    pkg_ver: &str,
    file_desc: &str,
    internal_name: &str,
    orig_filename: &str,
    include_gui_manifest: bool,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(65_536);

    // 32-byte mandatory empty header marking a 32-bit Win32 .res file (all flags/lang zero)
    push_u32(&mut out, 0);
    push_u32(&mut out, 32);
    push_u16(&mut out, 0xFFFF);
    push_u16(&mut out, 0);
    push_u16(&mut out, 0xFFFF);
    push_u16(&mut out, 0);
    push_u32(&mut out, 0);
    push_u16(&mut out, 0);
    push_u16(&mut out, 0);
    push_u32(&mut out, 0);
    push_u32(&mut out, 0);

    // 1. RT_ICON entries (type = 3, IDs 1..=N) + RT_GROUP_ICON directory (type = 14, ID = 1)
    let mut grp = Vec::with_capacity(6 + icons.len() * 14);
    push_u16(&mut grp, 0); // idReserved
    push_u16(&mut grp, 1); // idType (1 = icon)
    push_u16(&mut grp, icons.len() as u16);

    for (idx, (size, payload)) in icons.iter().enumerate() {
        let icon_id = (idx + 1) as u16;
        write_res_entry(&mut out, 3, icon_id, payload);

        grp.push(if *size >= 256 { 0 } else { *size as u8 }); // bWidth (0 means 256)
        grp.push(if *size >= 256 { 0 } else { *size as u8 }); // bHeight (0 means 256)
        grp.push(0); // bColorCount
        grp.push(0); // bReserved
        push_u16(&mut grp, 1); // wPlanes
        push_u16(&mut grp, 32); // wBitCount
        push_u32(&mut grp, payload.len() as u32); // dwBytesInRes
        push_u16(&mut grp, icon_id); // nID
    }
    write_res_entry(&mut out, 14, 1, &grp);

    // 2. RT_VERSION (type = 16, ID = 1)
    let ver = build_version_info(pkg_ver, file_desc, internal_name, orig_filename);
    write_res_entry(&mut out, 16, 1, &ver);

    // 3. RT_MANIFEST (type = 24, ID = 1) for ComCtl32 v6 visual styles, tooltips & PerMonitorV2 DPI
    if include_gui_manifest {
        let manifest = build_gui_manifest(pkg_ver);
        write_res_entry(&mut out, 24, 1, &manifest);
    }

    out
}
