//! Detect and remove the visible Gemini sparkle watermark by reverse alpha blending.
//!
//! The logo is white (255) blended over the image: `out = a * 255 + (1 - a) * orig`.
//! Given the alpha map `a`, the original is `orig = (out - a * 255) / (1 - a)`.
//! Only the visible logo is handled. The invisible SynthID watermark is out of scope.

pub mod animation;

use image::imageops::{self, FilterType};
use image::{DynamicImage, ImageBuffer, Luma, Rgba, RgbaImage};
use std::borrow::Cow;
use std::sync::OnceLock;

const LOGO_VALUE: f32 = 255.0;
const MAX_ALPHA: f32 = 0.99;
/// How far (px) around the expected position to search.
const SEARCH_RADIUS: i64 = 6;
/// Minimum detection score to treat the logo as present. Real logos score
/// 0.93 or more; logo-free images measured stay below 0.55.
pub const DEFAULT_THRESHOLD: f32 = 0.8;

/// A known way Gemini places the logo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    /// "Download" from the Gemini app: 96 px logo, 64 px margin, alpha 0.50.
    Original,
    /// Copied from the Gemini preview: 48 px logo, 96 px margin, alpha 0.30.
    PreviewCopy,
    /// Nano Banana images saved from Google Flow: a fatter star in a 112 px box,
    /// 200 px margin, alpha 0.33 (measured on 2720x1530 images).
    Flow,
    /// Animated GIFs from Gemini (640x360): the Gemini logo in a 24 px box,
    /// 48 px margin, alpha 0.30.
    Gif,
}

impl Variant {
    pub const ALL: [Variant; 4] = [
        Variant::Original,
        Variant::PreviewCopy,
        Variant::Flow,
        Variant::Gif,
    ];
    /// Distinct logo shapes, used when searching at other sizes and positions.
    const SHAPES: [Variant; 2] = [Variant::Original, Variant::Flow];

    pub fn name(self) -> &'static str {
        match self {
            Variant::Original => "original",
            Variant::PreviewCopy => "preview-copy",
            Variant::Flow => "flow",
            Variant::Gif => "gif",
        }
    }

    fn margin(self) -> i64 {
        match self {
            Variant::Original => 64,
            Variant::PreviewCopy => 96,
            Variant::Flow => 200,
            Variant::Gif => 48,
        }
    }

    fn alpha(self) -> &'static AlphaMap {
        static ORIGINAL: OnceLock<AlphaMap> = OnceLock::new();
        static PREVIEW: OnceLock<AlphaMap> = OnceLock::new();
        static FLOW: OnceLock<AlphaMap> = OnceLock::new();
        static GIF: OnceLock<AlphaMap> = OnceLock::new();
        match self {
            Variant::Original => ORIGINAL.get_or_init(|| {
                AlphaMap::from_png(include_bytes!("../../assets/gemini_alpha_96.png"))
            }),
            Variant::PreviewCopy => PREVIEW.get_or_init(|| {
                AlphaMap::from_png(include_bytes!("../../assets/gemini_alpha_48_black.png"))
            }),
            Variant::Flow => FLOW.get_or_init(|| {
                AlphaMap::from_png(include_bytes!("../../assets/flow_alpha_112.png"))
            }),
            Variant::Gif => GIF.get_or_init(|| {
                AlphaMap::from_png(include_bytes!("../../assets/gemini_alpha_24_gif.png"))
            }),
        }
    }
}

/// Per-pixel logo opacity, plus a weight map that marks the logo's edges.
#[derive(Clone)]
pub struct AlphaMap {
    size: usize,
    a: Vec<f32>,
    edge: Vec<f32>,
    /// sum of the squared alpha gradient: the outline response of a pure logo.
    edge_power: f32,
}

impl AlphaMap {
    fn from_png(bytes: &[u8]) -> Self {
        let img = image::load_from_memory(bytes)
            .expect("embedded alpha map")
            .into_luma16();
        let size = img.width() as usize;
        assert_eq!(size, img.height() as usize, "alpha map must be square");
        let a: Vec<f32> = img.pixels().map(|p| p.0[0] as f32 / 65535.0).collect();
        Self::new(size, a)
    }

    fn new(size: usize, a: Vec<f32>) -> Self {
        let edge = edge_weights(&a, size);
        let mut edge_power = 0.0;
        for y in 0..size {
            for x in 0..size {
                let i = y * size + x;
                if x + 1 < size {
                    edge_power += (a[i + 1] - a[i]).powi(2);
                }
                if y + 1 < size {
                    edge_power += (a[i + size] - a[i]).powi(2);
                }
            }
        }
        AlphaMap {
            size,
            a,
            edge,
            edge_power,
        }
    }

