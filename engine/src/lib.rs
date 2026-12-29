//! Detect and remove the visible Gemini sparkle watermark by reverse alpha blending.
//!
//! The logo is white (255) blended over the image: `out = a * 255 + (1 - a) * orig`.
//! Given the alpha map `a`, the original is `orig = (out - a * 255) / (1 - a)`.
//! Only the visible logo is handled. The invisible SynthID watermark is out of scope.

pub mod animation;
pub mod video;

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
    /// Videos from Gemini / Veo (measured on 1080x1920): the Gemini logo in a
    /// 72 px box, 144 px margin, alpha 0.30.
    Video,
}

impl Variant {
    pub const ALL: [Variant; 5] = [
        Variant::Original,
        Variant::PreviewCopy,
        Variant::Flow,
        Variant::Gif,
        Variant::Video,
    ];
    /// Distinct logo shapes, used when searching at other sizes and positions.
    /// (The video logo has the original's shape; videos refit the strength.)
    const SHAPES: [Variant; 2] = [Variant::Original, Variant::Flow];

    pub fn name(self) -> &'static str {
        match self {
            Variant::Original => "original",
            Variant::PreviewCopy => "preview-copy",
            Variant::Flow => "flow",
            Variant::Gif => "gif",
            Variant::Video => "video",
        }
    }

    fn margin(self) -> i64 {
        match self {
            Variant::Original => 64,
            Variant::PreviewCopy => 96,
            Variant::Flow => 200,
            Variant::Gif => 48,
            Variant::Video => 144,
        }
    }

    fn alpha(self) -> &'static AlphaMap {
        static ORIGINAL: OnceLock<AlphaMap> = OnceLock::new();
        static PREVIEW: OnceLock<AlphaMap> = OnceLock::new();
        static FLOW: OnceLock<AlphaMap> = OnceLock::new();
        static GIF: OnceLock<AlphaMap> = OnceLock::new();
        static VIDEO: OnceLock<AlphaMap> = OnceLock::new();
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
            // Same shape as the original download, resampled and rescaled
            // from its 0.50 peak to the 0.30 measured in videos.
            Variant::Video => VIDEO.get_or_init(|| {
                let m = Variant::Original.alpha().scaled(VIDEO_LOGO);
                let peak = m.a.iter().cloned().fold(0.0f32, f32::max);
                let k = VIDEO_ALPHA / peak;
                AlphaMap::new(VIDEO_LOGO, m.a.iter().map(|a| a * k).collect())
            }),
        }
    }
}

/// Logo box (px) and peak opacity of the video watermark.
const VIDEO_LOGO: usize = 72;
const VIDEO_ALPHA: f32 = 0.30;
/// Short side (px) of the video the logo was measured on.
const VIDEO_SHORT: i64 = 1080;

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

/// How well a logo layer explains the outline pixels one by one:
/// (average, weakest quadrant), 1.0 = every pixel, about -1.0 = no logo.
///
/// Printed text under the logo has edges far stronger than the logo's own, so
/// sums over the outline (as in [`score_at`]) are swamped by a few letters.
/// Here each outline pixel has one vote, capped at the step the logo causes
/// there, in the log domain where that step does not depend on the
/// background: a pixel votes for the logo if removing the layer flattens it,
/// against if it was already flat, and not at all if a letter edge runs
/// through it.
fn vote_at(img: &RgbaImage, map: &AlphaMap, x0: i64, y0: i64, gain: f32) -> (f32, f32) {
    let n = map.size;
    let layer = |i: usize, g: f32| (1.0 - (map.a[i] * g).min(MAX_ALPHA)).ln();
    let log = |x: usize, y: usize| {
        let p = img.get_pixel((x0 + x as i64) as u32, (y0 + y as i64) as u32);
        (LOGO_VALUE + 0.5 - luma(p)).max(0.5).ln()
    };
    let mut votes = [0.0f32; 4];
    let mut total = [0.0f32; 4];
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let i = y * n + x;
            if map.edge[i] == 0.0 {
                continue;
            }
            let q = usize::from(x >= n / 2) + 2 * usize::from(y >= n / 2);
            let v0 = log(x, y);
            for (j, v) in [(i + 1, log(x + 1, y) - v0), (i + n, log(x, y + 1) - v0)] {
                let t = layer(j, gain) - layer(i, gain);
                // The cap ignores `gain`, so votes compare across strengths.
                let cap = (layer(j, 1.0) - layer(i, 1.0)).abs();
                if cap > VOTE_MIN_STEP {
                    votes[q] += v.abs().min(cap) - (v - t).abs().min(cap);
                    total[q] += cap;
                }
            }
        }
    }
    let q: [f32; 4] = std::array::from_fn(|i| votes[i] / total[i].max(1e-6));
    (
        q.iter().sum::<f32>() / 4.0,
        q.iter().cloned().fold(f32::MAX, f32::min),
    )
}

