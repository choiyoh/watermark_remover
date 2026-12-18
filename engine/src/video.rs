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

use crate::{Detection, Variant, alpha_box, fit_strength, remove_all};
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
    /// Opacity of each fixed logo, measured from the video where possible.
    layers: Vec<Layer>,
    /// Logos that come and go or drift (a watermark that was already in the
    /// image the video was made from). Found again in every frame.
    pub tracks: Vec<Track>,
    /// A frame from the middle of the video, before and after cleaning.
    pub frame_before: RgbaImage,
    pub frame_after: RgbaImage,
}

impl VideoAnalysis {
    /// Whether there is anything to remove.
    pub fn found(&self) -> bool {
        !self.detections.is_empty() || !self.tracks.is_empty()
    }

    /// The main logo for display: the fixed one, else a tracked one.
    pub fn main(&self) -> Option<Detection> {
        self.detections.first().copied().or_else(|| {
            self.tracks.first().map(|t| Detection {
                variant: Variant::Original,
                x: t.x as u32,
                y: t.y as u32,
                size: t.size,
                gain: 1.0,
                score: t.score,
            })
        })
    }
}

/// A logo's opacity over a square box.
#[derive(Clone)]
struct Layer {
    x: usize,
    y: usize,
    n: usize,
    a: Vec<f32>,
}

impl Layer {
    fn from_detection(d: &Detection) -> Self {
        Layer {
            x: d.x as usize,
            y: d.y as usize,
            n: d.size as usize,
            a: alpha_box(d),
        }
    }

    /// The logo of `d` blurred with a Gaussian of `sigma` px, as resampling
    /// and compression leave it in a video. The box grows by 3 px each way.
    fn soft(d: &Detection, sigma: f32) -> Self {
        if sigma <= 0.0 || d.x < SOFT_PAD as u32 || d.y < SOFT_PAD as u32 {
            return Self::from_detection(d);
        }
        let (a, n) = soft_alpha(d, sigma);
        Layer {
            x: d.x as usize - SOFT_PAD,
            y: d.y as usize - SOFT_PAD,
            n,
            a,
        }
    }
}

const SOFT_PAD: usize = 3;

/// `d`'s alpha box padded by [`SOFT_PAD`] and blurred; returns (values, side).
fn soft_alpha(d: &Detection, sigma: f32) -> (Vec<f32>, usize) {
    let size = d.size as usize;
    let n = size + 2 * SOFT_PAD;
    let t = alpha_box(d);
    let mut a = vec![0.0f32; n * n];
    for y in 0..size {
        for x in 0..size {
            a[(y + SOFT_PAD) * n + x + SOFT_PAD] = t[y * size + x];
        }
    }
    if sigma <= 0.0 {
        return (a, n);
    }
    let r = (sigma * 3.0).ceil() as i64;
    let k: Vec<f32> = (-r..=r)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let ks: f32 = k.iter().sum();
    let blur = |src: &[f32], horizontal: bool| -> Vec<f32> {
        let mut out = vec![0.0f32; n * n];
        for y in 0..n {
            for x in 0..n {
                let mut acc = 0.0;
                for (j, kv) in k.iter().enumerate() {
                    let o = j as i64 - r;
                    let (sx, sy) = if horizontal {
                        (x as i64 + o, y as i64)
                    } else {
                        (x as i64, y as i64 + o)
                    };
                    if sx >= 0 && sy >= 0 && (sx as usize) < n && (sy as usize) < n {
                        acc += kv * src[sy as usize * n + sx as usize];
                    }
                }
                out[y * n + x] = acc / ks;
            }
        }
        out
    };
    let a = blur(&blur(&a, true), false);
    (a, n)
}

/// Edge blur used when it cannot be measured (both videos seen: 0.5–0.6).
const DEFAULT_SIGMA: f32 = 0.5;

/// Blur widths tried when matching the logo's edge.
const SIGMAS: [f32; 10] = [0.0, 0.25, 0.4, 0.5, 0.6, 0.75, 1.0, 1.25, 1.5, 2.0];