    /// The same logo resampled to an `n` x `n` box.
    fn scaled(&self, n: usize) -> AlphaMap {
        let src: ImageBuffer<Luma<f32>, Vec<f32>> =
            ImageBuffer::from_raw(self.size as u32, self.size as u32, self.a.clone())
                .expect("alpha buffer");
        let dst = imageops::resize(&src, n as u32, n as u32, FilterType::Triangle);
        Self::new(n, dst.into_raw().into_iter().map(|v| v.max(0.0)).collect())
    }
}

/// The alpha map of `v` at `n` px: the stored one, or a resampled copy.
fn map_at(v: Variant, n: u32) -> Cow<'static, AlphaMap> {
    let m = v.alpha();
    if m.size == n as usize {
        Cow::Borrowed(m)
    } else {
        Cow::Owned(m.scaled(n as usize))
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

/// How much the logo's outline shows in the image after removing it with
/// `gain`, relative to how much a logo of that strength should show.
///
/// The outline response is the image gradient projected on the alpha map's
/// gradient. A white logo makes every outline pixel brighter on the inside,
/// so it adds about `gain * |grad a|^2 * (255 - background)` per pixel, while
/// texture points every which way and mostly cancels out. That keeps busy
/// backgrounds (grass, hair) from hiding a faint logo.
///
/// Each quadrant of the box is scored on its own as
/// 1 - |response after removal| / expected response, and the scores are
/// averaged: a real logo clears all four, while texture that happens to look
/// like a logo outline rarely does. About 1.0 = the outline vanishes,
/// <= 0 = there was no logo to remove.
fn score_at(img: &RgbaImage, map: &AlphaMap, x0: i64, y0: i64, gain: f32) -> f32 {
    let n = map.size;
    let mut after = vec![0.0f32; n * n];
    for y in 0..n {
        for x in 0..n {
            let v = luma(img.get_pixel((x0 + x as i64) as u32, (y0 + y as i64) as u32));
            let a = (map.a[y * n + x] * gain).min(MAX_ALPHA);
            after[y * n + x] = (v - a * LOGO_VALUE) / (1.0 - a);
        }
    }
    let mut resp = [0.0f32; 4];
    let mut expected = [0.0f32; 4];
    for y in 0..n {
        for x in 0..n {
            let i = y * n + x;
            if map.edge[i] == 0.0 {
                continue;
            }
            let q = usize::from(x >= n / 2) + 2 * usize::from(y >= n / 2);
            let mut pair = |j: usize| {
                let da = map.a[j] - map.a[i];
                resp[q] += da * (after[j] - after[i]);
                let bg = 0.5 * (after[i] + after[j]);
                expected[q] += gain * da * da * (LOGO_VALUE - bg).max(0.0);
            };
            if x + 1 < n {
                pair(i + 1);
            }
            if y + 1 < n {
                pair(i + n);
            }
        }
    }
    let floor = 1e-3 * map.edge_power * LOGO_VALUE / 4.0;
    let mut total = 0.0;
    for q in 0..4 {
        // Near-white backgrounds hide the logo completely.
        if expected[q] <= floor {
            return 0.0;
        }
        total += 1.0 - (resp[q].abs() / expected[q]).min(2.0);
    }
    total / 4.0
}

/// Find the logo. Returns the best candidate even if its score is low; compare
/// `score` against a threshold (see [`DEFAULT_THRESHOLD`]).
///
/// The known placements are tried first. If none of them fits, the logo
/// shapes are searched at other sizes and margins, which covers resized images
/// and resolutions not measured yet.
pub fn detect(img: &RgbaImage) -> Option<Detection> {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let mut best: Option<Detection> = None;
    for v in Variant::ALL {
        let map = v.alpha();
        let n = map.size as i64;
        let (ex, ey) = (w - v.margin() - n, h - v.margin() - n);
        consider(&mut best, img, v, map, ex, ey, SEARCH_RADIUS, 1.0);
    }
    if let Some(d) = best.as_mut() {
        refine_gain(img, d, 0.8, 1.2);
    }
    if best.is_none_or(|b| b.score < DEFAULT_THRESHOLD)
        && let Some(mut d) = scaled_search(img)
    {
        refine_gain(img, &mut d, SCALED_GAINS.0, SCALED_GAINS.1);
        // Many more boxes were tried, so ask for a cleaner fit.
        if d.score < SCALED_MIN_SCORE {
            d.score = d.score.min(0.0);
        }
        if best.is_none_or(|b| d.score > b.score) {
            best = Some(d);
        }
    }
    best
}

/// Score every position within `radius` of (`ex`, `ey`) and keep the best.
#[allow(clippy::too_many_arguments)]
fn consider(
    best: &mut Option<Detection>,
    img: &RgbaImage,
    v: Variant,
    map: &AlphaMap,
    ex: i64,
    ey: i64,
    radius: i64,
    gain: f32,
) {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let n = map.size as i64;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let (x0, y0) = (ex + dx, ey + dy);
            if x0 < 0 || y0 < 0 || x0 + n > w || y0 + n > h {
                continue;
            }
            let (g, s) = (gain, score_at(img, map, x0, y0, gain));
            if best.is_none_or(|b| s > b.score) {
                *best = Some(Detection {
                    variant: v,
                    x: x0 as u32,
                    y: y0 as u32,
                    size: n as u32,
                    gain: g,
                    score: s,
                });
            }
        }
    }
}

