//! Animated (and still) GIFs.
//!
//! The logo sits in the same place in every frame, so it is detected once on
//! the average of all frames, where dithering noise and motion are smoothed
//! out. Then only the pixels under the logo are changed: each one is unblended,
//! smoothed with its neighbors (GIF dithering leaves speckles otherwise) and
//! mapped back to the nearest color of its frame's palette. Everything else
//! (palettes, timing, disposal, loop count and all other pixels) is copied
//! unchanged, so the file looks the same apart from the logo.

use crate::{Detection, alpha_box, remove_all, unblend};
use anyhow::{Context, Result, bail};
use gif::{ColorOutput, DecodeOptions, DisposalMethod, Encoder, Frame, Repeat};
use image::{Rgba, RgbaImage};
use std::borrow::Cow;

/// What came out of processing a GIF.
pub struct GifOutcome {
    /// The first frame as shown, before and after.
    pub first_before: RgbaImage,
    pub first_after: RgbaImage,
    /// Logos removed, in order. Empty when none was found.
    pub detections: Vec<Detection>,
    /// The best candidate, even when below threshold.
    pub best: Option<Detection>,
    /// The cleaned GIF file. Same bytes layout as the input apart from the logo
    /// pixels; `None` when no logo was found.
    pub data: Option<Vec<u8>>,
}

struct Decoded {
    width: u16,
    height: u16,
    global_palette: Option<Vec<u8>>,
    repeat: Repeat,
    frames: Vec<Frame<'static>>,
}

fn decode(bytes: &[u8]) -> Result<Decoded> {
    let mut opts = DecodeOptions::new();
    opts.set_color_output(ColorOutput::Indexed);
    let mut dec = opts.read_info(bytes).context("not a GIF")?;
    let mut frames = Vec::new();
    while let Some(f) = dec.read_next_frame()? {
        frames.push(f.clone());
    }
    if frames.is_empty() {
        bail!("GIF has no frames");
    }
    Ok(Decoded {
        width: dec.width(),
        height: dec.height(),
        global_palette: dec.global_palette().map(<[u8]>::to_vec),
        repeat: dec.repeat(),
        frames,
    })
}

fn palette<'a>(g: &'a Decoded, f: &'a Frame) -> Result<&'a [u8]> {
    f.palette
        .as_deref()
        .or(g.global_palette.as_deref())
        .context("GIF frame without a palette")
}

/// Every frame as it appears on screen, honoring transparency and disposal.
fn composite(g: &Decoded) -> Result<Vec<RgbaImage>> {
    let (w, h) = (g.width as u32, g.height as u32);
    let mut canvas = RgbaImage::new(w, h);
    let mut shown = Vec::with_capacity(g.frames.len());
    for f in &g.frames {
        let pal = palette(g, f)?;
        let before = canvas.clone();
        for fy in 0..f.height as u32 {
            for fx in 0..f.width as u32 {
                let (x, y) = (f.left as u32 + fx, f.top as u32 + fy);
                if x >= w || y >= h {
                    continue;
                }
                let idx = f.buffer[(fy * f.width as u32 + fx) as usize];
                if f.transparent == Some(idx) {
                    continue;
                }
                let i = idx as usize * 3;
                if i + 2 < pal.len() {
                    canvas.put_pixel(x, y, Rgba([pal[i], pal[i + 1], pal[i + 2], 255]));
                }
            }
        }
        shown.push(canvas.clone());
        match f.dispose {
            DisposalMethod::Background => {
                for fy in 0..f.height as u32 {
                    for fx in 0..f.width as u32 {
                        let (x, y) = (f.left as u32 + fx, f.top as u32 + fy);
                        if x < w && y < h {
                            canvas.put_pixel(x, y, Rgba([0, 0, 0, 0]));
                        }
                    }
                }
            }
            DisposalMethod::Previous => canvas = before,
            _ => {}
        }
    }
    Ok(shown)
}