/// A logo that is looked for again in every frame.
#[derive(Debug, Clone, Copy)]
pub struct Track {
    /// Typical top-left corner and box size.
    pub x: i64,
    pub y: i64,
    pub size: u32,
    /// How well the outline matched where it was found (cosine, 0..1).
    pub score: f32,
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
    let to_full = |v: u8| (v as f32 - lo) * 255.0 / (hi - lo);
    if let [d] = detections.as_mut_slice() {
        fit_gain(d, &quarters, w - qx, qx, qy, to_full);
    }
    // Resampling and compression soften the logo's edge in a video; match it.
    let layers: Vec<Layer> = detections
        .iter()
        .map(|d| {
            let sigma = edge_softness(&quarters, w - qx, qx, qy, d, &to_full);
            Layer::soft(d, sigma.unwrap_or(DEFAULT_SIGMA))
        })
        .collect();
    let tracks = find_tracks(&quarters, w - qx, qx, qy, &layers, &to_full);
    let sample = sample.unwrap_or_default();
    let frame_before = yuv_to_rgba(&sample, w, h, full_range, info.bt709);
    let mut analysis = VideoAnalysis {
        width: w as u32,
        height: h as u32,
        info,
        detections,
        best,
        layers,
        tracks,
        frame_after: frame_before.clone(),
        frame_before,
    };
    if analysis.found() {
        let mut f = sample;
        Cleaner::new(&analysis, w, h, full_range).clean(&mut f);
        analysis.frame_after = yuv_to_rgba(&f, w, h, full_range, analysis.info.bt709);
    }
    Ok(analysis)
}

