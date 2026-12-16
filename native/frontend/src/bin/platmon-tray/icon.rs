//! The tray's icon, drawn at the size the tray asks for: platmon's favicon (frontends/web/assets/brand/
//! favicon.svg: the round "p" and the terminal cursor on the dark rounded square) with the cursor in the state's
//! color, the web page's dark-theme colors (frontends/web/styles.css). Not reachable greys the "p" too.
//! Drawn here rather than shipped as images: one shape for every size and both platforms, no image decoder.
use crate::Level;

/// A point in the favicon's 320 × 320 viewBox.
type P = (f64, f64);

const BACKGROUND: u32 = 0x121417;
const SYMBOL: u32 = 0x4fb286;
const MUTED: u32 = 0x9aa1ab;

fn cursor_color(level: Level) -> u32 {
    match level {
        Level::Ok => SYMBOL,
        Level::Warning => 0xe3b341,
        Level::Critical => 0xf47067,
        Level::Down => MUTED,
    }
}

/// The "p"'s outline and its counter, as closed polygons (the SVG path's curves cut into straight pieces),
/// already moved by the favicon's translate(8 28).
fn p_outline() -> Vec<Vec<P>> {
    const STEPS: usize = 12;
    let mut out: Vec<P> = vec![(16.0, 32.0)];
    let quad = |out: &mut Vec<P>, c: P, e: P| {
        let s = *out.last().unwrap();
        for i in 1..=STEPS {
            let t = i as f64 / STEPS as f64;
            let u = 1.0 - t;
            out.push((u * u * s.0 + 2.0 * u * t * c.0 + t * t * e.0, u * u * s.1 + 2.0 * u * t * c.1 + t * t * e.1));
        }
    };
    let cubic = |out: &mut Vec<P>, c1: P, c2: P, e: P| {
        let s = *out.last().unwrap();
        for i in 1..=STEPS {
            let t = i as f64 / STEPS as f64;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            out.push((a * s.0 + b * c1.0 + c * c2.0 + d * e.0, a * s.1 + b * c1.1 + c * c2.1 + d * e.1));
        }
    };
    // M16 32 Q16 16 32 16 H62 Q70 16 70 24 V32 C88 16 108 8 130 8 C186 8 224 50 224 105 C224 160 186 202 130 202
    // C108 202 87 194 70 179 V240 Q70 256 54 256 H32 Q16 256 16 240 Z
    quad(&mut out, (16.0, 16.0), (32.0, 16.0));
    out.push((62.0, 16.0));
    quad(&mut out, (70.0, 16.0), (70.0, 24.0));
    out.push((70.0, 32.0));
    cubic(&mut out, (88.0, 16.0), (108.0, 8.0), (130.0, 8.0));
    cubic(&mut out, (186.0, 8.0), (224.0, 50.0), (224.0, 105.0));
    cubic(&mut out, (224.0, 160.0), (186.0, 202.0), (130.0, 202.0));
    cubic(&mut out, (108.0, 202.0), (87.0, 194.0), (70.0, 179.0));
    out.push((70.0, 240.0));
    quad(&mut out, (70.0, 256.0), (54.0, 256.0));
    out.push((32.0, 256.0));
    quad(&mut out, (16.0, 256.0), (16.0, 240.0));
    // the counter: the circle through (82, 105) and (176, 105)
    let counter: Vec<P> = (0..64).map(|i| {
        let a = i as f64 * std::f64::consts::TAU / 64.0;
        (129.0 + 47.0 * a.cos(), 105.0 + 47.0 * a.sin())
    }).collect();
    [out, counter].into_iter().map(|poly| poly.into_iter().map(|(x, y)| (x + 8.0, y + 28.0)).collect()).collect()
}

/// Even-odd: inside when a ray to the right crosses the outlines an odd number of times.
fn in_polygons(polys: &[Vec<P>], (x, y): P) -> bool {
    let mut inside = false;
    for poly in polys {
        for (i, a) in poly.iter().enumerate() {
            let b = poly[(i + 1) % poly.len()];
            if (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0) {
                inside = !inside;
            }
        }
    }
    inside
}

/// Inside the rectangle (x, y, width, height) with corners of radius r.
fn in_rounded(x0: f64, y0: f64, w: f64, h: f64, r: f64, (x, y): P) -> bool {
    if x < x0 || y < y0 || x > x0 + w || y > y0 + h {
        return false;
    }
    let dx = (x0 + r - x).max(x - (x0 + w - r)).max(0.0);
    let dy = (y0 + r - y).max(y - (y0 + h - r)).max(0.0);
    dx * dx + dy * dy <= r * r
}

