//! Videos (MP4, MOV, WebM, …) through an external `ffmpeg` program.
//!
//! The logo sits in the same place for the whole video, like in a GIF, so it
//! is detected once on the average of frames sampled across the video, where
//! moving content blurs away and the logo stays sharp.
//!
//! Frames are cleaned in their native YUV 4:2:0 form, so nothing outside the
//! logo changes color: ffmpeg decodes to a `yuv4mpegpipe` stream, each frame's
//! logo area is unblended and its outline repaired, and a second ffmpeg encodes
//! H.264 and copies the audio from the original file.

use crate::{Detection, alpha_box, remove_all};
use anyhow::{Context, Result, bail};
use image::{Rgba, RgbaImage};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// File extensions treated as video.
pub const VIDEO_EXTS: [&str; 6] = ["mp4", "mov", "m4v", "webm", "mkv", "avi"];

/// How many frames the detection averages, spread over the whole video.
const ANALYSIS_FRAMES: f64 = 60.0;

pub fn is_video(p: &Path) -> bool {
    p.extension()
        .is_some_and(|e| VIDEO_EXTS.contains(&e.to_string_lossy().to_lowercase().as_str()))
}

/// Extension of the cleaned file: `.mov` stays `.mov`, everything else
/// becomes `.mp4` (H.264 does not fit in WebM).
pub fn output_extension(src: &Path) -> &'static str {
    match src.extension().map(|e| e.to_string_lossy().to_lowercase()) {
        Some(e) if e == "mov" => "mov",
        _ => "mp4",
    }
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    }
}

/// Find an ffmpeg program: `$GWR_FFMPEG`, then each of `dirs`, then `PATH`.
pub fn find_ffmpeg(dirs: &[PathBuf]) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("GWR_FFMPEG").map(PathBuf::from)
        && p.is_file()
    {
        return Some(p);
    }
    let path_dirs = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .unwrap_or_default();
    // Common install places that GUI apps on macOS do not get on their PATH.
    let extra = [
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    dirs.iter()
        .chain(path_dirs.iter())
        .chain(extra.iter())
        .map(|d| d.join(exe_name()))
        .find(|p| p.is_file())
}

fn command(ff: &Path) -> Command {
    let mut c = Command::new(ff);
    c.arg("-hide_banner").arg("-nostdin");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console window flashing up from the GUI app.
        c.creation_flags(0x0800_0000);
    }
    c
}

/// What ffmpeg reports about the input.
#[derive(Debug, Clone, Default)]
pub struct VideoInfo {
    /// Seconds; 0 when unknown.
    pub duration: f64,
    /// The video is tagged BT.709 (HD) colors.
    pub bt709: bool,
    /// Codec of the first audio stream, if any (e.g. "aac").
    pub audio: Option<String>,
}

fn probe(ff: &Path, src: &Path) -> Result<VideoInfo> {
    // `ffmpeg -i FILE` with no output prints the stream list and exits 1.
    let out = command(ff)
        .arg("-i")
        .arg(src)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .context("could not run ffmpeg")?;
    let text = String::from_utf8_lossy(&out.stderr);
    parse_info(&text).with_context(|| {
        let last = text.lines().last().unwrap_or("").trim().to_string();
        format!("no video stream ({last})")
    })
}

fn parse_info(text: &str) -> Option<VideoInfo> {
    let mut info = VideoInfo::default();
    let mut has_video = false;
    for line in text.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("Duration: ") {
            let t = rest.split(',').next().unwrap_or("");
            let parts: Vec<f64> = t.split(':').filter_map(|p| p.trim().parse().ok()).collect();
            if parts.len() == 3 {
                info.duration = parts[0] * 3600.0 + parts[1] * 60.0 + parts[2];
            }
        } else if l.starts_with("Stream #") {
            if let Some(v) = l.split(" Video: ").nth(1) {
                if !has_video {
                    has_video = true;
                    info.bt709 = v.contains("bt709");
                }
            } else if let Some(a) = l.split(" Audio: ").nth(1)
                && info.audio.is_none()
            {
                info.audio = a.split([' ', ',']).next().map(str::to_string);
            }
        }
    }
    has_video.then_some(info)
}

/// A `yuv4mpegpipe` stream of 8-bit 4:2:0 frames.
struct Y4m<R: Read> {
    r: BufReader<R>,
    header: String,
    w: usize,
    h: usize,
    /// Frames per second from the header.
    fps: f64,
    full_range: bool,
}