/// Outline steps (log domain) smaller than this do not vote.
const VOTE_MIN_STEP: f32 = 0.01;
/// Votes (average, weakest quadrant) that prove a logo at a known placement.
/// Under dense text real logos measured 0.54 / 0.37; the best of thousands of
/// logo-free boxes stayed below 0.
const VOTE_FOUND: (f32, f32) = (0.3, 0.1);
/// A match with a lower average vote is texture or text, not a logo. Real
/// logos measured 0.04 (faint Flow logo on grass) or more, letters taken for
/// a logo -0.11 or less.
const VOTE_FLOOR: f32 = -0.05;

/// Find a logo at a known placement by [`vote_at`], which also works when
/// printed text runs under the logo. `score` is the average vote.
fn detect_by_votes(img: &RgbaImage) -> Option<Detection> {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let mut best: Option<Detection> = None;
    for v in Variant::ALL {
        let map = v.alpha();
        let n = map.size as i64;
        for dy in -SEARCH_RADIUS..=SEARCH_RADIUS {
            for dx in -SEARCH_RADIUS..=SEARCH_RADIUS {
                let (x, y) = (w - v.margin() - n + dx, h - v.margin() - n + dy);
                if x < 0 || y < 0 || x + n > w || y + n > h {
                    continue;
                }
                let (score, weakest) = vote_at(img, map, x, y, 1.0);
                if score >= VOTE_FOUND.0
                    && weakest >= VOTE_FOUND.1
                    && best.is_none_or(|b| score > b.score)
                {
                    best = Some(Detection {
                        variant: v,
                        x: x as u32,
                        y: y as u32,
                        size: n as u32,
                        gain: 1.0,
                        score,
                    });
                }
            }
        }
    }
    let mut d = best?;
    // Stay at the measured strength unless another one is clearly better: on
    // bright paper the votes hardly change with small steps.
    let unit = d.score;
    for step in 0..=20 {
        let g = 0.8 + step as f32 * 0.02;
        let (score, _) = vote_at(img, d.variant.alpha(), d.x as i64, d.y as i64, g);
        if score > d.score && score > unit + 0.05 {
            d.score = score;
            d.gain = g;
        }
    }
    Some(d)
}

/// Find the logo. Returns the best candidate even if its score is low; compare
/// `score` against a threshold (see [`DEFAULT_THRESHOLD`]).
///
/// The known placements are tried first. If none of them fits, the logo
/// shapes are searched at other sizes and margins, which covers resized images
/// and resolutions not measured yet.
pub fn detect(img: &RgbaImage) -> Option<Detection> {
    detect_with(img, true)
}