/// Fit the strength at the detected position.
fn refine_gain(img: &RgbaImage, d: &mut Detection, lo: f32, hi: f32) {
    let map = map_at(d.variant, d.size);
    let steps = ((hi - lo) / 0.02).round() as i32;
    for step in 0..=steps {
        let g = lo + step as f32 * 0.02;
        let s = score_at(img, &map, d.x as i64, d.y as i64, g);
        if s > d.score {
            d.score = s;
            d.gain = g;
        }
    }
}

/// Smallest and largest logo box tried by the scaled search, and its step.
const SCALED_MIN: usize = 40;
const SCALED_MAX: usize = 200;
const SCALED_STEP: usize = 4;
/// Strength range (times the stored alpha) allowed at other sizes.
const SCALED_GAINS: (f32, f32) = (0.75, 1.25);
/// Score a scaled match needs, a bit above [`DEFAULT_THRESHOLD`] because many
/// more boxes are tried. A half-size Flow image measured 0.93.
const SCALED_MIN_SCORE: f32 = 0.85;
/// How many coarse candidates get the fine search.
const SCALED_KEEP: usize = 6;

/// Look for a logo shape at any size in the bottom-right corner, with equal
/// right and bottom margins (true for every placement seen so far).
/// A coarse pass ranks boxes by how well the image gradients line up with the
/// logo outline, then the best few are searched pixel by pixel with the score.
fn scaled_search(img: &RgbaImage) -> Option<Detection> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let short = w.min(h);
    let lum: Vec<f32> = img.pixels().map(luma).collect();
    // Image gradients, so smooth shading does not count as a match.
    let mut gx = vec![0.0f32; w * h];
    let mut gy = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if x + 1 < w {
                gx[i] = lum[i + 1] - lum[i];
            }
            if y + 1 < h {
                gy[i] = lum[i + w] - lum[i];
            }
        }
    }
    // (correlation, variant, size, margin)
    let mut coarse: Vec<(f32, Variant, usize, usize)> = Vec::new();
    for v in Variant::SHAPES {
        let mut n = SCALED_MIN;
        while n <= SCALED_MAX.min(short / 2) {
            let map = v.alpha().scaled(n);
            let outline = outline(&map, w);
            let mut m = 0;
            while n + m <= short / 2 {
                let origin = (h - m - n) * w + (w - m - n);
                let c = gradient_correlation(&gx, &gy, &outline, origin);
                coarse.push((c, v, n, m));
                m += SCALED_STEP;
            }
            n += SCALED_STEP;
        }
    }
    coarse.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut best: Option<Detection> = None;
    for &(_, v, n, m) in coarse.iter().take(SCALED_KEEP) {
        let lo = n.saturating_sub(SCALED_STEP - 1).max(SCALED_MIN / 2);
        for size in lo..n + SCALED_STEP {
            let map = v.alpha().scaled(size);
            let shift = (size as i64 - n as i64) / 2;
            let (ex, ey) = ((w - m - n) as i64 - shift, (h - m - n) as i64 - shift);
            consider(&mut best, img, v, &map, ex, ey, SCALED_STEP as i64, 1.0);
        }
    }
    best
}

/// The logo's outline as (offset in an image of width `stride`, d alpha/dx,
/// d alpha/dy), normalized to unit length.
fn outline(map: &AlphaMap, stride: usize) -> Vec<(usize, f32, f32)> {
    let n = map.size;
    let mut pts = Vec::new();
    let mut norm = 0.0f32;
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let i = y * n + x;
            let (ax, ay) = (map.a[i + 1] - map.a[i], map.a[i + n] - map.a[i]);
            if ax != 0.0 || ay != 0.0 {
                pts.push((y * stride + x, ax, ay));
                norm += ax * ax + ay * ay;
            }
        }
    }
    let k = 1.0 / norm.sqrt().max(1e-6);
    pts.iter().map(|&(o, ax, ay)| (o, ax * k, ay * k)).collect()
}