impl<R: Read> Y4m<R> {
    fn open(r: R) -> Result<Self> {
        let mut r = BufReader::with_capacity(1 << 20, r);
        let mut header = String::new();
        r.read_line(&mut header)?;
        if !header.starts_with("YUV4MPEG2") {
            bail!("ffmpeg produced no video frames");
        }
        let (mut w, mut h, mut fps, mut full_range) = (0, 0, 0.0, false);
        for tok in header.split_whitespace().skip(1) {
            let (k, v) = tok.split_at(1);
            match k {
                "W" => w = v.parse()?,
                "H" => h = v.parse()?,
                "F" => {
                    if let Some((n, d)) = v.split_once(':') {
                        let (n, d): (f64, f64) = (n.parse()?, d.parse()?);
                        if d > 0.0 {
                            fps = n / d;
                        }
                    }
                }
                "C" if !v.starts_with("420") => bail!("unexpected pixel format {v}"),
                "X" if v == "COLORRANGE=FULL" => full_range = true,
                _ => {}
            }
        }
        if w == 0 || h == 0 {
            bail!("bad video size");
        }
        Ok(Y4m {
            r,
            header,
            w,
            h,
            fps,
            full_range,
        })
    }

    fn frame_len(&self) -> usize {
        self.w * self.h + 2 * self.w.div_ceil(2) * self.h.div_ceil(2)
    }

    /// Read the next frame into `buf`; false at the end of the stream.
    fn next(&mut self, buf: &mut Vec<u8>) -> Result<bool> {
        let mut line = String::new();
        if self.r.read_line(&mut line)? == 0 {
            return Ok(false);
        }
        if !line.starts_with("FRAME") {
            bail!("broken frame stream");
        }
        buf.resize(self.frame_len(), 0);
        self.r.read_exact(buf)?;
        Ok(true)
    }
}

/// Collect a child's stderr in the background so it can never block.
fn drain_stderr(child: &mut Child) -> std::thread::JoinHandle<String> {
    let mut err = child.stderr.take();
    std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(e) = err.as_mut() {
            let _ = e.read_to_string(&mut s);
        }
        s
    })
}

fn decoder(ff: &Path, src: &Path, filter: Option<&str>) -> Result<Child> {
    let mut c = command(ff);
    c.args(["-v", "error", "-i"]).arg(src);
    c.args(["-map", "0:v:0", "-an", "-sn"]);
    if let Some(f) = filter {
        c.args(["-vf", f]);
    }
    c.args(["-pix_fmt", "yuv420p", "-f", "yuv4mpegpipe", "-"]);
    c.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not run ffmpeg")
}

/// Everything known about a video's watermark.
#[derive(Clone)]
pub struct VideoAnalysis {
    pub width: u32,
    pub height: u32,
    pub info: VideoInfo,
    /// Logos found, in removal order. Empty when none was found.
    pub detections: Vec<Detection>,
    /// The best candidate, even when below threshold.
    pub best: Option<Detection>,
    /// A frame from the middle of the video, before and after cleaning.
    pub frame_before: RgbaImage,
    pub frame_after: RgbaImage,
}

