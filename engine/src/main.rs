//! `gwr` — batch command-line front end for the watermark engine.
//!
//! Usage: gwr [-o OUT_DIR] [--threshold T] FILE...
//! Videos (mp4, mov, webm, …) need an `ffmpeg` program on PATH or in `$GWR_FFMPEG`.
//! Writes `<name>_clean.<ext>` next to each input (or into OUT_DIR).

use anyhow::{Context, Result, bail};
use gwr_engine::animation::process_gif;
use gwr_engine::video::{analyze_video, clean_video, find_ffmpeg, is_video, output_extension};
use gwr_engine::{DEFAULT_THRESHOLD, Detection, process};
use image::ImageFormat;
use rayon::prelude::*;
use std::path::{Path, PathBuf};

fn output_path(src: &Path, out_dir: Option<&Path>) -> PathBuf {
    let stem = src.file_stem().unwrap_or_default().to_string_lossy();
    let ext = if is_video(src) {
        output_extension(src).to_string()
    } else {
        src.extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_else(|| "png".into())
    };
    let dir = out_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| src.parent().map(Path::to_path_buf).unwrap_or_default());
    dir.join(format!("{stem}_clean.{ext}"))
}

fn describe(ds: &[Detection]) -> String {
    ds.iter()
        .map(|d| {
            format!(
                "{} {}px at {},{} gain {:.2} score {:.2}",
                d.variant.name(),
                d.size,
                d.x,
                d.y,
                d.gain,
                d.score
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn run_one(src: &Path, out_dir: Option<&Path>, threshold: f32) -> Result<String> {
    let dst = output_path(src, out_dir);
    let is_gif = src
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gif"));
    let found = if is_video(src) {
        let ff = find_ffmpeg(&[]).context("videos need ffmpeg on PATH (or set GWR_FFMPEG)")?;
        let a = analyze_video(&ff, src, threshold)?;
        if !a.found() {
            Err(a.best)
        } else {
            clean_video(&ff, src, &dst, &a, &mut |_| {})?;
            let mut ds = a.detections.clone();
            ds.extend(
                a.tracks
                    .iter()
                    .filter(|_| a.detections.is_empty())
                    .filter_map(|_| a.main()),
            );
            if !a.tracks.is_empty() {
                eprintln!("{}: also tracking {:?}", src.display(), a.tracks);
            }
            Ok(ds)
        }
    } else if is_gif {
        let bytes = std::fs::read(src).with_context(|| format!("reading {}", src.display()))?;
        let out = process_gif(&bytes, threshold)?;
        match out.data {
            Some(data) => {
                std::fs::write(&dst, data)?;
                Ok(out.detections)
            }
            None => Err(out.best),
        }
    } else {
        let img = image::open(src).with_context(|| format!("reading {}", src.display()))?;
        let out = process(&img, threshold);
        if out.detections.is_empty() {
            Err(out.best)
        } else {
            match ImageFormat::from_path(&dst) {
                Ok(ImageFormat::Jpeg) => {
                    let mut f = std::fs::File::create(&dst)?;
                    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut f, 95);
                    out.image.to_rgb8().write_with_encoder(enc)?;
                }
                _ => out.image.save(&dst)?,
            }
            Ok(out.detections)
        }
    };
    Ok(match found {
        Ok(ds) => format!(
            "{} -> {}  [{}]",
            src.display(),
            dst.display(),
            describe(&ds)
        ),
        Err(best) => format!(
            "{}: no watermark (best score {:.2})",
            src.display(),
            best.map(|b| b.score).unwrap_or(0.0)
        ),
    })
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut out_dir: Option<PathBuf> = None;
    let mut threshold = DEFAULT_THRESHOLD;
    let mut files = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-o" | "--out-dir" => {
                out_dir = Some(args.next().context("-o needs a directory")?.into())
            }
            "--threshold" => {
                threshold = args.next().context("--threshold needs a value")?.parse()?
            }
            "-h" | "--help" => {
                println!("usage: gwr [-o OUT_DIR] [--threshold T] FILE...");
                return Ok(());
            }
            _ => files.push(PathBuf::from(a)),
        }
    }
    if files.is_empty() {
        bail!("no input files (try --help)");
    }
    if let Some(d) = &out_dir {
        std::fs::create_dir_all(d)?;
    }
    let results: Vec<_> = files
        .par_iter()
        .map(|f| run_one(f, out_dir.as_deref(), threshold))
        .collect();
    let mut failed = 0;
    for r in results {
        match r {
            Ok(line) => println!("{line}"),
            Err(e) => {
                failed += 1;
                eprintln!("error: {e:#}");
            }
        }
    }
    if failed > 0 {
        bail!("{failed} file(s) failed");
    }
    Ok(())
}