/// Refit a detection's strength from the sampled frames.
///
/// The score used on images looks at the logo outline, which in a
/// compressed, resampled video is softer than the alpha map and pulls the
/// strength down. Here the solid middle of the logo is compared with the ring
/// just outside it, frame by frame: on flat backgrounds
/// `core = ring + a * (255 - ring)`; the median over frames is used.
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
    // Per-frame estimates (core - ring) / (255 - ring); their median is
    // robust to frames where something moves through the logo.
    let mut flat = Vec::new();
    let mut any = Vec::new();
    for q in quarters {
        let mean = |idx: &[usize]| {
            idx.iter().map(|&i| to_full(q[i]) as f64).sum::<f64>() / idx.len() as f64
        };
        let (c, r) = (mean(&core), mean(&ring));
        let sd = (ring
            .iter()
            .map(|&i| (to_full(q[i]) as f64 - r).powi(2))
            .sum::<f64>()
            / ring.len() as f64)
            .sqrt();
        let room = 255.0 - r;
        // Near-white backgrounds hide the logo.
        if room < 30.0 {
            continue;
        }
        let a = (c - r) / room;
        any.push(a);
        if sd <= 15.0 {
            flat.push(a);
        }
    }
    let pick = if flat.len() >= 5 { flat } else { any };
    if pick.len() < 5 {
        return;
    }
    let fitted = median(pick) as f32 / peak;
    d.gain = fitted.clamp(0.6, 1.4);
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Write a cleaned copy of `src` to `dst`. `progress` gets 0..=1.
pub fn clean_video(
    ff: &Path,
    src: &Path,
    dst: &Path,
    analysis: &VideoAnalysis,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    if !analysis.found() {
        bail!("no watermark to remove");
    }
    let mut dec = decoder(ff, src, None)?;
    let dec_err = drain_stderr(&mut dec);
    let mut y4m = Y4m::open(dec.stdout.take().context("ffmpeg output")?)?;
    let (w, h) = (y4m.w, y4m.h);
    let cleaner = Cleaner::new(analysis, w, h, y4m.full_range);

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
    fn new(ls: &[Layer], scale: usize, pw: usize, ph: usize) -> Self {
        let pad = 3;
        let x0 = ls.iter().map(|l| l.x).min().unwrap_or(0) / scale;
        let y0 = ls.iter().map(|l| l.y).min().unwrap_or(0) / scale;
        let x1 = ls.iter().map(|l| l.x + l.n).max().unwrap_or(0);
        let y1 = ls.iter().map(|l| l.y + l.n).max().unwrap_or(0);
        let x0 = x0.saturating_sub(pad);
        let y0 = y0.saturating_sub(pad);
        let x1 = (x1.div_ceil(scale) + pad).min(pw);
        let y1 = (y1.div_ceil(scale) + pad).min(ph);
        let (w, h) = (x1 - x0, y1 - y0);
        let mut alpha = vec![Vec::new(); w * h];
        let mut total = vec![0.0f32; w * h];
        for l in ls {
            // This layer's opacity on the plane's grid (box average for chroma).
            let (a, n) = (&l.a, l.n);
            let mut layer = vec![0.0f32; w * h];
            let mut count = vec![0u8; w * h];
            for y in 0..n {
                for x in 0..n {
                    let (px, py) = ((l.x + x) / scale, (l.y + y) / scale);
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
                // Forward differences: the pixel itself, the next ones and
                // one more pixel around them.
                for dy in -1i64..=2 {
                    for dx in -1i64..=2 {
                        let (qx, qy) = (x as i64 + dx, y as i64 + dy);
                        if qx >= 0 && qy >= 0 && (qx as usize) < w && (qy as usize) < h {
                            edge[qy as usize * w + qx as usize] = true;
                        }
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
        // Outline pixels: the unblended outline keeps a thin ring from
        // compression and resampling, so the band is filled smoothly from
        // the clean pixels on both sides (Laplace fill, Gauss-Seidel).
        let mut out = v.clone();
        {
            for _ in 0..40 {
                for y in 1..h.saturating_sub(1) {
                    for x in 1..w.saturating_sub(1) {
                        let i = y * w + x;
                        if self.edge[i] {
                            out[i] = 0.25 * (out[i - 1] + out[i + 1] + out[i - w] + out[i + w]);
                        }
                    }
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
    /// Fixed logos: (luma, chroma) fixes, built once.
    fixed: Option<(PlaneFix, PlaneFix)>,
    tracks: Vec<Track>,
}

impl Cleaner {
    fn new(a: &VideoAnalysis, w: usize, h: usize, full_range: bool) -> Self {
        let fixed = (!a.layers.is_empty()).then(|| {
            let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
            (
                PlaneFix::new(&a.layers, 1, w, h),
                PlaneFix::new(&a.layers, 2, cw, ch),
            )
        });
        Cleaner {
            w,
            h,
            full_range,
            fixed,
            tracks: a.tracks.clone(),
        }
    }

    fn clean(&self, frame: &mut [u8]) {
        let (w, h) = (self.w, self.h);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let (lo, hi) = luma_range(self.full_range);
        // Tracked logos are found on the frame as it comes in.
        let moving: Vec<Layer> = self
            .tracks
            .iter()
            .filter_map(|t| locate_track(&frame[..w * h], w, h, t, lo, hi))
            .collect();
        let (y, rest) = frame.split_at_mut(w * h);
        let (u, v) = rest.split_at_mut(cw * ch);
        let mut fixes: Vec<(PlaneFix, PlaneFix)> = Vec::new();
        for l in moving {
            let ls = [l];
            fixes.push((PlaneFix::new(&ls, 1, w, h), PlaneFix::new(&ls, 2, cw, ch)));
        }
        for (luma, chroma) in self.fixed.iter().chain(fixes.iter()) {
            luma.apply(y, w, lo, hi, false);
            chroma.apply(u, cw, 128.0, 128.0, true);
            chroma.apply(v, cw, 128.0, 128.0, true);
        }
    }
}

/// Outline points: (x, y, d alpha/dx, d alpha/dy).
type Outline = Vec<(usize, usize, f32, f32)>;

/// The Gemini logo's outline at `n` px: (x, y, d alpha/dx, d alpha/dy),
/// normalized to unit length.
fn outline_at(n: u32) -> Outline {
    let a = alpha_box(&Detection {
        variant: Variant::Original,
        x: 0,
        y: 0,
        size: n,
        gain: 1.0,
        score: 0.0,
    });
    let n = n as usize;
    let mut pts = Vec::new();
    let mut norm = 0.0f32;
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let i = y * n + x;
            let (ax, ay) = (a[i + 1] - a[i], a[i + n] - a[i]);
            if ax != 0.0 || ay != 0.0 {
                pts.push((x, y, ax, ay));
                norm += ax * ax + ay * ay;
            }
        }
    }
    let k = 1.0 / norm.sqrt().max(1e-6);
    pts.into_iter()
        .map(|(x, y, ax, ay)| (x, y, ax * k, ay * k))
        .collect()
}

/// Forward-difference gradients of a `w` x `h` image.
fn gradients(f: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>) {
    let mut gx = vec![0.0f32; w * h];
    let mut gy = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if x + 1 < w {
                gx[i] = f[i + 1] - f[i];
            }
            if y + 1 < h {
                gy[i] = f[i + w] - f[i];
            }
        }
    }
    (gx, gy)
}

/// Cosine between the outline placed at (`ox`, `oy`) and the gradients
/// under it: about 1 where a white logo sits, near 0 on texture.
fn outline_cos(
    gx: &[f32],
    gy: &[f32],
    w: usize,
    pts: &[(usize, usize, f32, f32)],
    ox: usize,
    oy: usize,
) -> f32 {
    let (mut dot, mut power) = (0.0f32, 0.0f32);
    for &(x, y, ax, ay) in pts {
        let j = (oy + y) * w + ox + x;
        dot += ax * gx[j] + ay * gy[j];
        power += gx[j] * gx[j] + gy[j] * gy[j];
    }
    if power <= 0.0 {
        0.0
    } else {
        dot / power.sqrt()
    }
}

/// Outline match a sampled frame needs to count as showing a moving logo.
const TRACK_FIND_COS: f32 = 0.6;
/// Outline match and removal score a frame needs to have it removed.
const TRACK_COS: f32 = 0.55;
const TRACK_SCORE: f32 = 0.6;
/// How far (px) a tracked logo may drift from its usual place.
const TRACK_REACH: i64 = 14;

/// Look for logos that are not at a fixed place: in images turned into
/// videos, the image's own watermark is redrawn by the video model and comes
/// and goes or drifts. Searched on every sampled frame (bottom-right quarter,
/// with the fixed logos taken out) for the Gemini shape at 20 to 64 px with
/// equal right and bottom margins; a place found on two or more frames
/// becomes a track.
fn find_tracks(
    quarters: &[Vec<u8>],
    qw: usize,
    qx: usize,
    qy: usize,
    fixed: &[Layer],
    to_full: &impl Fn(u8) -> f32,
) -> Vec<Track> {
    let Some(first) = quarters.first() else {
        return Vec::new();
    };
    let qh = first.len() / qw.max(1);
    let outlines: Vec<(u32, Outline)> = (20..=64).step_by(2).map(|n| (n, outline_at(n))).collect();
    let overlaps_fixed = |x: usize, y: usize, n: usize| {
        fixed
            .iter()
            .any(|l| x < l.x + l.n + 4 && l.x < x + n + 4 && y < l.y + l.n + 4 && l.y < y + n + 4)
    };
    let mut found: Vec<(f32, u32, usize, usize)> = Vec::new();
    for q in quarters {
        let mut f: Vec<f32> = q.iter().map(|&v| to_full(v)).collect();
        // Take the fixed logos out first.
        for l in fixed {
            for y in 0..l.n {
                for x in 0..l.n {
                    let (fx, fy) = (l.x + x, l.y + y);
                    if fx < qx || fy < qy || fx - qx >= qw || fy - qy >= qh {
                        continue;
                    }
                    let a = l.a[y * l.n + x];
                    let i = (fy - qy) * qw + fx - qx;
                    f[i] = (f[i] - a * 255.0) / (1.0 - a);
                }
            }
        }
        let (gx, gy) = gradients(&f, qw, qh);
        let mut best = (f32::MIN, 0usize, 0usize, 0usize);
        for (k, (n, pts)) in outlines.iter().enumerate() {
            let n = *n as usize;
            let mut m = 8;
            while n + m + 1 < qw.min(qh) && m <= 360 {
                let (ox, oy) = (qw - m - n, qh - m - n);
                let c = outline_cos(&gx, &gy, qw, pts, ox, oy);
                if c > best.0 {
                    best = (c, k, ox, oy);
                }
                m += 2;
            }
        }
        // Refine size and position around the best diagonal match.
        let (_, k0, bx, by) = best;
        let mut fine = (f32::MIN, 0usize, 0usize, 0usize);
        let near = k0.saturating_sub(1)..(k0 + 2).min(outlines.len());
        for (k, (n, pts)) in outlines.iter().enumerate().take(near.end).skip(near.start) {
            let n = *n as usize;
            for dy in -3i64..=3 {
                for dx in -3i64..=3 {
                    let (ox, oy) = (bx as i64 + dx, by as i64 + dy);
                    if ox < 0 || oy < 0 || ox as usize + n >= qw || oy as usize + n >= qh {
                        continue;
                    }
                    let c = outline_cos(&gx, &gy, qw, pts, ox as usize, oy as usize);
                    if c > fine.0 {
                        fine = (c, k, ox as usize, oy as usize);
                    }
                }
            }
        }
        let (c, k, ox, oy) = fine;
        let n = outlines[k].0;
        if c >= TRACK_FIND_COS && !overlaps_fixed(qx + ox, qy + oy, n as usize) {
            found.push((c, n, qx + ox, qy + oy));
        }
    }
    // Group finds of the same logo; keep groups seen at least twice.
    let mut tracks: Vec<Track> = Vec::new();
    let mut left = found;
    while let Some(&(_, n0, x0, y0)) = left.first() {
        let (group, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(|&(_, n, x, y)| {
            n.abs_diff(n0) <= 4 && x.abs_diff(x0) <= 16 && y.abs_diff(y0) <= 16
        });
        left = rest;
        if group.len() >= 2 && tracks.len() < 2 {
            let mid = |mut v: Vec<f64>| median_mut(&mut v);
            tracks.push(Track {
                x: mid(group.iter().map(|g| g.2 as f64).collect()).round() as i64,
                y: mid(group.iter().map(|g| g.3 as f64).collect()).round() as i64,
                size: (mid(group.iter().map(|g| g.1 as f64).collect()) / 2.0).round() as u32 * 2,
                score: mid(group.iter().map(|g| g.0 as f64).collect()) as f32,
            });
        }
    }
    tracks
}

fn median_mut(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Find a tracked logo in one frame's luma and fit its strength. `None` when
/// it is not visible in this frame.
fn locate_track(y: &[u8], w: usize, h: usize, t: &Track, lo: f32, hi: f32) -> Option<Layer> {
    let n = t.size as i64;
    let r = TRACK_REACH;
    // Region around the usual place, with a pixel to spare for gradients.
    let rx = (t.x - r - 1).max(0);
    let ry = (t.y - r - 1).max(0);
    let rx1 = (t.x + n + r + 2).min(w as i64);
    let ry1 = (t.y + n + r + 2).min(h as i64);
    let (rw, rh) = ((rx1 - rx) as usize, (ry1 - ry) as usize);
    if rw <= n as usize + 1 || rh <= n as usize + 1 {
        return None;
    }
    let f: Vec<f32> = (0..rh)
        .flat_map(|j| (0..rw).map(move |i| (i, j)))
        .map(|(i, j)| {
            let v = y[(ry as usize + j) * w + rx as usize + i] as f32;
            (v - lo) * 255.0 / (hi - lo)
        })
        .collect();
    let (gx, gy) = gradients(&f, rw, rh);
    let pts = outline_at(t.size);
    let mut best = (f32::MIN, 0usize, 0usize);
    for oy in 0..rh - n as usize - 1 {
        for ox in 0..rw - n as usize - 1 {
            let c = outline_cos(&gx, &gy, rw, &pts, ox, oy);
            if c > best.0 {
                best = (c, ox, oy);
            }
        }
    }
    let (c, ox, oy) = best;
    if c < TRACK_COS {
        return None;
    }
    let img = RgbaImage::from_fn(rw as u32, rh as u32, |i, j| {
        let g = f[j as usize * rw + i as usize].round().clamp(0.0, 255.0) as u8;
        Rgba([g, g, g, 255])
    });
    let d = Detection {
        variant: Variant::Original,
        x: ox as u32,
        y: oy as u32,
        size: t.size,
        gain: 1.0,
        score: 0.0,
    };
    // The original logo's peak alpha is 0.5: allow 0.01 to 0.45.
    let mut fit = fit_strength(&img, &d, 0.02, 0.9);
    // On a flat background, the solid middle against the ring around it
    // gives the strength directly; the outline score underrates soft logos.
    if let Some(a) = core_vs_ring(&f, rw, &d) {
        fit.gain = (a / 0.5).clamp(0.02, 0.9);
    }
    if fit.score < TRACK_SCORE {
        return None;
    }
    Some(Layer::from_detection(&Detection {
        x: rx as u32 + ox as u32,
        y: ry as u32 + oy as u32,
        ..fit
    }))
}

/// Opacity of the logo `d` in the `w`-wide full-range image `f`, from the
/// solid middle of the logo against the ring just outside it. `None` when the
/// ring is not flat enough to tell.
fn core_vs_ring(f: &[f32], w: usize, d: &Detection) -> Option<f32> {
    const RING: i64 = 4;
    let h = f.len() / w;
    let n = d.size as i64;
    let a = alpha_box(&Detection { gain: 1.0, ..*d });
    let peak = a.iter().cloned().fold(0.0f32, f32::max);
    let at = |x: i64, y: i64| -> f32 {
        if x < 0 || y < 0 || x >= n || y >= n {
            0.0
        } else {
            a[(y * n + x) as usize]
        }
    };
    let (mut core, mut ring) = (Vec::new(), Vec::new());
    for y in -RING..n + RING {
        for x in -RING..n + RING {
            let (fx, fy) = (d.x as i64 + x, d.y as i64 + y);
            if fx < 0 || fy < 0 || fx as usize >= w || fy as usize >= h {
                continue;
            }
            let v = f[fy as usize * w + fx as usize];
            if at(x, y) >= 0.9 * peak {
                core.push(v);
            } else if at(x, y) == 0.0 {
                let near = (-RING..=RING)
                    .any(|dy| (-RING..=RING).any(|dx| at(x + dx, y + dy) > 0.02 * peak));
                let touching = (-1..=1).any(|dy| (-1..=1).any(|dx| at(x + dx, y + dy) > 0.0));
                if near && !touching {
                    ring.push(v);
                }
            }
        }
    }
    if core.len() < 8 || ring.len() < 16 {
        return None;
    }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    let (c, r) = (mean(&core), mean(&ring));
    let sd = (ring.iter().map(|v| (v - r).powi(2)).sum::<f32>() / ring.len() as f32).sqrt();
    let room = 255.0 - r;
    if sd > 8.0 || room < 30.0 {
        return None;
    }
    Some(((c - r) / room).max(0.0))
}

/// How soft the logo's edge is, judged by what removal leaves behind: for
/// each blur width in [`SIGMAS`], the sampled frames are unblended and the
/// gradient energy along the logo outline is summed; the width that leaves
/// the least outline wins. `None` when the logo is not inside the quarters.
fn edge_softness(
    quarters: &[Vec<u8>],
    qw: usize,
    qx: usize,
    qy: usize,
    d: &Detection,
    to_full: &impl Fn(u8) -> f32,
) -> Option<f32> {
    let qh = quarters.first()?.len() / qw.max(1);
    let lx = (d.x as usize).checked_sub(SOFT_PAD + 1)?.checked_sub(qx)?;
    let ly = (d.y as usize).checked_sub(SOFT_PAD + 1)?.checked_sub(qy)?;
    let (_, n) = soft_alpha(d, 0.0);
    let rn = n + 2;
    if lx + rn > qw || ly + rn > qh {
        return None;
    }
    // Outline band: where the sharp logo's opacity changes, widened by 2 px.
    let (sharp, _) = soft_alpha(d, 0.0);
    let peak = sharp.iter().cloned().fold(0.0f32, f32::max);
    let mut band = vec![false; rn * rn];
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let i = y * n + x;
            if (sharp[i + 1] - sharp[i]).abs() + (sharp[i + n] - sharp[i]).abs() > 0.1 * peak {
                for dy in 0..5 {
                    for dx in 0..5 {
                        let (bx, by) = (x + dx, y + dy);
                        if bx >= 1 && by >= 1 && bx - 1 < rn && by - 1 < rn {
                            band[(by - 1) * rn + bx - 1] = true;
                        }
                    }
                }
            }
        }
    }
    let mut best: Option<(f32, f32)> = None;
    for sigma in SIGMAS {
        let (a, _) = soft_alpha(d, sigma);
        // `a` covers rn - 2 = n pixels starting one pixel inside the region.
        let mut energy = 0.0f32;
        for q in quarters {
            let mut f = vec![0.0f32; rn * rn];
            for y in 0..rn {
                for x in 0..rn {
                    let mut v = to_full(q[(ly + y) * qw + lx + x]);
                    if x >= 1 && y >= 1 && x - 1 < n && y - 1 < n {
                        let al = a[(y - 1) * n + x - 1].min(0.99);
                        v = (v - al * 255.0) / (1.0 - al);
                    }
                    f[y * rn + x] = v;
                }
            }
            for y in 0..rn - 1 {
                for x in 0..rn - 1 {
                    let i = y * rn + x;
                    if band[i] {
                        let gx = f[i + 1] - f[i];
                        let gy = f[i + rn] - f[i];
                        // Cap so texture and motion do not dominate.
                        energy += (gx * gx + gy * gy).min(400.0);
                    }
                }
            }
        }
        if best.is_none_or(|b| energy < b.0) {
            best = Some((energy, sigma));
        }
    }
    best.map(|b| b.1)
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
