//! Tauri backend: batch detection/removal, previews and saving.
//!
//! Images are not kept in memory between calls. Each command re-reads the file
//! and re-runs the engine (a few tens of ms per image), so a batch of hundreds
//! of large images stays light. Videos take seconds to analyze, so their
//! analysis (a few small frames) is cached by path.

mod ffmpeg;

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use gwr_engine::animation::process_gif;
use gwr_engine::video::{VideoAnalysis, analyze_video, clean_video, is_video, output_extension};
use gwr_engine::{DEFAULT_THRESHOLD, Detection, Outcome, process};
use image::{DynamicImage, ImageFormat, imageops::FilterType};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use tauri::{AppHandle, Emitter, Manager};

const IMAGE_EXTS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];
const THUMB_SIZE: u32 = 160;
const PREVIEW_SIZE: u32 = 1600;
/// Extra pixels shown around the logo in the zoomed view.
const ZOOM_PAD: u32 = 40;

fn is_image(p: &Path) -> bool {
    p.extension()
        .map(|e| IMAGE_EXTS.contains(&e.to_string_lossy().to_lowercase().as_str()))
        .unwrap_or(false)
        || is_video(p)
}

fn is_our_output(p: &Path) -> bool {
    p.file_stem()
        .map(|s| s.to_string_lossy().ends_with("_clean"))
        .unwrap_or(false)
}

fn collect(p: &Path, out: &mut Vec<String>) {
    if p.is_dir() {
        if let Ok(rd) = std::fs::read_dir(p) {
            let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            entries.sort();
            for e in entries {
                collect(&e, out);
            }
        }
    } else if is_image(p) && !is_our_output(p) {
        out.push(p.to_string_lossy().into_owned());
    }
}

/// Expand dropped files and folders into a flat, sorted list of image files.
#[tauri::command]
fn expand_paths(paths: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for p in paths {
        collect(Path::new(&p), &mut out);
    }
    out
}

/// The device's preferred languages (BCP 47 tags), most preferred first.
/// Read from the OS directly because some WebViews (macOS WKWebView) report
/// en-US regardless of the system language.
#[tauri::command]
fn system_locales() -> Vec<String> {
    sys_locale::get_locales().collect()
}

/// Files passed on the command line (e.g. "Open with" on Windows).
#[tauri::command]
fn initial_paths() -> Vec<String> {
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| Path::new(a).exists())
        .collect();
    expand_paths(args)
}

#[derive(Deserialize)]
struct Job {
    id: u64,
    path: String,
}

#[derive(Serialize, Clone, Default)]
struct ItemUpdate {
    id: u64,
    /// "done" (logo removed), "clean" (no logo found) or "error".
    status: &'static str,
    variant: Option<&'static str>,
    score: Option<f32>,
    width: u32,
    height: u32,
    thumb: Option<String>,
    error: Option<String>,
}

fn encode(img: &DynamicImage, fmt: ImageFormat) -> Result<String, String> {
    let mut buf = Cursor::new(Vec::new());
    let img = if fmt == ImageFormat::Jpeg {
        DynamicImage::ImageRgb8(img.to_rgb8())
    } else {
        img.clone()
    };
    img.write_to(&mut buf, fmt).map_err(|e| e.to_string())?;
    let mime = if fmt == ImageFormat::Jpeg {
        "jpeg"
    } else {
        "png"
    };
    Ok(format!(
        "data:image/{mime};base64,{}",
        B64.encode(buf.into_inner())
    ))
}

/// One processed file. For a GIF, `before` and `out.image` show its first
/// frame and `gif` holds the cleaned file. For a video they show a frame from
/// its middle and `video` holds the analysis used to save it.
struct Loaded {
    before: DynamicImage,
    out: Outcome,
    gif: Option<Vec<u8>>,
    video: Option<Arc<VideoAnalysis>>,
}

/// A video's analysis and the file modification time it belongs to.
type CachedVideo = (Option<SystemTime>, Arc<VideoAnalysis>);

/// Video analyses by path, valid while the file's modification time matches.
#[derive(Default)]
struct VideoCache(Mutex<HashMap<String, CachedVideo>>);

fn mtime(path: &str) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn video_analysis(app: &AppHandle, path: &str) -> Result<Arc<VideoAnalysis>, String> {
    let cache = app.state::<VideoCache>();
    let stamp = mtime(path);
    if let Some((t, a)) = cache.0.lock().unwrap().get(path)
        && *t == stamp
    {
        return Ok(a.clone());
    }
    let ff = ffmpeg::find(app).ok_or("ffmpeg_missing")?;
    let a = Arc::new(
        analyze_video(&ff, Path::new(path), DEFAULT_THRESHOLD)
            .map_err(|e| format!("open_failed: {e:#}"))?,
    );
    cache
        .0
        .lock()
        .unwrap()
        .insert(path.to_string(), (stamp, a.clone()));
    Ok(a)
}

