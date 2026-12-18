//! The ffmpeg program used for videos.
//!
//! It is not bundled: most people only clean images, and ffmpeg would make
//! the installer several times larger. The first time a video is added, the
//! app offers to download a static build (the `ffmpeg-static` project's GitHub
//! release, 20–30 MB) into its data folder. The download is checked against a
//! pinned SHA-256 before it is used. An ffmpeg already on the PATH is used as
//! is.

use flate2::read::GzDecoder;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager};

const RELEASE: &str = "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1";

/// (file name, SHA-256 of the .gz) for this platform.
fn asset() -> Option<(&'static str, &'static str)> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some((
            "ffmpeg-darwin-arm64.gz",
            "8923876afa8db5585022d7860ec7e589af192f441c56793971276d450ed3bbfa",
        ))
    } else if cfg!(target_os = "macos") {
        Some((
            "ffmpeg-darwin-x64.gz",
            "929b375c1182d956c51f7ac25e0b2b0411fb01f6f407aa15c9758efeb4242106",
        ))
    } else if cfg!(windows) {
        // x64 build; Windows on ARM runs it through emulation.
        Some((
            "ffmpeg-win32-x64.gz",
            "8883a3dffbd0a16cf4ef95206ea05283f78908dbfb118f73c83f4951dcc06d77",
        ))
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some((
            "ffmpeg-linux-x64.gz",
            "bfe8a8fc511530457b528c48d77b5737527b504a3797a9bc4866aeca69c2dffa",
        ))
    } else {
        None
    }
}

/// Where a downloaded ffmpeg lives.
pub fn dir(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("ffmpeg"))
}

/// The ffmpeg to use, if there is one.
pub fn find(app: &AppHandle) -> Option<PathBuf> {
    let dirs: Vec<PathBuf> = dir(app).into_iter().collect();
    gwr_engine::video::find_ffmpeg(&dirs)
}

#[derive(Serialize, Clone)]
struct Progress {
    received: u64,
    total: u64,
}

/// Download, verify and unpack ffmpeg. Emits `ffmpeg-progress`.
pub fn install(app: &AppHandle) -> Result<PathBuf, String> {
    let (name, sha) = asset().ok_or("ffmpeg_unsupported")?;
    let dir = dir(app).ok_or("ffmpeg_failed: no data folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("ffmpeg_failed: {e}"))?;

    let url = format!("{RELEASE}/{name}");
    let resp = ureq::get(&url)
        .call()
        .map_err(|e| format!("ffmpeg_download_failed: {e}"))?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0u64);
    let mut body = resp.into_body();
    let mut reader = body.as_reader();
    let mut data = Vec::with_capacity(total as usize);
    let mut chunk = vec![0u8; 1 << 16];
    let mut last = 0u64;
    loop {
        let n = reader
            .read(&mut chunk)
            .map_err(|e| format!("ffmpeg_download_failed: {e}"))?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..n]);
        let got = data.len() as u64;
        if got - last >= 256 * 1024 || got == total {
            last = got;
            let _ = app.emit(
                "ffmpeg-progress",
                Progress {
                    received: got,
                    total,
                },
            );
        }
    }
    let digest = Sha256::digest(&data);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    if hex != sha {
        return Err("ffmpeg_failed: checksum mismatch".into());
    }

    let exe = dir.join(if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    });
    let tmp = exe.with_extension("part");
    let mut out = Vec::new();
    GzDecoder::new(&data[..])
        .read_to_end(&mut out)
        .map_err(|e| format!("ffmpeg_failed: {e}"))?;
    std::fs::write(&tmp, out).map_err(|e| format!("ffmpeg_failed: {e}"))?;
    make_executable(&tmp)?;
    std::fs::rename(&tmp, &exe).map_err(|e| format!("ffmpeg_failed: {e}"))?;
    Ok(exe)
}

#[cfg(unix)]
fn make_executable(p: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("ffmpeg_failed: {e}"))
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> Result<(), String> {
    Ok(())
}