/// The icon at size × size pixels, row by row from the top, each pixel 0xAARRGGBB (straight alpha).
pub fn pixels(level: Level, size: usize) -> Vec<u32> {
    const GRID: usize = 4; // 4 × 4 samples a pixel
    let p = p_outline();
    let symbol = if level == Level::Down { MUTED } else { SYMBOL };
    let cursor = cursor_color(level);
    let scale = 320.0 / size as f64;
    let mut out = Vec::with_capacity(size * size);
    for py in 0..size {
        for px in 0..size {
            let (mut bg, mut fg) = (0usize, [0usize; 2]); // samples on the square; on the p, on the cursor
            for sy in 0..GRID {
                for sx in 0..GRID {
                    let pt = ((px as f64 + (sx as f64 + 0.5) / GRID as f64) * scale, (py as f64 + (sy as f64 + 0.5) / GRID as f64) * scale);
                    if !in_rounded(0.0, 0.0, 320.0, 320.0, 56.0, pt) {
                        continue;
                    }
                    bg += 1;
                    if in_polygons(&p, pt) {
                        fg[0] += 1;
                    } else if in_rounded(184.0, 240.0, 112.0, 40.0, 12.0, pt) { // the cursor, moved by translate(8 28)
                        fg[1] += 1;
                    }
                }
            }
            // the colors mixed by their share of the samples on the square; its share of all samples is the alpha
            let mix = |shift: u32| {
                let ch = |c: u32| ((c >> shift) & 0xff) as usize;
                let sum = ch(BACKGROUND) * (bg - fg[0] - fg[1]) + ch(symbol) * fg[0] + ch(cursor) * fg[1];
                if bg == 0 { 0 } else { ((sum + bg / 2) / bg) as u32 }
            };
            let alpha = ((bg * 255 + GRID * GRID / 2) / (GRID * GRID)) as u32;
            out.push(alpha << 24 | mix(16) << 16 | mix(8) << 8 | mix(0));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(icon: &[u32], size: usize, x: usize, y: usize) -> u32 {
        icon[y * size + x]
    }

    #[test]
    fn the_favicon_with_the_cursor_in_the_state_color() {
        let n = 32;
        let ok = pixels(Level::Ok, n);
        assert_eq!(ok.len(), n * n);
        assert_eq!(at(&ok, n, 0, 0) >> 24, 0, "the rounded corner is transparent");
        assert_eq!(at(&ok, n, 16, 30), 0xff_121417, "the square below the p");
        assert_eq!(at(&ok, n, 3, 20), 0xff_4fb286, "the p's stem");
        assert_eq!(at(&ok, n, 13, 13), 0xff_121417, "the p's counter is open");
        let cursor = |l| at(&pixels(l, n), n, 24, 26);
        assert_eq!((cursor(Level::Ok), cursor(Level::Warning), cursor(Level::Critical), cursor(Level::Down)),
                   (0xff_4fb286, 0xff_e3b341, 0xff_f47067, 0xff_9aa1ab));
        assert_eq!(at(&pixels(Level::Critical, n), n, 3, 20), 0xff_4fb286, "the p stays green");
        assert_eq!(at(&pixels(Level::Down, n), n, 3, 20), 0xff_9aa1ab, "not reachable greys the p");
    }

    #[test]
    fn any_size() {
        for n in [16, 20, 22, 24, 48, 64] {
            assert_eq!(pixels(Level::Warning, n).len(), n * n);
        }
    }

    /// PLATMON_TRAY_ICONS=dir writes each state at 16, 24 and 64 px as PAM files, to look at.
    #[test]
    fn write_for_a_look() {
        let Some(dir) = std::env::var_os("PLATMON_TRAY_ICONS") else { return };
        for (name, level) in [("ok", Level::Ok), ("warning", Level::Warning), ("critical", Level::Critical), ("down", Level::Down)] {
            for n in [16, 24, 64] {
                let mut data = format!("P7\nWIDTH {n}\nHEIGHT {n}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n").into_bytes();
                for p in pixels(level, n) {
                    data.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8]);
                }
                std::fs::write(std::path::Path::new(&dir).join(format!("{name}-{n}.pam")), data).unwrap();
            }
        }
    }
}
