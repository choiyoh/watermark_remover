//! Detect and remove the visible Gemini sparkle watermark by reverse alpha blending.
//!
//! The logo is white (255) blended over the image: `out = a * 255 + (1 - a) * orig`.
//! Given the alpha map `a`, the original is `orig = (out - a * 255) / (1 - a)`.
//! Only the visible logo is handled. The invisible SynthID watermark is out of scope.

use image::{DynamicImage, ImageBuffer, Luma, Rgba, RgbaImage};
use std::sync::OnceLock;

const LOGO_VALUE: f32 = 255.0;
const MAX_ALPHA: f32 = 0.99;
/// How far (px) around the expected position to search.
const SEARCH_RADIUS: i64 = 6;
/// Minimum detection score to treat the logo as present.
pub const DEFAULT_THRESHOLD: f32 = 0.5;

/// A known way Gemini places the logo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    /// "Download" from the Gemini app: 96 px logo, 64 px margin, alpha 0.50.
    Original,
    /// Copied from the Gemini preview: 48 px logo, 96 px margin, alpha 0.30.
    PreviewCopy,
}

impl Variant {
    pub const ALL: [Variant; 2] = [Variant::Original, Variant::PreviewCopy];

    pub fn name(self) -> &'static str {
        match self {
            Variant::Original => "original",
            Variant::PreviewCopy => "preview-copy",
        }
    }

    fn margin(self) -> i64 {
        match self {
            Variant::Original => 64,
            Variant::PreviewCopy => 96,
        }
    }

    fn alpha(self) -> &'static AlphaMap {
        static ORIGINAL: OnceLock<AlphaMap> = OnceLock::new();
        static PREVIEW: OnceLock<AlphaMap> = OnceLock::new();
        match self {
            Variant::Original => ORIGINAL.get_or_init(|| {
                AlphaMap::from_png(include_bytes!("../../assets/gemini_alpha_96.png"))
            }),
            Variant::PreviewCopy => PREVIEW.get_or_init(|| {
                AlphaMap::from_png(include_bytes!("../../assets/gemini_alpha_48_black.png"))
            }),
        }
    }
}

/// Per-pixel logo opacity, plus a weight map that marks the logo's edges.
pub struct AlphaMap {
    size: usize,
    a: Vec<f32>,
    edge: Vec<f32>,
}

impl AlphaMap {
    fn from_png(bytes: &[u8]) -> Self {
        let img = image::load_from_memory(bytes)
            .expect("embedded alpha map")
            .into_luma16();
        let size = img.width() as usize;
        assert_eq!(size, img.height() as usize, "alpha map must be square");
        let a: Vec<f32> = img.pixels().map(|p| p.0[0] as f32 / 65535.0).collect();
        let edge = edge_weights(&a, size);
        AlphaMap { size, a, edge }
    }
}

fn edge_weights(a: &[f32], n: usize) -> Vec<f32> {
    let mut w = vec![0.0; n * n];
    for y in 0..n {
        for x in 0..n {
            let i = y * n + x;
            let gx = if x + 1 < n {
                (a[i + 1] - a[i]).abs()
            } else {
                0.0
            };
            let gy = if y + 1 < n {
                (a[i + n] - a[i]).abs()
            } else {
                0.0
            };
            w[i] = gx + gy;
        }
    }
    w
}

/// Where the logo was found and how strongly.
#[derive(Debug, Clone, Copy)]
pub struct Detection {
    pub variant: Variant,
    /// Top-left corner of the logo box.
    pub x: u32,
    pub y: u32,
    pub size: u32,
    /// Multiplier on the stored alpha map that fits this image best.
    pub gain: f32,
    /// 1.0 = logo edges vanish completely after removal; <= 0 = no logo.
    pub score: f32,
}

fn luma(p: &Rgba<u8>) -> f32 {
    0.299 * p.0[0] as f32 + 0.587 * p.0[1] as f32 + 0.114 * p.0[2] as f32
}