fn average(frames: &[RgbaImage]) -> RgbaImage {
    let (w, h) = frames[0].dimensions();
    let mut sum = vec![0u32; (w * h * 3) as usize];
    for f in frames {
        for (i, p) in f.pixels().enumerate() {
            for c in 0..3 {
                sum[i * 3 + c] += p.0[c] as u32;
            }
        }
    }
    let n = frames.len() as u32;
    RgbaImage::from_fn(w, h, |x, y| {
        let i = ((y * w + x) * 3) as usize;
        Rgba([
            ((sum[i] + n / 2) / n) as u8,
            ((sum[i + 1] + n / 2) / n) as u8,
            ((sum[i + 2] + n / 2) / n) as u8,
            255,
        ])
    })
}

/// Unblends the logos in a frame, then smooths their outline.
///
/// GIF colors are quantized and dithered, so the unblended outline keeps a
/// faint ring. Pixels on the outline take the median of their 3x3
/// neighborhood, which removes the ring without blurring the rest.
struct Fixer {
    /// Region holding every logo box plus one pixel of border.
    x0: u32,
    y0: u32,
    w: u32,
    h: u32,
    /// Combined opacity layers per pixel of the region, in removal order.
    alpha: Vec<Vec<f32>>,
    /// Pixels on a logo outline.
    edge: Vec<bool>,
}

/// Values a frame's region takes after cleaning; `None` outside the logos.
struct Cleaned {
    x0: u32,
    y0: u32,
    w: u32,
    h: u32,
    rgb: Vec<[f32; 3]>,
    touched: Vec<bool>,
}

impl Cleaned {
    fn get(&self, x: u32, y: u32) -> Option<[f32; 3]> {
        if x < self.x0 || y < self.y0 || x >= self.x0 + self.w || y >= self.y0 + self.h {
            return None;
        }
        let i = ((y - self.y0) * self.w + (x - self.x0)) as usize;
        self.touched[i].then_some(self.rgb[i])
    }
}

impl Fixer {
    fn new(ds: &[Detection], width: u32, height: u32) -> Self {
        let x0 = ds.iter().map(|d| d.x).min().unwrap_or(0).saturating_sub(1);
        let y0 = ds.iter().map(|d| d.y).min().unwrap_or(0).saturating_sub(1);
        let x1 = ds
            .iter()
            .map(|d| d.x + d.size)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
            .min(width);
        let y1 = ds
            .iter()
            .map(|d| d.y + d.size)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
            .min(height);
        let (w, h) = (x1 - x0, y1 - y0);
        let mut alpha = vec![Vec::new(); (w * h) as usize];
        let mut edge = vec![false; (w * h) as usize];
        for d in ds {
            let a = alpha_box(d);
            let n = d.size as usize;
            let peak = a.iter().cloned().fold(0.0f32, f32::max);
            for y in 0..n {
                for x in 0..n {
                    let i = ((d.y + y as u32 - y0) * w + (d.x + x as u32 - x0)) as usize;
                    let v = a[y * n + x];
                    if v > 0.0 {
                        alpha[i].push(v);
                    }
                    let gx = if x + 1 < n {
                        (a[y * n + x + 1] - v).abs()
                    } else {
                        0.0
                    };
                    let gy = if y + 1 < n {
                        (a[(y + 1) * n + x] - v).abs()
                    } else {
                        0.0
                    };
                    if gx + gy > 0.07 * peak {
                        // Mark the pixel and its four neighbors.
                        let (px, py) = ((d.x + x as u32 - x0) as i64, (d.y + y as u32 - y0) as i64);
                        for (dx, dy) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                            let (qx, qy) = (px + dx, py + dy);
                            if qx >= 0 && qy >= 0 && qx < w as i64 && qy < h as i64 {
                                edge[(qy as u32 * w + qx as u32) as usize] = true;
                            }
                        }
                    }
                }
            }
        }
        Fixer {
            x0,
            y0,
            w,
            h,
            alpha,
            edge,
        }
    }

    fn clean(&self, screen: &RgbaImage) -> Cleaned {
        let (w, h) = (self.w, self.h);
        let mut rgb = vec![[0.0f32; 3]; (w * h) as usize];
        let mut touched = vec![false; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                let p = screen.get_pixel(self.x0 + x, self.y0 + y).0;
                let mut c = [p[0] as f32, p[1] as f32, p[2] as f32];
                for &a in &self.alpha[i] {
                    for v in &mut c {
                        *v = unblend(*v, a).clamp(0.0, 255.0);
                    }
                }
                rgb[i] = c;
                touched[i] = !self.alpha[i].is_empty() || self.edge[i];
            }
        }
        let mut out = rgb.clone();
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                if !touched[i] {
                    continue;
                }
                for c in 0..3 {
                    let mut nb: Vec<f32> = Vec::with_capacity(9);
                    for dy in -1i64..=1 {
                        for dx in -1i64..=1 {
                            let (qx, qy) = (x as i64 + dx, y as i64 + dy);
                            if qx >= 0 && qy >= 0 && qx < w as i64 && qy < h as i64 {
                                nb.push(rgb[(qy as u32 * w + qx as u32) as usize][c]);
                            }
                        }
                    }
                    nb.sort_by(f32::total_cmp);
                    out[i][c] = nb[nb.len() / 2];
                }
            }
        }
        Cleaned {
            x0: self.x0,
            y0: self.y0,
            w,
            h,
            rgb: out,
            touched,
        }
    }
}

