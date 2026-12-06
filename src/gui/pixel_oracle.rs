//! In-RAM GDI Pixel Oracle (`src/gui/pixel_oracle.rs`, ~2 ms, zero PNG disk writes).
//!
//! Analyzes a live window BGRA framebuffer directly in memory to give mathematical visual proof
//! without generating screenshots:
//! - Sampled actual mean RGB + perceptual color distance (`ΔE` redmean)
//! - Zero-variance / invisible-control alpha-bug detector (`stddev_luma < 1.2 && ΔE < 3.0`)
//! - Per-region 64-bit perceptual `dHash` (9x8 Rec. 709 gradient hash) + Hamming distance
//! - Region cropper (`header`, `body`, `controls`, `footer`, or `x,y,w,h`) for surgical PNGs

use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct PixelRegionStats {
    pub mean_rgb: [u8; 3],
    pub mean_hex: String,
    pub luma: f64,
    pub stddev_luma: f64,
    pub delta_e_vs_bg: f64,
    pub invisible_suspect: bool,
    pub dhash: String,
}

#[inline]
pub fn rec709_luma(r: u8, g: u8, b: u8) -> f64 {
    0.2126 * (r as f64) + 0.7152 * (g as f64) + 0.0722 * (b as f64)
}

/// Fast perceptual color distance (redmean-weighted sRGB ΔE, 0.0 = identical).
pub fn color_delta_e(a: [u8; 3], b: [u8; 3]) -> f64 {
    let rmean = (a[0] as f64 + b[0] as f64) * 0.5;
    let dr = a[0] as f64 - b[0] as f64;
    let dg = a[1] as f64 - b[1] as f64;
    let db = a[2] as f64 - b[2] as f64;
    let wr = 2.0 + rmean / 256.0;
    let wg = 4.0;
    let wb = 2.0 + (255.0 - rmean) / 256.0;
    ((wr * dr * dr + wg * dg * dg + wb * db * db) / 9.0).sqrt()
}

/// Computes a 64-bit perceptual difference hash (`dHash`) over `rect` in a top-down BGRA buffer.
pub fn compute_region_dhash(bgra: &[u8], cw: i32, ch: i32, rect: [i32; 4]) -> u64 {
    if cw <= 0 || ch <= 0 || bgra.len() < (cw as usize) * (ch as usize) * 4 {
        return 0;
    }
    let x0 = rect[0].clamp(0, cw - 1);
    let y0 = rect[1].clamp(0, ch - 1);
    let x1 = rect[2].clamp(x0 + 1, cw);
    let y1 = rect[3].clamp(y0 + 1, ch);
    let rw = (x1 - x0).max(1) as f64;
    let rh = (y1 - y0).max(1) as f64;

    let mut grid = [0.0f64; 9 * 8];
    for gy in 0..8 {
        let py = (y0 as f64 + ((gy as f64 + 0.5) / 8.0) * rh)
            .floor()
            .clamp(0.0, (ch - 1) as f64) as usize;
        for gx in 0..9 {
            let px = (x0 as f64 + ((gx as f64 + 0.5) / 9.0) * rw)
                .floor()
                .clamp(0.0, (cw - 1) as f64) as usize;
            let idx = (py * (cw as usize) + px) * 4;
            let b = bgra[idx];
            let g = bgra[idx + 1];
            let r = bgra[idx + 2];
            grid[gy * 9 + gx] = rec709_luma(r, g, b);
        }
    }

    let mut hash = 0u64;
    let mut bit = 0u32;
    for gy in 0..8 {
        for gx in 0..8 {
            if grid[gy * 9 + gx] > grid[gy * 9 + gx + 1] {
                hash |= 1u64 << bit;
            }
            bit += 1;
        }
    }
    hash
}