/// Edge energy along the logo outline, before and after removing it with `gain`.
fn edge_energy(img: &RgbaImage, map: &AlphaMap, x0: i64, y0: i64, gain: f32) -> (f32, f32) {
    let n = map.size;
    let mut before = vec![0.0f32; n * n];
    let mut after = vec![0.0f32; n * n];
    for y in 0..n {
        for x in 0..n {
            let v = luma(img.get_pixel((x0 + x as i64) as u32, (y0 + y as i64) as u32));
            let a = (map.a[y * n + x] * gain).min(MAX_ALPHA);
            before[y * n + x] = v;
            after[y * n + x] = (v - a * LOGO_VALUE) / (1.0 - a);
        }
    }
    let energy = |g: &[f32]| {
        let mut e = 0.0;
        for y in 0..n {
            for x in 0..n {
                let i = y * n + x;
                let w = map.edge[i];
                if w == 0.0 {
                    continue;
                }
                let gx = if x + 1 < n {
                    (g[i + 1] - g[i]).abs()
                } else {
                    0.0
                };
                let gy = if y + 1 < n {
                    (g[i + n] - g[i]).abs()
                } else {
                    0.0
                };
                e += w * (gx + gy);
            }
        }
        e
    };
    (energy(&before), energy(&after))
}

fn score_at(img: &RgbaImage, map: &AlphaMap, x0: i64, y0: i64, gain: f32) -> f32 {
    let (b, a) = edge_energy(img, map, x0, y0, gain);
    if b <= f32::EPSILON {
        return 0.0;
    }
    1.0 - a / b
}

/// Find the logo. Returns the best candidate even if its score is low; compare
/// `score` against a threshold (see [`DEFAULT_THRESHOLD`]).
pub fn detect(img: &RgbaImage) -> Option<Detection> {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let mut best: Option<Detection> = None;
    for v in Variant::ALL {
        let map = v.alpha();
        let n = map.size as i64;
        let (ex, ey) = (w - v.margin() - n, h - v.margin() - n);
        for dy in -SEARCH_RADIUS..=SEARCH_RADIUS {
            for dx in -SEARCH_RADIUS..=SEARCH_RADIUS {
                let (x0, y0) = (ex + dx, ey + dy);
                if x0 < 0 || y0 < 0 || x0 + n > w || y0 + n > h {
                    continue;
                }
                let s = score_at(img, map, x0, y0, 1.0);
                if best.is_none_or(|b| s > b.score) {
                    best = Some(Detection {
                        variant: v,
                        x: x0 as u32,
                        y: y0 as u32,
                        size: n as u32,
                        gain: 1.0,
                        score: s,
                    });
                }
            }
        }
    }
    // Refine the strength at the best position.
    if let Some(d) = best.as_mut() {
        let map = d.variant.alpha();
        for step in 0..=20 {
            let g = 0.8 + step as f32 * 0.02;
            let s = score_at(img, map, d.x as i64, d.y as i64, g);
            if s > d.score {
                d.score = s;
                d.gain = g;
            }
        }
    }
    best
}

/// Remove the logo in place at a detected position.
pub fn remove(img: &mut RgbaImage, d: &Detection) {
    let map = d.variant.alpha();
    let n = map.size;
    for y in 0..n {
        for x in 0..n {
            let a = (map.a[y * n + x] * d.gain).min(MAX_ALPHA);
            if a <= 0.0 {
                continue;
            }
            let p = img.get_pixel_mut(d.x + x as u32, d.y + y as u32);
            for c in 0..3 {
                let v = (p.0[c] as f32 - a * LOGO_VALUE) / (1.0 - a);
                p.0[c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Result of processing one image.
pub struct Outcome {
    pub image: DynamicImage,
    /// `Some` when a logo was found and removed.
    pub detection: Option<Detection>,
    /// The best candidate, even when below threshold (for diagnostics).
    pub best: Option<Detection>,
}

/// Detect and, if found, remove the logo. The input is never modified.
pub fn process(input: &DynamicImage, threshold: f32) -> Outcome {
    let had_alpha = input.color().has_alpha();
    let mut rgba = input.to_rgba8();
    let best = detect(&rgba);
    let detection = best.filter(|d| d.score >= threshold);
    if let Some(d) = &detection {
        remove(&mut rgba, d);
    }
    let image = if had_alpha {
        DynamicImage::ImageRgba8(rgba)
    } else {
        DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(rgba).to_rgb8())
    };
    Outcome {
        image,
        detection,
        best,
    }
}

/// Grayscale alpha map of a variant, for previews or debugging.
pub fn alpha_preview(v: Variant) -> ImageBuffer<Luma<u8>, Vec<u8>> {
    let m = v.alpha();
    let n = m.size as u32;
    ImageBuffer::from_fn(n, n, |x, y| {
        Luma([(m.a[(y * n + x) as usize] * 255.0) as u8])
    })
}