/// Cosine similarity between the logo outline and the image gradients under it.
fn gradient_correlation(
    gx: &[f32],
    gy: &[f32],
    outline: &[(usize, f32, f32)],
    origin: usize,
) -> f32 {
    let (mut dot, mut power) = (0.0f32, 0.0f32);
    for &(o, ax, ay) in outline {
        let (x, y) = (gx[origin + o], gy[origin + o]);
        dot += ax * x + ay * y;
        power += x * x + y * y;
    }
    if power <= 0.0 {
        0.0
    } else {
        dot / power.sqrt()
    }
}

/// Remove the logo in place at a detected position.
pub fn remove(img: &mut RgbaImage, d: &Detection) {
    let map = map_at(d.variant, d.size);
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

/// Most logos removed from one image. Regenerating an image in Gemini can
/// stamp a second logo next to the first one.
pub const MAX_LOGOS: usize = 3;

/// Result of processing one image.
pub struct Outcome {
    pub image: DynamicImage,
    /// `Some` when a logo was found and removed (the first one, if several).
    pub detection: Option<Detection>,
    /// Every logo removed, in the order they were removed.
    pub detections: Vec<Detection>,
    /// The best candidate, even when below threshold (for diagnostics).
    pub best: Option<Detection>,
}

/// Find and remove logos one after another until none is left, modifying
/// `img`. Returns the logos removed and the first best candidate.
pub fn remove_all(img: &mut RgbaImage, threshold: f32) -> (Vec<Detection>, Option<Detection>) {
    let mut found: Vec<Detection> = Vec::new();
    let mut first_best = None;
    for _ in 0..MAX_LOGOS {
        let mut best = detect(img);
        // A doubled logo is stamped close to the first one, off the usual spot.
        for prev in &found {
            if let Some(d) = detect_near(img, prev)
                && best.is_none_or(|b| d.score > b.score)
            {
                best = Some(d);
            }
        }
        if first_best.is_none() {
            first_best = best;
        }
        let Some(d) = best.filter(|d| d.score >= threshold) else {
            break;
        };
        // The same spot again means the removal left a trace, not a new logo.
        if found
            .iter()
            .any(|f| f.x.abs_diff(d.x) <= 2 && f.y.abs_diff(d.y) <= 2)
        {
            break;
        }
        remove(img, &d);
        found.push(d);
    }
    (found, first_best)
}

/// Look for another logo like `prev` anywhere within one logo size of it. A
/// second stamp has the same strength, so only the position is searched.
fn detect_near(img: &RgbaImage, prev: &Detection) -> Option<Detection> {
    let map = map_at(prev.variant, prev.size);
    let mut best = None;
    consider(
        &mut best,
        img,
        prev.variant,
        &map,
        prev.x as i64,
        prev.y as i64,
        prev.size as i64,
        prev.gain,
    );
    best
}

/// Detect and, if found, remove the logo(s). The input is never modified.
pub fn process(input: &DynamicImage, threshold: f32) -> Outcome {
    let had_alpha = input.color().has_alpha();
    let mut rgba = input.to_rgba8();
    let (detections, best) = remove_all(&mut rgba, threshold);
    let image = if had_alpha {
        DynamicImage::ImageRgba8(rgba)
    } else {
        DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(rgba).to_rgb8())
    };
    Outcome {
        image,
        detection: detections.first().copied(),
        detections,
        best,
    }
}

/// Logo opacity for each pixel of a detection's box, `size * size` values.
pub fn alpha_box(d: &Detection) -> Vec<f32> {
    let map = map_at(d.variant, d.size);
    map.a.iter().map(|a| (a * d.gain).min(MAX_ALPHA)).collect()
}

/// Undo one logo layer on a single color value with opacity `a`.
pub fn unblend(v: f32, a: f32) -> f32 {
    (v - a * LOGO_VALUE) / (1.0 - a)
}

/// Grayscale alpha map of a variant, for previews or debugging.
pub fn alpha_preview(v: Variant) -> ImageBuffer<Luma<u8>, Vec<u8>> {
    let m = v.alpha();
    let n = m.size as u32;
    ImageBuffer::from_fn(n, n, |x, y| {
        Luma([(m.a[(y * n + x) as usize] * 255.0) as u8])
    })
}