/// [`detect`], optionally without the slower search at other sizes.
fn detect_with(img: &RgbaImage, scaled: bool) -> Option<Detection> {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let mut best: Option<Detection> = None;
    for v in Variant::ALL {
        let map = v.alpha();
        let n = map.size as i64;
        let (ex, ey) = (w - v.margin() - n, h - v.margin() - n);
        consider(&mut best, img, v, map, ex, ey, SEARCH_RADIUS, 1.0);
    }
    // Videos at other resolutions: logo and margin scale with the short side.
    let short = w.min(h);
    let n = (VIDEO_LOGO as i64 * short + VIDEO_SHORT / 2) / VIDEO_SHORT;
    if n != VIDEO_LOGO as i64 && n >= 16 {
        let map = map_at(Variant::Video, n as u32);
        let m = (Variant::Video.margin() * short + VIDEO_SHORT / 2) / VIDEO_SHORT;
        let (ex, ey) = (w - m - n, h - m - n);
        consider(
            &mut best,
            img,
            Variant::Video,
            &map,
            ex,
            ey,
            SEARCH_RADIUS,
            1.0,
        );
    }
    if let Some(d) = best.as_mut() {
        refine_gain(img, d, 0.8, 1.2);
    }
    if scaled
        && best.is_none_or(|b| b.score < DEFAULT_THRESHOLD)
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

/// Refit the strength of the logo `d` (its kind, size and position) to the
/// best score with a gain between `lo` and `hi` times its alpha map, in steps
/// of 0.01. The logo box must lie inside `img`.
pub fn fit_strength(img: &RgbaImage, d: &Detection, lo: f32, hi: f32) -> Detection {
    let map = map_at(d.variant, d.size);
    let mut out = Detection {
        gain: lo,
        score: f32::MIN,
        ..*d
    };
    let steps = ((hi - lo) / 0.01).round().max(0.0) as i32;
    for step in 0..=steps {
        let g = lo + step as f32 * 0.01;
        let s = score_at(img, &map, d.x as i64, d.y as i64, g);
        if s > out.score {
            out.score = s;
            out.gain = g;
        }
    }
    out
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

/// Most logos removed from one image. Regenerating or editing an image in
/// Gemini again and again stamps more logos, often only a few pixels apart.
pub const MAX_LOGOS: usize = 6;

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

/// A detection this weak is still worth checking for stacked logos: two logos
/// on top of each other fit a single logo badly.
const STACK_HINT: f32 = 0.3;
/// How far (px) from the anchor stacked layers are looked for.
const PEEL_REACH: i64 = 16;
/// Part of a full layer's outline a match must explain to count as a layer.
const PEEL_MIN: f32 = 0.75;
/// Cosine between layer outline and image gradients a match needs.
const PEEL_MIN_COS: f32 = 0.5;
/// A single logo fit this well needs no stack check.
const CLEAN_FIT: f32 = 0.95;

/// Find and remove logos one after another until none is left, modifying
/// `img`. Returns the logos removed and the first best candidate.
pub fn remove_all(img: &mut RgbaImage, threshold: f32) -> (Vec<Detection>, Option<Detection>) {
    let original = img.clone();
    let mut found: Vec<Detection> = Vec::new();
    let mut first_best = None;
    for _ in 0..MAX_LOGOS {
        // Later logos sit at a known spot or next to an earlier one.
        let mut best = detect_with(img, found.is_empty());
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
        let map = map_at(d.variant, d.size);
        if vote_at(img, &map, d.x as i64, d.y as i64, d.gain).0 < VOTE_FLOOR {
            break;
        }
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

    // Logos stacked on (almost) the same spot: a single-logo fit removes one
    // of them at a wrong strength and leaves a sharp ring. Peel them layer by
    // layer instead, starting again from the original pixels.
    let needs_check = found.is_empty() || found.iter().any(|d| d.score < CLEAN_FIT);
    if needs_check {
        // Where to look: the logo found, the best weak candidate, and (when
        // nothing was found) every known placement.
        let mut anchors: Vec<Detection> = found.first().copied().into_iter().collect();
        anchors.extend(first_best.filter(|b| b.score >= STACK_HINT));
        if found.is_empty() {
            let (w, h) = (original.width() as i64, original.height() as i64);
            for v in Variant::ALL {
                let n = v.alpha().size as i64;
                let (x, y) = (w - v.margin() - n, h - v.margin() - n);
                if x >= 0 && y >= 0 {
                    anchors.push(Detection {
                        variant: v,
                        x: x as u32,
                        y: y as u32,
                        size: n as u32,
                        gain: 1.0,
                        score: 0.0,
                    });
                }
            }
        }
        let mut best_peel: Option<(f32, Vec<Detection>, RgbaImage)> = None;
        for anchor in &anchors {
            let layers = peel_layers(&original, anchor);
            if layers.is_empty() || layers.len() < found.len() {
                continue;
            }
            let mut peeled = original.clone();
            for d in &layers {
                remove(&mut peeled, d);
            }
            // Keep the peeled result only if no logo is left at the spot.
            let left = detect_near(&peeled, &layers[0]).map_or(0.0, |d| d.score);
            if left >= threshold {
                continue;
            }
            let total: f32 = layers.iter().map(|d| d.score).sum();
            if best_peel.as_ref().is_none_or(|b| total > b.0) {
                best_peel = Some((total, layers, peeled));
            }
        }
        if let Some((_, layers, peeled)) = best_peel {
            *img = peeled;
            found = layers;
        }
    }

    // Text under the logo hides it from the outline score, or skews its
    // strength. The votes see past the text, so they decide unless the fit
    // above is already clean there.
    if let Some(d) = detect_by_votes(&original) {
        let same = |f: &Detection| {
            f.variant == d.variant && f.x.abs_diff(d.x) <= 1 && f.y.abs_diff(d.y) <= 1
        };
        let settled = found.len() > 1 && found.iter().any(same)
            || found.iter().any(|f| same(f) && f.score >= CLEAN_FIT);
        if !settled {
            *img = original;
            remove(img, &d);
            found = vec![d];
        }
    }
    (found, first_best)
}

/// Matching pursuit for logos of one kind stacked around `anchor`.
///
/// Every layer multiplies `255 - pixel` by `1 - alpha`, so in the log domain
/// `ln(255 - pixel)` the layers simply add up. The search correlates the
/// gradients of that log image with the gradients of `ln(1 - alpha)`, takes
/// the best offset, subtracts that layer and repeats while the best match
/// still explains most of a full layer.
fn peel_layers(img: &RgbaImage, anchor: &Detection) -> Vec<Detection> {
    let n = anchor.size as i64;
    // Stacked logos drift by a few pixels; farther ones are found one by one.
    let reach = (n / 2 + 4).min(PEEL_REACH);
    let (w, h) = (img.width() as i64, img.height() as i64);
    let rx0 = (anchor.x as i64 - reach).max(0);
    let ry0 = (anchor.y as i64 - reach).max(0);
    let rx1 = (anchor.x as i64 + n + reach).min(w);
    let ry1 = (anchor.y as i64 + n + reach).min(h);
    let (rw, rh) = ((rx1 - rx0) as usize, (ry1 - ry0) as usize);
    if rw < n as usize + 1 || rh < n as usize + 1 {
        return Vec::new();
    }
    let gain = if anchor.score >= CLEAN_FIT {
        anchor.gain
    } else {
        1.0
    };
    let map = map_at(anchor.variant, anchor.size);
    let nu = n as usize;
    let t: Vec<f32> = map
        .a
        .iter()
        .map(|a| (1.0 - (a * gain).min(MAX_ALPHA)).ln())
        .collect();
    // Template gradients (forward differences) and their energy.
    let mut tx = vec![0.0f32; nu * nu];
    let mut ty = vec![0.0f32; nu * nu];
    let mut energy = 0.0f32;
    for y in 0..nu {
        for x in 0..nu {
            let i = y * nu + x;
            if x + 1 < nu {
                tx[i] = t[i + 1] - t[i];
            }
            if y + 1 < nu {
                ty[i] = t[i + nu] - t[i];
            }
            energy += tx[i] * tx[i] + ty[i] * ty[i];
        }
    }
    if energy <= 0.0 {
        return Vec::new();
    }
    // Log-image gradients over the region.
    let lg: Vec<f32> = (0..rh)
        .flat_map(|y| (0..rw).map(move |x| (y, x)))
        .map(|(y, x)| {
            let p = img.get_pixel((rx0 as usize + x) as u32, (ry0 as usize + y) as u32);
            (LOGO_VALUE + 0.5 - luma(p)).max(0.5).ln()
        })
        .collect();
    let mut gx = vec![0.0f32; rw * rh];
    let mut gy = vec![0.0f32; rw * rh];
    for y in 0..rh {
        for x in 0..rw {
            let i = y * rw + x;
            if x + 1 < rw {
                gx[i] = lg[i + 1] - lg[i];
            }
            if y + 1 < rh {
                gy[i] = lg[i + rw] - lg[i];
            }
        }
    }
    // Only outline pixels carry template gradient.
    let pts: Vec<(usize, usize, f32, f32)> = (0..nu * nu)
        .filter(|&i| tx[i] != 0.0 || ty[i] != 0.0)
        .map(|i| (i / nu, i % nu, tx[i], ty[i]))
        .collect();
    let mut layers = Vec::new();
    for _ in 0..MAX_LOGOS {
        let mut best = (f32::MIN, 0usize, 0usize);
        for oy in 0..=rh - nu {
            for ox in 0..=rw - nu {
                let mut c = 0.0f32;
                for &(y, x, ax, ay) in &pts {
                    let j = (oy + y) * rw + ox + x;
                    c += ax * gx[j] + ay * gy[j];
                }
                if c > best.0 {
                    best = (c, ox, oy);
                }
            }
        }
        let (c, ox, oy) = best;
        // The outline must also dominate the gradients under it, or this is
        // texture that happens to line up (real layers measured >= 0.72,
        // texture <= 0.28).
        let under: f32 = pts
            .iter()
            .map(|&(y, x, _, _)| {
                let j = (oy + y) * rw + ox + x;
                gx[j] * gx[j] + gy[j] * gy[j]
            })
            .sum();
        let cos = c / (energy.sqrt() * under.sqrt()).max(1e-9);
        if c < PEEL_MIN * energy || cos < PEEL_MIN_COS {
            break;
        }
        for y in 0..nu {
            let row = (oy + y) * rw + ox;
            for x in 0..nu {
                let i = y * nu + x;
                gx[row + x] -= tx[i];
                gy[row + x] -= ty[i];
            }
        }
        layers.push(Detection {
            variant: anchor.variant,
            x: (rx0 as usize + ox) as u32,
            y: (ry0 as usize + oy) as u32,
            size: anchor.size,
            gain,
            score: c / energy,
        });
    }
    layers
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

/// Look for another logo like `prev` anywhere within one logo size of it. A
/// second stamp has the same strength, so only the position is searched.
fn detect_near(img: &RgbaImage, prev: &Detection) -> Option<Detection> {
    let map = map_at(prev.variant, prev.size);
    let (w, h) = (img.width() as i64, img.height() as i64);
    let n = prev.size as i64;
    // Every other pixel first, then the full grid around the best spot.
    let mut coarse: Option<(f32, i64, i64)> = None;
    let r = n;
    for dy in (-r..=r).step_by(2) {
        for dx in (-r..=r).step_by(2) {
            let (x0, y0) = (prev.x as i64 + dx, prev.y as i64 + dy);
            if x0 < 0 || y0 < 0 || x0 + n > w || y0 + n > h {
                continue;
            }
            let s = score_at(img, &map, x0, y0, prev.gain);
            if coarse.is_none_or(|c| s > c.0) {
                coarse = Some((s, x0, y0));
            }
        }
    }
    let (_, cx, cy) = coarse?;
    let mut best = None;
    consider(&mut best, img, prev.variant, &map, cx, cy, 1, prev.gain);
    best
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