/// Find the logo in a video by averaging frames sampled across it.
pub fn analyze_video(ff: &Path, src: &Path, threshold: f32) -> Result<VideoAnalysis> {
    let info = probe(ff, src)?;
    let rate = if info.duration > 0.0 {
        (ANALYSIS_FRAMES / info.duration).clamp(0.05, 4.0)
    } else {
        1.0
    };
    let mut child = decoder(ff, src, Some(&format!("fps={rate:.4}")))?;
    let err = drain_stderr(&mut child);
    let stdout = child.stdout.take().context("ffmpeg output")?;
    let mut y4m = match Y4m::open(stdout) {
        Ok(y) => y,
        Err(e) => {
            let _ = child.wait();
            let msg = err.join().unwrap_or_default();
            bail!("{e}: {}", msg.trim());
        }
    };
    let (w, h) = (y4m.w, y4m.h);
    let middle = ((info.duration * rate) / 2.0).floor() as usize;
    let mut sum = vec![0u32; w * h];
    let mut buf = Vec::new();
    let mut sample: Option<Vec<u8>> = None;
    // The bottom-right quarter of every sampled frame's luma, for fitting
    // the logo strength once the logo is found.
    let (qx, qy) = (w / 2, h / 2);
    let mut quarters: Vec<Vec<u8>> = Vec::new();
    let mut n = 0u32;
    while y4m.next(&mut buf)? {
        for (s, &v) in sum.iter_mut().zip(&buf[..w * h]) {
            *s += v as u32;
        }
        quarters.push(
            (qy..h)
                .flat_map(|y| buf[y * w + qx..y * w + w].iter().copied())
                .collect(),
        );
        if n as usize <= middle {
            sample = Some(buf.clone());
        }
        n += 1;
    }
    let _ = child.wait();
    let _ = err.join();
    if n == 0 {
        bail!("no frames decoded");
    }
    let full_range = y4m.full_range;
    // Average luma as a gray image, stretched to full range so the white logo
    // is 255 like in images.
    let (lo, hi) = luma_range(full_range);
    let mut avg = RgbaImage::from_fn(w as u32, h as u32, |x, y| {
        let v = sum[y as usize * w + x as usize] as f32 / n as f32;
        let g = ((v - lo) * 255.0 / (hi - lo)).round().clamp(0.0, 255.0) as u8;
        Rgba([g, g, g, 255])
    });
    let (mut detections, best) = remove_all(&mut avg, threshold);
    if let [d] = detections.as_mut_slice() {
        let to_full = |v: u8| (v as f32 - lo) * 255.0 / (hi - lo);
        fit_gain(d, &quarters, w - qx, qx, qy, to_full);
    }
    let sample = sample.unwrap_or_default();
    let frame_before = yuv_to_rgba(&sample, w, h, full_range, info.bt709);
    let frame_after = if detections.is_empty() {
        frame_before.clone()
    } else {
        let mut f = sample.clone();
        Cleaner::new(&detections, w, h, full_range).clean(&mut f);
        yuv_to_rgba(&f, w, h, full_range, info.bt709)
    };
    Ok(VideoAnalysis {
        width: w as u32,
        height: h as u32,
        info,
        detections,
        best,
        frame_before,
        frame_after,
    })
}

/// Refit a detection's strength from the sampled frames.
///
/// The score used on images looks at the logo outline, which in a
/// compressed, resampled video is softer than the alpha map and pulls the
/// strength down. Here the solid middle of the logo is compared with the ring
/// just outside it, frame by frame: on flat backgrounds
/// `core = ring + a * (255 - ring)`, so `a` follows by least squares.
fn fit_gain(
    d: &mut Detection,
    quarters: &[Vec<u8>],
    qw: usize,
    qx: usize,
    qy: usize,
    to_full: impl Fn(u8) -> f32,
) {
    const RING: i64 = 6;
    let n = d.size as i64;
    let (bx, by) = (d.x as i64 - qx as i64 - RING, d.y as i64 - qy as i64 - RING);
    let qh = quarters.first().map_or(0, |q| q.len() / qw.max(1)) as i64;
    if bx < 0 || by < 0 || bx + n + 2 * RING > qw as i64 || by + n + 2 * RING > qh {
        return;
    }
    let a = crate::alpha_box(&Detection { gain: 1.0, ..*d });
    let peak = a.iter().cloned().fold(0.0f32, f32::max);
    if peak <= 0.0 {
        return;
    }
    let at = |x: i64, y: i64| -> f32 {
        if x < 0 || y < 0 || x >= n || y >= n {
            0.0
        } else {
            a[(y * n + x) as usize]
        }
    };
    let (mut core, mut ring) = (Vec::new(), Vec::new());
    let side = n + 2 * RING;
    for y in 0..side {
        for x in 0..side {
            let (lx, ly) = (x - RING, y - RING);
            let off = ((by + y) as usize) * qw + (bx + x) as usize;
            let v = at(lx, ly);
            if v >= 0.9 * peak {
                core.push(off);
            } else if v == 0.0 {
                let mut near = false;
                'o: for dy in -RING..=RING {
                    for dx in -RING..=RING {
                        if at(lx + dx, ly + dy) > 0.02 * peak {
                            near = true;
                            break 'o;
                        }
                    }
                }
                let touching = (-2..=2).any(|dy| (-2..=2).any(|dx| at(lx + dx, ly + dy) > 0.0));
                if near && !touching {
                    ring.push(off);
                }
            }
        }
    }
    if core.len() < 16 || ring.len() < 16 {
        return;
    }
    let (mut num, mut den, mut used) = (0.0f64, 0.0f64, 0);
    for q in quarters {
        let mean = |idx: &[usize]| {
            idx.iter().map(|&i| to_full(q[i]) as f64).sum::<f64>() / idx.len() as f64
        };
        let (c, r) = (mean(&core), mean(&ring));
        let var = ring
            .iter()
            .map(|&i| (to_full(q[i]) as f64 - r).powi(2))
            .sum::<f64>()
            / ring.len() as f64;
        let room = 255.0 - r;
        // Only flat backgrounds with room to brighten tell the strength.
        if var.sqrt() > 6.0 || room < 30.0 {
            continue;
        }
        num += (c - r) * room;
        den += room * room;
        used += 1;
    }
    if used < 5 || den <= 0.0 {
        return;
    }
    let fitted = (num / den) as f32 / peak;
    d.gain = fitted.clamp(0.6, 1.4);
}