fn is_gif(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
}

fn load_and_process(app: &AppHandle, path: &str) -> Result<Loaded, String> {
    if is_video(Path::new(path)) {
        let a = video_analysis(app, path)?;
        return Ok(Loaded {
            before: DynamicImage::ImageRgba8(a.frame_before.clone()),
            out: Outcome {
                image: DynamicImage::ImageRgba8(a.frame_after.clone()),
                detection: a.detections.first().copied(),
                detections: a.detections.clone(),
                best: a.best,
            },
            gif: None,
            video: Some(a),
        });
    }
    if is_gif(path) {
        let bytes = std::fs::read(path).map_err(|e| format!("open_failed: {e}"))?;
        let g = process_gif(&bytes, DEFAULT_THRESHOLD).map_err(|e| format!("open_failed: {e}"))?;
        return Ok(Loaded {
            before: DynamicImage::ImageRgba8(g.first_before),
            out: Outcome {
                image: DynamicImage::ImageRgba8(g.first_after),
                detection: g.detections.first().copied(),
                detections: g.detections,
                best: g.best,
            },
            gif: g.data,
            video: None,
        });
    }
    let img = image::open(path).map_err(|e| format!("open_failed: {e}"))?;
    let out = process(&img, DEFAULT_THRESHOLD);
    Ok(Loaded {
        before: img,
        out,
        gif: None,
        video: None,
    })
}

fn analyze(app: &AppHandle, job: &Job) -> ItemUpdate {
    match load_and_process(app, &job.path) {
        Err(e) => ItemUpdate {
            id: job.id,
            status: "error",
            error: Some(e),
            ..Default::default()
        },
        Ok(Loaded {
            before: img, out, ..
        }) => {
            let thumb = out.image.thumbnail(THUMB_SIZE, THUMB_SIZE);
            ItemUpdate {
                id: job.id,
                status: if out.detection.is_some() {
                    "done"
                } else {
                    "clean"
                },
                variant: out.detection.map(|d| d.variant.name()),
                score: out.detection.or(out.best).map(|d| d.score),
                width: img.width(),
                height: img.height(),
                thumb: encode(&thumb, ImageFormat::Jpeg).ok(),
                error: None,
            }
        }
    }
}

/// Analyze and clean a batch in the background. Emits `item-update` per image
/// as soon as it is ready, then `batch-done`.
#[tauri::command]
async fn process_batch(app: AppHandle, jobs: Vec<Job>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        jobs.par_iter().for_each(|job| {
            let _ = app.emit("item-update", analyze(&app, job));
        });
        let _ = app.emit("batch-done", ());
    })
    .await
    .map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct Preview {
    before: String,
    after: String,
    /// Close-up of the logo area, before and after (PNG, full resolution).
    zoom_before: Option<String>,
    zoom_after: Option<String>,
}

fn zoom_crop(img: &DynamicImage, d: &Detection) -> DynamicImage {
    let x = d.x.saturating_sub(ZOOM_PAD);
    let y = d.y.saturating_sub(ZOOM_PAD);
    let w = (d.size + 2 * ZOOM_PAD).min(img.width() - x);
    let h = (d.size + 2 * ZOOM_PAD).min(img.height() - y);
    img.crop_imm(x, y, w, h)
}

