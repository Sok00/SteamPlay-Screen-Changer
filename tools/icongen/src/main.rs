// SPDX-License-Identifier: GPL-3.0-or-later
//! Generates all image files from the SVG sources in `assets/`.
//! Run from the project folder: `cargo run --release --manifest-path tools/icongen/Cargo.toml`

use resvg::{tiny_skia, usvg};
use std::fs;
use std::path::Path;

const ICO_SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

fn render(svg: &str, size: u32) -> tiny_skia::Pixmap {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).expect("invalid SVG");
    let mut pm = tiny_skia::Pixmap::new(size, size).unwrap();
    let s = size as f32 / tree.size().width();
    resvg::render(&tree, tiny_skia::Transform::from_scale(s, s), &mut pm.as_mut());
    pm
}

/// Straight RGBA (what egui and tray-icon expect).
fn straight_rgba(pm: &tiny_skia::Pixmap) -> Vec<u8> {
    pm.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    }).collect()
}

/// One icon design, with an optional variant for small sizes.
struct Icon {
    full: String,
    /// Used up to 32 px (e.g. without transparency in gradients, which vanishes when small)
    small: Option<String>,
}

impl Icon {
    fn render(&self, size: u32) -> tiny_skia::Pixmap {
        let svg = if size <= 32 { self.small.as_ref() } else { None };
        render(svg.unwrap_or(&self.full), size)
    }
}

/// .ico as Microsoft recommends: 256 px as PNG, smaller sizes as 32-bit BMP
/// (alpha channel plus AND mask), which every Windows component can read.
fn write_ico(icon: &Icon, out: &Path) {
    let entries: Vec<(u32, Vec<u8>)> = ICO_SIZES
        .iter()
        .map(|&s| {
            let pm = icon.render(s);
            (s, if s >= 256 { pm.encode_png().unwrap() } else { ico_dib(&pm) })
        })
        .collect();
    let mut f = Vec::new();
    f.extend_from_slice(&[0, 0, 1, 0]);
    f.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * entries.len() as u32;
    for (s, data) in &entries {
        let b = if *s >= 256 { 0 } else { *s as u8 };
        f.extend_from_slice(&[b, b, 0, 0, 1, 0, 32, 0]);
        f.extend_from_slice(&(data.len() as u32).to_le_bytes());
        f.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &entries {
        f.extend_from_slice(data);
    }
    fs::write(out, f).unwrap();
}

/// ICO bitmap entry: BITMAPINFOHEADER (double height), bottom-up BGRA, then a 1-bit AND mask.
fn ico_dib(pm: &tiny_skia::Pixmap) -> Vec<u8> {
    let (w, h) = (pm.width(), pm.height());
    let mask_stride = ((w + 31) / 32) * 4;
    let mut d = Vec::new();
    for v in [40u32, w, h * 2] {
        d.extend_from_slice(&v.to_le_bytes());
    }
    d.extend_from_slice(&1u16.to_le_bytes()); // planes
    d.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    d.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    d.extend_from_slice(&(w * h * 4 + mask_stride * h).to_le_bytes());
    d.extend_from_slice(&[0; 16]); // resolution, palette
    let px = straight_rgba(pm);
    for y in (0..h).rev() {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            d.extend_from_slice(&[px[i + 2], px[i + 1], px[i], px[i + 3]]);
        }
    }
    for y in (0..h).rev() {
        let mut row = vec![0u8; mask_stride as usize];
        for x in 0..w {
            if px[((y * w + x) * 4 + 3) as usize] == 0 {
                row[(x / 8) as usize] |= 0x80 >> (x % 8);
            }
        }
        d.extend_from_slice(&row);
    }
    d
}

/// 24-bit BMP (for the setup wizard images).
fn write_bmp(pm: &tiny_skia::Pixmap, bg: [u8; 3], out: &Path) {
    let (w, h) = (pm.width(), pm.height());
    let row = (w * 3 + 3) & !3;
    let size = 54 + row * h;
    let mut f = Vec::with_capacity(size as usize);
    f.extend_from_slice(b"BM");
    f.extend_from_slice(&size.to_le_bytes());
    f.extend_from_slice(&[0; 4]);
    f.extend_from_slice(&54u32.to_le_bytes());
    f.extend_from_slice(&40u32.to_le_bytes());
    f.extend_from_slice(&(w as i32).to_le_bytes());
    f.extend_from_slice(&(h as i32).to_le_bytes());
    f.extend_from_slice(&1u16.to_le_bytes());
    f.extend_from_slice(&24u16.to_le_bytes());
    f.extend_from_slice(&[0; 24]);
    for y in (0..h).rev() {
        for x in 0..w {
            let p = pm.pixel(x, y).unwrap().demultiply();
            let a = p.alpha() as u32;
            let mix = |c: u8, b: u8| ((c as u32 * a + b as u32 * (255 - a)) / 255) as u8;
            f.extend_from_slice(&[mix(p.blue(), bg[2]), mix(p.green(), bg[1]), mix(p.red(), bg[0])]);
        }
        f.resize(f.len() + (row - w * 3) as usize, 0);
    }
    fs::write(out, f).unwrap();
}

/// Centers the icon on a w×h canvas.
fn wizard_image(icon_svg: &str, w: u32, h: u32, icon: u32) -> tiny_skia::Pixmap {
    let inner = icon_svg.split_once('>').unwrap().1.rsplit_once("</svg>").unwrap().0;
    let x = (w as f32 - icon as f32) / 2.0;
    let y = (h as f32 - icon as f32) / 2.0 - if h > w { h as f32 * 0.08 } else { 0.0 };
    let k = icon as f32 / 64.0;
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><rect width="{w}" height="{h}" fill="#0e0e10"/><g transform="translate({x} {y}) scale({k})">{inner}</g></svg>"##
    );
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).unwrap();
    let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut pm.as_mut());
    pm
}

fn main() {
    let assets = Path::new("assets");
    let gen = assets.join("generated");
    fs::create_dir_all(&gen).unwrap();
    let read = |name: &str| fs::read_to_string(assets.join(name)).unwrap();
    let icon = Icon { full: read("icon.svg"), small: Some(read("icon-small.svg")) };
    let setup_svg = read("setup.svg");
    // Same rule as icon-small.svg: no fade-out to transparent at small sizes
    let setup = Icon { small: Some(setup_svg.replace("stop-opacity=\"0\"", "stop-opacity=\"1\"")), full: setup_svg };

    write_ico(&icon, &gen.join("icon.ico"));
    write_ico(&setup, &gen.join("setup.ico"));
    // Runtime pixel data for the tray, the window and the welcome screen
    for s in [16, 20, 24, 32, 48, 64, 256] {
        fs::write(gen.join(format!("icon-{s}.rgba")), straight_rgba(&icon.render(s))).unwrap();
    }
    fs::write(gen.join("icon-256.png"), icon.render(256).encode_png().unwrap()).unwrap();

    // Inno Setup: large image on the left (164×314 at 100 %) and small one top right (55×55), at several DPI levels
    for (pct, name) in [(100, ""), (125, "-125"), (150, "-150"), (200, "-200")] {
        let f = pct as f32 / 100.0;
        let big = wizard_image(&icon.full, (164.0 * f) as u32, (314.0 * f) as u32, (110.0 * f) as u32);
        write_bmp(&big, [14, 14, 16], &gen.join(format!("wizard{name}.bmp")));
        let small = icon.render((55.0 * f) as u32);
        write_bmp(&small, [255, 255, 255], &gen.join(format!("wizard-small{name}.bmp")));
    }
    println!("Done: {}", gen.display());
}