/// Write a cleaned copy of `src` to `dst`. `progress` gets 0..=1.
pub fn clean_video(
    ff: &Path,
    src: &Path,
    dst: &Path,
    analysis: &VideoAnalysis,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    if analysis.detections.is_empty() {
        bail!("no watermark to remove");
    }
    let mut dec = decoder(ff, src, None)?;
    let dec_err = drain_stderr(&mut dec);
    let mut y4m = Y4m::open(dec.stdout.take().context("ffmpeg output")?)?;
    let (w, h) = (y4m.w, y4m.h);
    let cleaner = Cleaner::new(&analysis.detections, w, h, y4m.full_range);

    let mut enc = command(ff);
    enc.args(["-v", "error", "-y", "-f", "yuv4mpegpipe", "-i", "-", "-i"])
        .arg(src)
        .args(["-map", "0:v:0", "-map", "1:a?", "-map_metadata", "1"])
        .args(["-c:v", "libx264", "-preset", "medium", "-crf", "17"])
        .args(["-pix_fmt", "yuv420p"]);
    if y4m.full_range {
        enc.args(["-color_range", "pc"]);
    }
    if analysis.info.bt709 {
        enc.args([
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
        ]);
    }
    let copy_audio = matches!(
        analysis.info.audio.as_deref(),
        Some("aac" | "mp3" | "ac3" | "eac3" | "alac")
    );
    if copy_audio {
        enc.args(["-c:a", "copy"]);
    } else {
        enc.args(["-c:a", "aac", "-b:a", "192k"]);
    }
    enc.args(["-movflags", "+faststart"]).arg(dst);
    let mut enc = enc
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not run ffmpeg")?;
    let enc_err = drain_stderr(&mut enc);

    let total = (analysis.info.duration * y4m.fps).max(1.0);
    let result = (|| -> Result<()> {
        let mut stdin = enc.stdin.take().context("ffmpeg input")?;
        stdin.write_all(y4m.header.as_bytes())?;
        let mut buf = Vec::new();
        let mut n = 0.0;
        while y4m.next(&mut buf)? {
            cleaner.clean(&mut buf);
            stdin.write_all(b"FRAME\n")?;
            stdin.write_all(&buf)?;
            n += 1.0;
            progress((n / total).min(0.99) as f32);
        }
        Ok(())
    })();
    let _ = dec.wait();
    let status = enc.wait()?;
    let enc_msg = enc_err.join().unwrap_or_default();
    let dec_msg = dec_err.join().unwrap_or_default();
    if let Err(e) = result {
        let _ = std::fs::remove_file(dst);
        bail!("{e}: {} {}", enc_msg.trim(), dec_msg.trim());
    }
    if !status.success() {
        let _ = std::fs::remove_file(dst);
        bail!("ffmpeg failed: {}", enc_msg.trim());
    }
    progress(1.0);
    Ok(())
}

fn luma_range(full: bool) -> (f32, f32) {
    if full { (0.0, 255.0) } else { (16.0, 235.0) }
}

/// One plane's logo region: opacity layers and the outline to repair.
struct PlaneFix {
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    /// Opacity layers per pixel, in removal order.
    alpha: Vec<Vec<f32>>,
    /// Combined opacity relative to the strongest pixel, for chroma smoothing.
    weight: Vec<f32>,
    edge: Vec<bool>,
}