fn nearest(pal: &[u8], skip: Option<u8>, c: [f32; 3]) -> u8 {
    let mut best = (f32::MAX, 0u8);
    for (i, p) in pal.chunks_exact(3).enumerate().take(256) {
        if skip == Some(i as u8) {
            continue;
        }
        let d: f32 = (0..3).map(|k| (p[k] as f32 - c[k]).powi(2)).sum();
        if d < best.0 {
            best = (d, i as u8);
        }
    }
    best.1
}

/// Detect and remove the logo(s) in a GIF file's bytes.
pub fn process_gif(bytes: &[u8], threshold: f32) -> Result<GifOutcome> {
    let g = decode(bytes)?;
    let shown = composite(&g)?;
    let mut avg = average(&shown);
    let (detections, best) = remove_all(&mut avg, threshold);
    let first_before = shown[0].clone();
    if detections.is_empty() {
        return Ok(GifOutcome {
            first_after: first_before.clone(),
            first_before,
            detections,
            best,
            data: None,
        });
    }
    let fix = Fixer::new(&detections, g.width as u32, g.height as u32);

    let mut out = Vec::new();
    {
        let gp = g.global_palette.as_deref().unwrap_or(&[]);
        let mut enc = Encoder::new(&mut out, g.width, g.height, gp)?;
        enc.set_repeat(g.repeat)?;
        for (f, screen) in g.frames.iter().zip(&shown) {
            let pal = palette(&g, f)?;
            let cleaned = fix.clean(screen);
            let mut buf = f.buffer.to_vec();
            for fy in 0..f.height as u32 {
                for fx in 0..f.width as u32 {
                    let (x, y) = (f.left as u32 + fx, f.top as u32 + fy);
                    let k = (fy * f.width as u32 + fx) as usize;
                    if f.transparent == Some(buf[k]) {
                        continue;
                    }
                    if let Some(c) = cleaned.get(x, y) {
                        buf[k] = nearest(pal, f.transparent, c);
                    }
                }
            }
            let mut nf = f.clone();
            nf.buffer = Cow::Owned(buf);
            nf.interlaced = false;
            enc.write_frame(&nf)?;
        }
    }
    let after = decode(&out)?;
    let first_after = composite(&after)?.swap_remove(0);
    Ok(GifOutcome {
        first_before,
        first_after,
        detections,
        best,
        data: Some(out),
    })
}