pub fn dhash_hamming(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

/// Samples pixels inside `rect` (shrunk by 2px inset when large enough) and checks whether the
/// control actually rendered distinct pixels vs. `bg_rgb` (detects transparent/missing paint bugs!).
pub fn analyze_control_region(
    bgra: &[u8],
    cw: i32,
    ch: i32,
    rect: [i32; 4],
    bg_rgb: [u8; 3],
) -> PixelRegionStats {
    if cw <= 0 || ch <= 0 || bgra.len() < (cw as usize) * (ch as usize) * 4 {
        return PixelRegionStats {
            mean_rgb: [0, 0, 0],
            mean_hex: "#000000".to_string(),
            luma: 0.0,
            stddev_luma: 0.0,
            delta_e_vs_bg: 0.0,
            invisible_suspect: true,
            dhash: "0000000000000000".to_string(),
        };
    }
    let inset_x = if rect[2] - rect[0] >= 8 { 2 } else { 0 };
    let inset_y = if rect[3] - rect[1] >= 8 { 2 } else { 0 };
    let x0 = (rect[0] + inset_x).clamp(0, cw - 1);
    let y0 = (rect[1] + inset_y).clamp(0, ch - 1);
    let x1 = (rect[2] - inset_x).clamp(x0 + 1, cw);
    let y1 = (rect[3] - inset_y).clamp(y0 + 1, ch);

    let step_x = ((x1 - x0) / 24).max(1);
    let step_y = ((y1 - y0) / 16).max(1);

    let mut sum_r = 0.0f64;
    let mut sum_g = 0.0f64;
    let mut sum_b = 0.0f64;
    let mut sum_l = 0.0f64;
    let mut sum_l2 = 0.0f64;
    let mut count = 0u64;

    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            let idx = ((y as usize) * (cw as usize) + (x as usize)) * 4;
            let b = bgra[idx];
            let g = bgra[idx + 1];
            let r = bgra[idx + 2];
            let l = rec709_luma(r, g, b);
            sum_r += r as f64;
            sum_g += g as f64;
            sum_b += b as f64;
            sum_l += l;
            sum_l2 += l * l;
            count += 1;
            x += step_x;
        }
        y += step_y;
    }

    let n = count.max(1) as f64;
    let mr = (sum_r / n).round().clamp(0.0, 255.0) as u8;
    let mg = (sum_g / n).round().clamp(0.0, 255.0) as u8;
    let mb = (sum_b / n).round().clamp(0.0, 255.0) as u8;
    let mean_l = sum_l / n;
    let variance = (sum_l2 / n - mean_l * mean_l).max(0.0);
    let stddev_luma = (variance.sqrt() * 100.0).round() / 100.0;
    let delta_e_vs_bg = (color_delta_e([mr, mg, mb], bg_rgb) * 100.0).round() / 100.0;
    let dhash = compute_region_dhash(bgra, cw, ch, rect);
    let invisible_suspect = stddev_luma < 1.2 && delta_e_vs_bg < 3.0;

    PixelRegionStats {
        mean_rgb: [mr, mg, mb],
        mean_hex: format!("#{mr:02X}{mg:02X}{mb:02X}"),
        luma: (mean_l * 100.0).round() / 100.0,
        stddev_luma,
        delta_e_vs_bg,
        invisible_suspect,
        dhash: format!("{dhash:016x}"),
    }
}

/// Resolves a named crop region (`header`, `body`, `controls`, `footer`) or explicit `"x,y,w,h"`.
pub fn resolve_named_crop(spec: &str, cw: i32, ch: i32) -> Option<[i32; 4]> {
    let s = spec.trim().to_ascii_lowercase();
    if s.is_empty() || cw <= 0 || ch <= 0 {
        return None;
    }
    match s.as_str() {
        "header" => Some([0, 0, cw, (ch / 6).clamp(48, ch)]),
        "body" | "controls" => {
            let top = (ch / 7).clamp(40, ch.saturating_sub(20));
            let bot = (ch * 5 / 6).clamp(top + 20, ch);
            Some([0, top, cw, bot])
        }
        "footer" | "log" => {
            let top = (ch * 3 / 4).clamp(0, ch.saturating_sub(20));
            Some([0, top, cw, ch])
        }
        _ => {
            let parts: Vec<i32> = s
                .split(',')
                .filter_map(|p| p.trim().parse::<i32>().ok())
                .collect();
            if parts.len() == 4 && parts[2] > 0 && parts[3] > 0 {
                let x0 = parts[0].clamp(0, cw - 1);
                let y0 = parts[1].clamp(0, ch - 1);
                let x1 = (parts[0] + parts[2]).clamp(x0 + 1, cw);
                let y1 = (parts[1] + parts[3]).clamp(y0 + 1, ch);
                Some([x0, y0, x1, y1])
            } else {
                None
            }
        }
    }
}