impl PlaneFix {
    /// `scale` = 1 for luma, 2 for 4:2:0 chroma (`pw` x `ph` plane).
    fn new(ds: &[Detection], scale: usize, pw: usize, ph: usize) -> Self {
        let pad = 3;
        let x0 = ds.iter().map(|d| d.x as usize).min().unwrap_or(0) / scale;
        let y0 = ds.iter().map(|d| d.y as usize).min().unwrap_or(0) / scale;
        let x1 = ds
            .iter()
            .map(|d| (d.x + d.size) as usize)
            .max()
            .unwrap_or(0);
        let y1 = ds
            .iter()
            .map(|d| (d.y + d.size) as usize)
            .max()
            .unwrap_or(0);
        let x0 = x0.saturating_sub(pad);
        let y0 = y0.saturating_sub(pad);
        let x1 = (x1.div_ceil(scale) + pad).min(pw);
        let y1 = (y1.div_ceil(scale) + pad).min(ph);
        let (w, h) = (x1 - x0, y1 - y0);
        let mut alpha = vec![Vec::new(); w * h];
        let mut total = vec![0.0f32; w * h];
        for d in ds {
            // This layer's opacity on the plane's grid (box average for chroma).
            let a = alpha_box(d);
            let n = d.size as usize;
            let mut layer = vec![0.0f32; w * h];
            let mut count = vec![0u8; w * h];
            for y in 0..n {
                for x in 0..n {
                    let (px, py) = ((d.x as usize + x) / scale, (d.y as usize + y) / scale);
                    if px < x0 || py < y0 || px >= x1 || py >= y1 {
                        continue;
                    }
                    let i = (py - y0) * w + (px - x0);
                    layer[i] += a[y * n + x];
                    count[i] += 1;
                }
            }
            for i in 0..w * h {
                if count[i] > 0 {
                    let v = layer[i] / (scale * scale) as f32;
                    if v > 0.0 {
                        alpha[i].push(v);
                        total[i] = 1.0 - (1.0 - total[i]) * (1.0 - v);
                    }
                }
            }
        }
        let peak = total.iter().cloned().fold(0.0f32, f32::max).max(1e-6);
        let weight = total.iter().map(|t| t / peak).collect();
        // Outline: where the opacity changes (forward differences, so the pixel
        // to the right and below are marked too).
        let mut core = vec![false; w * h];
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let gx = if x + 1 < w {
                    (total[i + 1] - total[i]).abs()
                } else {
                    0.0
                };
                let gy = if y + 1 < h {
                    (total[i + w] - total[i]).abs()
                } else {
                    0.0
                };
                core[i] = gx + gy > 0.07 * peak;
            }
        }
        let mut edge = vec![false; w * h];
        for y in 0..h {
            for x in 0..w {
                if !core[y * w + x] {
                    continue;
                }
                for (dx, dy) in [(0i64, 0i64), (1, 0), (0, 1)] {
                    let (qx, qy) = (x as i64 + dx, y as i64 + dy);
                    if (qx as usize) < w && (qy as usize) < h {
                        edge[qy as usize * w + qx as usize] = true;
                    }
                }
            }
        }
        PlaneFix {
            x0,
            y0,
            w,
            h,
            alpha,
            weight,
            edge,
        }
    }

    /// Unblend the plane (`stride` wide) toward `white`, from `black`
    /// (luma) or around a neutral `black == white` (chroma), then repair the
    /// outline and, for chroma, smooth the amplified noise.
    fn apply(&self, plane: &mut [u8], stride: usize, black: f32, white: f32, chroma: bool) {
        let (w, h) = (self.w, self.h);
        let mut v = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let mut c = plane[(self.y0 + y) * stride + self.x0 + x] as f32;
                for &a in &self.alpha[i] {
                    c = if chroma {
                        white + (c - white) / (1.0 - a)
                    } else {
                        black + ((c - black) - a * (white - black)) / (1.0 - a)
                    };
                }
                v[i] = c.clamp(0.0, 255.0);
            }
        }
        // Outline pixels: the median of their 3x3 neighborhood. The unblended
        // outline keeps a thin ring from compression and resampling.
        let mut out = v.clone();
        let r = 1i64;
        let mut nb: Vec<f32> = Vec::with_capacity(25);
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if !self.edge[i] {
                    continue;
                }
                nb.clear();
                for dy in -r..=r {
                    for dx in -r..=r {
                        let (qx, qy) = (x as i64 + dx, y as i64 + dy);
                        if qx < 0 || qy < 0 || qx as usize >= w || qy as usize >= h {
                            continue;
                        }
                        nb.push(v[qy as usize * w + qx as usize]);
                    }
                }
                if !nb.is_empty() {
                    nb.sort_by(f32::total_cmp);
                    out[i] = nb[nb.len() / 2];
                }
            }
        }
        if chroma {
            // Unblending multiplies chroma noise; blend toward a 3x3 mean as
            // strongly as the logo was opaque.
            let src = out.clone();
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    let k = self.weight[i];
                    if k <= 0.0 {
                        continue;
                    }
                    let (mut s, mut c) = (0.0, 0.0);
                    for dy in -1i64..=1 {
                        for dx in -1i64..=1 {
                            let (qx, qy) = (x as i64 + dx, y as i64 + dy);
                            if qx >= 0 && qy >= 0 && (qx as usize) < w && (qy as usize) < h {
                                s += src[qy as usize * w + qx as usize];
                                c += 1.0;
                            }
                        }
                    }
                    out[i] = src[i] * (1.0 - k) + s / c * k;
                }
            }
        }
        for y in 0..h {
            for x in 0..w {
                plane[(self.y0 + y) * stride + self.x0 + x] =
                    out[y * w + x].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Removes the detected logos from 4:2:0 frames of one size.
struct Cleaner {
    w: usize,
    h: usize,
    full_range: bool,
    luma: PlaneFix,
    chroma: PlaneFix,
}

impl Cleaner {
    fn new(ds: &[Detection], w: usize, h: usize, full_range: bool) -> Self {
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        Cleaner {
            w,
            h,
            full_range,
            luma: PlaneFix::new(ds, 1, w, h),
            chroma: PlaneFix::new(ds, 2, cw, ch),
        }
    }

    fn clean(&self, frame: &mut [u8]) {
        let (w, h) = (self.w, self.h);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let (lo, hi) = luma_range(self.full_range);
        let (y, rest) = frame.split_at_mut(w * h);
        let (u, v) = rest.split_at_mut(cw * ch);
        self.luma.apply(y, w, lo, hi, false);
        self.chroma.apply(u, cw, 128.0, 128.0, true);
        self.chroma.apply(v, cw, 128.0, 128.0, true);
    }
}

/// Convert a 4:2:0 frame to RGBA for previews.
fn yuv_to_rgba(f: &[u8], w: usize, h: usize, full_range: bool, bt709: bool) -> RgbaImage {
    if f.len() < w * h {
        return RgbaImage::new(w as u32, h as u32);
    }
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let (yp, rest) = f.split_at(w * h);
    let (up, vp) = rest.split_at(cw * ch);
    let (kr, kb) = if bt709 {
        (0.2126, 0.0722)
    } else {
        (0.299, 0.114)
    };
    let kg = 1.0 - kr - kb;
    let (ys, cs) = if full_range {
        (1.0, 1.0)
    } else {
        (255.0 / 219.0, 255.0 / 224.0)
    };
    let y0 = if full_range { 0.0 } else { 16.0 };
    RgbaImage::from_fn(w as u32, h as u32, |x, y| {
        let (x, y) = (x as usize, y as usize);
        let l = (yp[y * w + x] as f32 - y0) * ys;
        let c = (y / 2) * cw + x / 2;
        let cb = (up[c] as f32 - 128.0) * cs;
        let cr = (vp[c] as f32 - 128.0) * cs;
        let r = l + 2.0 * (1.0 - kr) * cr;
        let b = l + 2.0 * (1.0 - kb) * cb;
        let g = (l - kr * r - kb * b) / kg;
        let px = |v: f32| v.round().clamp(0.0, 255.0) as u8;
        Rgba([px(r), px(g), px(b), 255])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ffmpeg_stream_list() {
        let text = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'a.mp4':\n  Duration: 00:00:15.09, start: 0.000000, bitrate: 3676 kb/s\n  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709, progressive), 1080x1920, 3540 kb/s, 30 fps, 30 tbr, 90k tbn (default)\n  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 44100 Hz, stereo, fltp, 128 kb/s (default)\n";
        let i = parse_info(text).unwrap();
        assert!((i.duration - 15.09).abs() < 1e-6);
        assert!(i.bt709);
        assert_eq!(i.audio.as_deref(), Some("aac"));
        assert!(parse_info("Input #0, png_pipe\n  Duration: N/A\n").is_none());
    }

    #[test]
    fn output_keeps_mov_else_mp4() {
        assert_eq!(output_extension(Path::new("a.MOV")), "mov");
        assert_eq!(output_extension(Path::new("a.webm")), "mp4");
        assert!(is_video(Path::new("x/y.Mp4")));
        assert!(!is_video(Path::new("x/y.gif")));
    }
}