#[tauri::command]
async fn get_preview(app: AppHandle, path: String) -> Result<Preview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Loaded {
            before: img, out, ..
        } = load_and_process(&app, &path)?;
        let small = |i: &DynamicImage| i.resize(PREVIEW_SIZE, PREVIEW_SIZE, FilterType::Triangle);
        let (zb, za) = match &out.detection {
            Some(d) => (
                Some(encode(&zoom_crop(&img, d), ImageFormat::Png)?),
                Some(encode(&zoom_crop(&out.image, d), ImageFormat::Png)?),
            ),
            None => (None, None),
        };
        Ok(Preview {
            before: encode(&small(&img), ImageFormat::Jpeg)?,
            after: encode(&small(&out.image), ImageFormat::Jpeg)?,
            zoom_before: zb,
            zoom_after: za,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// `<stem>_clean.<ext>` in `dir`, adding ` (2)`, ` (3)`… instead of overwriting.
fn output_path(src: &Path, dir: &Path) -> PathBuf {
    let stem = src.file_stem().unwrap_or_default().to_string_lossy();
    let ext = if is_video(src) {
        output_extension(src).to_string()
    } else {
        src.extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_else(|| "png".into())
    };
    let mut p = dir.join(format!("{stem}_clean.{ext}"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{stem}_clean ({n}).{ext}"));
        n += 1;
    }
    p
}

fn save_err(e: impl std::fmt::Display) -> String {
    format!("save_failed: {e}")
}

#[derive(Serialize, Clone)]
struct SaveProgress {
    id: u64,
    progress: f32,
}

fn save_one(app: &AppHandle, id: u64, path: &str, out_dir: Option<&str>) -> Result<String, String> {
    let src = Path::new(path);
    let Loaded {
        out, gif, video, ..
    } = load_and_process(app, path)?;
    if out.detection.is_none() {
        return Err("no_watermark".into());
    }
    let dir = match out_dir {
        Some(d) => PathBuf::from(d),
        None => src.parent().map(Path::to_path_buf).unwrap_or_default(),
    };
    let dst = output_path(src, &dir);
    if let Some(data) = gif {
        std::fs::write(&dst, data).map_err(save_err)?;
        return Ok(dst.to_string_lossy().into_owned());
    }
    if let Some(a) = video {
        let ff = ffmpeg::find(app).ok_or("ffmpeg_missing")?;
        let mut last = -1.0f32;
        clean_video(&ff, src, &dst, &a, &mut |p| {
            if p - last >= 0.01 || p >= 1.0 {
                last = p;
                let _ = app.emit("save-progress", SaveProgress { id, progress: p });
            }
        })
        .map_err(|e| save_err(format!("{e:#}")))?;
        return Ok(dst.to_string_lossy().into_owned());
    }
    match ImageFormat::from_path(&dst) {
        Ok(ImageFormat::Jpeg) => {
            let f = std::fs::File::create(&dst).map_err(save_err)?;
            let mut w = std::io::BufWriter::new(f);
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, 95);
            out.image
                .to_rgb8()
                .write_with_encoder(enc)
                .map_err(save_err)?;
        }
        _ => out.image.save(&dst).map_err(save_err)?,
    }
    Ok(dst.to_string_lossy().into_owned())
}

#[derive(Serialize, Clone)]
struct SaveResult {
    id: u64,
    saved: Option<String>,
    error: Option<String>,
}

/// Save cleaned copies. `out_dir = None` saves next to each original.
/// Originals are never overwritten. Emits `save-update` per file.
#[tauri::command]
async fn save_batch(app: AppHandle, jobs: Vec<Job>, out_dir: Option<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        jobs.par_iter().for_each(|job| {
            let r = save_one(&app, job.id, &job.path, out_dir.as_deref());
            let _ = app.emit(
                "save-update",
                SaveResult {
                    id: job.id,
                    saved: r.as_ref().ok().cloned(),
                    error: r.err(),
                },
            );
        });
    })
    .await
    .map_err(|e| e.to_string())
}

/// Whether videos can be processed (an ffmpeg was found).
#[tauri::command]
fn ffmpeg_ready(app: AppHandle) -> bool {
    ffmpeg::find(&app).is_some()
}

/// Download ffmpeg for videos. Emits `ffmpeg-progress`.
#[tauri::command]
async fn install_ffmpeg(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || ffmpeg::install(&app).map(|_| ()))
        .await
        .map_err(|e| e.to_string())?
}

pub fn run() {
    tauri::Builder::default()
        .manage(VideoCache::default())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            expand_paths,
            initial_paths,
            system_locales,
            process_batch,
            get_preview,
            save_batch,
            ffmpeg_ready,
            install_ffmpeg
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_path_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("gwr-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("a.png");
        assert_eq!(output_path(&src, &dir), dir.join("a_clean.png"));
        std::fs::write(dir.join("a_clean.png"), b"x").unwrap();
        assert_eq!(output_path(&src, &dir), dir.join("a_clean (2).png"));
        assert_eq!(
            output_path(&dir.join("v.webm"), &dir),
            dir.join("v_clean.mp4")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn expand_skips_outputs_and_non_images() {
        let dir = std::env::temp_dir().join(format!("gwr-exp-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for f in [
            "b.png",
            "a.JPG",
            "a_clean.png",
            "notes.txt",
            "sub/c.webp",
            "v.MP4",
            "v_clean.mp4",
        ] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let got = expand_paths(vec![dir.to_string_lossy().into_owned()]);
        let names: Vec<_> = got
            .iter()
            .map(|p| {
                Path::new(p)
                    .strip_prefix(&dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(names, ["a.JPG", "b.png", "sub/c.webp", "v.MP4"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
