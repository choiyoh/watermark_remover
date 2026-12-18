//! Round trip through ffmpeg: a synthetic video gets the logo blended in the
//! way Gemini videos have it, and must come back without it.
//! Skipped when no ffmpeg is installed.

use gwr_engine::video::{analyze_video, clean_video, find_ffmpeg};
use gwr_engine::{DEFAULT_THRESHOLD, Detection, Variant, alpha_box};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const W: usize = 540;
const H: usize = 960;
const FRAMES: usize = 45;

/// Smooth moving shading, so every frame differs but has no sharp texture.
fn background(t: usize, x: usize, y: usize) -> f32 {
    let (fx, fy, ft) = (x as f32, y as f32, t as f32);
    90.0 + 60.0 * ((fx / 70.0 + ft / 9.0).sin() * (fy / 110.0 - ft / 13.0).cos())
}

fn luma_frames(ff: &Path, path: &Path) -> Vec<Vec<u8>> {
    let out = Command::new(ff)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-pix_fmt", "gray", "-f", "rawvideo", "-"])
        .stderr(Stdio::null())
        .output()
        .unwrap();
    out.stdout.chunks(W * H).map(<[u8]>::to_vec).collect()
}

#[test]
fn removes_logo_from_video() {
    let Some(ff) = find_ffmpeg(&[]) else {
        eprintln!("ffmpeg not found, skipping");
        return;
    };
    let dir = std::env::temp_dir().join(format!("gwr-video-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (clean_src, marked, out) = (
        dir.join("clean.mp4"),
        dir.join("marked.mp4"),
        dir.join("out.mp4"),
    );

    // Half of the measured 1080x1920 placement: 36 px logo, 72 px margin.
    let logo = Detection {
        variant: Variant::Video,
        x: (W - 72 - 36) as u32,
        y: (H - 72 - 36) as u32,
        size: 36,
        gain: 1.0,
        score: 1.0,
    };
    let a = alpha_box(&logo);
    // A second, smaller logo that appears in some frames only and drifts, as
    // when the image the video was made from already had a watermark.
    let echo = |t: usize| -> Option<Detection> {
        (15..36).contains(&t).then(|| Detection {
            variant: Variant::Original,
            x: (W - 30 - 24) as u32 - (t as u32 - 15) / 7,
            y: (H - 30 - 24) as u32 - (t as u32 - 15) / 7,
            size: 24,
            gain: 0.5,
            score: 1.0,
        })
    };
    for (path, with_logo) in [(&clean_src, false), (&marked, true)] {
        let mut enc = Command::new(&ff)
            .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "gray"])
            .args(["-s", &format!("{W}x{H}"), "-r", "30", "-i", "-"])
            .args(["-c:v", "libx264", "-crf", "12", "-pix_fmt", "yuv420p"])
            .arg(path)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = enc.stdin.take().unwrap();
        for t in 0..FRAMES {
            let mut f = vec![0u8; W * H];
            for y in 0..H {
                for x in 0..W {
                    let mut v = background(t, x, y);
                    let (lx, ly) = (x as i64 - logo.x as i64, y as i64 - logo.y as i64);
                    if with_logo && lx >= 0 && ly >= 0 && lx < 36 && ly < 36 {
                        let k = a[(ly * 36 + lx) as usize];
                        v = v + k * (255.0 - v);
                    }
                    if let Some(e) = echo(t).filter(|_| with_logo) {
                        let (ex, ey) = (x as i64 - e.x as i64, y as i64 - e.y as i64);
                        if ex >= 0 && ey >= 0 && ex < 24 && ey < 24 {
                            let k = alpha_box(&e)[(ey * 24 + ex) as usize];
                            v = v + k * (255.0 - v);
                        }
                    }
                    f[y * W + x] = v.round() as u8;
                }
            }
            stdin.write_all(&f).unwrap();
        }
        drop(stdin);
        assert!(enc.wait().unwrap().success());
    }

    let analysis = analyze_video(&ff, &marked, DEFAULT_THRESHOLD).unwrap();
    let d = analysis.detections.first().expect("logo not found");
    assert!(
        d.x.abs_diff(logo.x) <= 1 && d.y.abs_diff(logo.y) <= 1,
        "{d:?}"
    );
    assert!(d.size.abs_diff(36) <= 1, "{d:?}");
    assert_eq!(analysis.tracks.len(), 1, "{:?}", analysis.tracks);
    clean_video(&ff, &marked, &out, &analysis, &mut |_| {}).unwrap();

    // Inside the logo box, the cleaned video must be close to the logo-free one.
    let (want, got, before) = (
        luma_frames(&ff, &clean_src),
        luma_frames(&ff, &out),
        luma_frames(&ff, &marked),
    );
    assert_eq!(want.len(), got.len());
    let err_in =
        |frames: &[Vec<u8>], bx: usize, by: usize, n: usize, ts: std::ops::Range<usize>| {
            let (mut sum, mut cnt) = (0.0f64, 0.0f64);
            for t in ts {
                let (f, g) = (&frames[t], &want[t]);
                for y in by..by + n {
                    for x in bx..bx + n {
                        sum += (f[y * W + x] as f64 - g[y * W + x] as f64).abs();
                        cnt += 1.0;
                    }
                }
            }
            sum / cnt
        };
    let (ex, ey) = (W - 30 - 24 - 3, H - 30 - 24 - 3);
    let (s_before, s_after) = (
        err_in(&before, ex, ey, 27, 15..36),
        err_in(&got, ex, ey, 27, 15..36),
    );
    eprintln!("mean error in the moving logo box: {s_before:.2} -> {s_after:.2}");
    assert!(
        s_after < s_before / 3.0,
        "moving logo: {s_before:.2} -> {s_after:.2}"
    );
    let err = |frames: &[Vec<u8>]| {
        let (mut sum, mut n) = (0.0f64, 0.0f64);
        for (f, g) in frames.iter().zip(&want) {
            for y in logo.y as usize..(logo.y + 36) as usize {
                for x in logo.x as usize..(logo.x + 36) as usize {
                    sum += (f[y * W + x] as f64 - g[y * W + x] as f64).abs();
                    n += 1.0;
                }
            }
        }
        sum / n
    };
    let (e_before, e_after) = (err(&before), err(&got));
    eprintln!("mean error in the logo box: {e_before:.2} -> {e_after:.2}");
    assert!(
        e_after < 1.5 && e_after < e_before / 5.0,
        "error {e_before:.2} -> {e_after:.2}"
    );

    // A video without the logo is left alone.
    let none = analyze_video(&ff, &clean_src, DEFAULT_THRESHOLD).unwrap();
    assert!(!none.found(), "{:?} {:?}", none.detections, none.tracks);
    std::fs::remove_dir_all(&dir).unwrap();
}
