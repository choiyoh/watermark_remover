//! `gwr` — batch command-line front end for the watermark engine.
//!
//! Usage: gwr [-o OUT_DIR] [--threshold T] FILE...
//! Writes `<name>_clean.<ext>` next to each input (or into OUT_DIR).

use anyhow::{Context, Result, bail};
use gwr_engine::{DEFAULT_THRESHOLD, process};
use image::ImageFormat;
use rayon::prelude::*;
use std::path::{Path, PathBuf};

fn output_path(src: &Path, out_dir: Option<&Path>) -> PathBuf {
    let stem = src.file_stem().unwrap_or_default().to_string_lossy();
    let ext = src
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_else(|| "png".into());
    let dir = out_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| src.parent().map(Path::to_path_buf).unwrap_or_default());
    dir.join(format!("{stem}_clean.{ext}"))
}

fn run_one(src: &Path, out_dir: Option<&Path>, threshold: f32) -> Result<String> {
    let img = image::open(src).with_context(|| format!("reading {}", src.display()))?;
    let out = process(&img, threshold);
    let Some(d) = out.detection else {
        let s = out.best.map(|b| b.score).unwrap_or(0.0);
        return Ok(format!(
            "{}: no watermark (best score {s:.2})",
            src.display()
        ));
    };
    let dst = output_path(src, out_dir);
    match ImageFormat::from_path(&dst) {
        Ok(ImageFormat::Jpeg) => {
            let mut f = std::fs::File::create(&dst)?;
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut f, 95);
            out.image.to_rgb8().write_with_encoder(enc)?;
        }
        _ => out.image.save(&dst)?,
    }
    Ok(format!(
        "{} -> {}  [{} at {},{} gain {:.2} score {:.2}]",
        src.display(),
        dst.display(),
        d.variant.name(),
        d.x,
        d.y,
        d.gain,
        d.score
    ))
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