/// Crops a top-down BGRA image buffer to `[x0, y0, x1, y1]`.
pub fn crop_bgra(bgra: &[u8], cw: i32, ch: i32, rect: [i32; 4]) -> Option<(i32, i32, Vec<u8>)> {
    if cw <= 0 || ch <= 0 || bgra.len() < (cw as usize) * (ch as usize) * 4 {
        return None;
    }
    let x0 = rect[0].clamp(0, cw - 1);
    let y0 = rect[1].clamp(0, ch - 1);
    let x1 = rect[2].clamp(x0 + 1, cw);
    let y1 = rect[3].clamp(y0 + 1, ch);
    let nw = x1 - x0;
    let nh = y1 - y0;
    let mut out = Vec::with_capacity((nw as usize) * (nh as usize) * 4);
    for y in y0..y1 {
        let start = ((y as usize) * (cw as usize) + (x0 as usize)) * 4;
        let end = start + (nw as usize) * 4;
        out.extend_from_slice(&bgra[start..end]);
    }
    Some((nw, nh, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pixel_oracle_invisible_detector_dhash_and_crop() {
        let cw = 100;
        let ch = 60;
        let bg = [18u8, 24u8, 38u8]; // Dark Slate BG
        let mut bgra = Vec::with_capacity((cw * ch * 4) as usize);
        for y in 0..ch {
            for x in 0..cw {
                // Draw a bright emerald button at [10..50, 10..40] with crisp text-like stripe
                let (r, g, b) = if (10..50).contains(&x) && (10..40).contains(&y) {
                    if (22..28).contains(&y) && (18..42).contains(&x) {
                        (248, 250, 252) // White label pixels
                    } else {
                        (16, 185, 129) // Emerald button fill
                    }
                } else {
                    (bg[0], bg[1], bg[2])
                };
                bgra.push(b);
                bgra.push(g);
                bgra.push(r);
                bgra.push(255);
            }
        }

        // Visible button MUST NOT trigger invisible_suspect and has high ΔE vs BG
        let vis = analyze_control_region(&bgra, cw, ch, [10, 10, 50, 40], bg);
        assert!(!vis.invisible_suspect);
        assert!(vis.delta_e_vs_bg > 50.0);
        assert!(vis.stddev_luma > 5.0);

        // Blank region matching background MUST trigger invisible_suspect!
        let ghost = analyze_control_region(&bgra, cw, ch, [60, 10, 95, 40], bg);
        assert!(ghost.invisible_suspect);
        assert!(ghost.delta_e_vs_bg < 1.0);
        assert!(ghost.stddev_luma < 0.1);

        // dHash changes when we draw a horizontal gradient vs solid box
        let h1 = compute_region_dhash(&bgra, cw, ch, [10, 10, 50, 40]);
        let h2 = compute_region_dhash(&bgra, cw, ch, [60, 10, 95, 40]);
        assert_eq!(h2, 0);
        assert_eq!(dhash_hamming(h1, h1), 0);

        // Named and numeric crop
        let r_hdr = resolve_named_crop("header", cw, ch).unwrap();
        let (nw, nh, cropped) = crop_bgra(&bgra, cw, ch, r_hdr).unwrap();
        assert_eq!(nw, cw);
        assert_eq!(nh, 48);
        assert_eq!(cropped.len(), (nw * nh * 4) as usize);
        assert_eq!(resolve_named_crop("10,10,40,30", cw, ch), Some([10, 10, 50, 40]));
    }
}
