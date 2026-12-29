//! Fixtures are 320x320 bottom-right crops of real Gemini images, so the logo
//! keeps the same offset from the right and bottom edges as in the full image.
//! `flow*` come from 2720x1530 Nano Banana images saved from Google Flow.

use gwr_engine::animation::process_gif;
use gwr_engine::{DEFAULT_THRESHOLD, Variant, detect, process};
use image::imageops::FilterType;
use image::{DynamicImage, Rgba, RgbaImage};

fn fixture(name: &str) -> DynamicImage {
    let p = format!("{}/tests/fixtures/{name}.png", env!("CARGO_MANIFEST_DIR"));
    image::open(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

fn check(name: &str, expected: Variant) {
    let img = fixture(name);
    let out = process(&img, DEFAULT_THRESHOLD);
    let d = out
        .detection
        .unwrap_or_else(|| panic!("{name}: not detected ({:?})", out.best));
    assert_eq!(d.variant, expected, "{name}");
    // After removal nothing should be detected any more.
    let again = detect(&out.image.to_rgba8()).unwrap();
    assert!(
        again.score < DEFAULT_THRESHOLD,
        "{name}: still detected after removal ({again:?})"
    );
}

#[test]
fn removes_original_download_logo() {
    for i in 1..=7 {
        check(&format!("sample{i}"), Variant::Original);
    }
    check("black_original", Variant::Original);
}

#[test]
fn removes_preview_copy_logo() {
    check("black_preview_copy", Variant::PreviewCopy);
}

#[test]
fn removes_flow_logo() {
    check("flow1", Variant::Flow);
    check("flow2", Variant::Flow);
}

#[test]
fn finds_logo_in_resized_image() {
    // Put the Flow crop in the corner of a bigger canvas and halve it, as if
    // the image had been exported at a lower resolution.
    for name in ["flow1", "flow2", "sample1"] {
        let crop = fixture(name).to_rgba8();
        let mut big = RgbaImage::from_pixel(640, 640, Rgba([110, 120, 90, 255]));
        image::imageops::replace(&mut big, &crop, 320, 320);
        let small = image::imageops::resize(&big, 320, 320, FilterType::Triangle);
        let out = process(&DynamicImage::ImageRgba8(small), DEFAULT_THRESHOLD);
        let d = out
            .detection
            .unwrap_or_else(|| panic!("{name}: not found at half size ({:?})", out.best));
        let full = fixture(name).to_rgba8();
        let expected = detect(&full).unwrap().size / 2;
        assert!(
            d.size.abs_diff(expected) <= 2,
            "{name}: size {} vs {expected}",
            d.size
        );
    }
}

#[test]
fn black_original_becomes_black() {
    let out = process(&fixture("black_original"), DEFAULT_THRESHOLD);
    let max = out
        .image
        .to_rgb8()
        .pixels()
        .flat_map(|p| p.0)
        .max()
        .unwrap();
    assert!(max <= 12, "brightest pixel after removal: {max}");
}

#[test]
fn leaves_images_without_logo_alone() {
    // Smooth gradient plus deterministic noise, no logo.
    let img = RgbaImage::from_fn(400, 300, |x, y| {
        let n = ((x * 7919 + y * 104_729) % 23) as u8;
        Rgba([(x / 2) as u8 + n, (y / 2) as u8 + n, 120 + n, 255])
    });
    let src = DynamicImage::ImageRgba8(img);
    let out = process(&src, DEFAULT_THRESHOLD);
    assert!(
        out.detection.is_none(),
        "false positive: {:?}",
        out.detection
    );
    assert_eq!(out.image.to_rgba8(), src.to_rgba8());
}

/// Cream paper with rows of black letter-like shapes (stems, bars and rings).
fn printed_page(seed: u32) -> RgbaImage {
    RgbaImage::from_fn(320, 320, |x, y| {
        let (cx, cy) = ((x + seed * 7) / 30, (y + seed * 5) / 50);
        let (lx, ly) = ((x + seed * 7) % 30, (y + seed * 5) % 50);
        let kind = (cx * 31 + cy * 17 + seed) % 4;
        let body = (3..27).contains(&lx) && (4..44).contains(&ly);
        let ink = body
            && match kind {
                0 => lx < 10 || (20..27).contains(&ly),
                1 => {
                    let r = (lx as f32 - 15.0).hypot((ly as f32 - 24.0) * 0.6);
                    (6.0..12.0).contains(&r)
                }
                2 => ly < 11 || (12..19).contains(&lx),
                _ => (lx + ly / 2) % 24 < 8,
            };
        let v = if ink { [4, 6, 5] } else { [246, 235, 220] };
        Rgba([v[0], v[1], v[2], 255])
    })
}

#[test]
fn removes_logo_printed_over_text() {
    let map = image::load_from_memory(include_bytes!("../../assets/gemini_alpha_96.png"))
        .unwrap()
        .into_luma16();
    for seed in 0..12 {
        let page = printed_page(seed);
        let mut marked = page.clone();
        for (x, y, a) in map.enumerate_pixels() {
            let a = a.0[0] as f32 / 65535.0;
            let p = marked.get_pixel_mut(160 + x, 160 + y);
            for c in 0..3 {
                p.0[c] = (p.0[c] as f32 * (1.0 - a) + 255.0 * a).round() as u8;
            }
        }
        let out = process(&DynamicImage::ImageRgba8(marked), DEFAULT_THRESHOLD);
        assert_eq!(out.detections.len(), 1, "{seed}: {:?}", out.detections);
        let d = out.detections[0];
        assert_eq!((d.variant, d.x, d.y), (Variant::Original, 160, 160));
        let worst = (out.image.to_rgba8().pixels().zip(page.pixels()))
            .flat_map(|(a, b)| (0..3).map(move |c| a.0[c].abs_diff(b.0[c])))
            .max()
            .unwrap();
        assert!(worst <= 12, "{seed}: off by {worst} ({d:?})");
    }
}

#[test]
fn leaves_text_without_logo_alone() {
    for seed in 0..12 {
        let page = DynamicImage::ImageRgba8(printed_page(seed));
        let out = process(&page, DEFAULT_THRESHOLD);
        assert!(out.detections.is_empty(), "{seed}: {:?}", out.detections);
    }
}

#[test]
fn keeps_rgb_and_rgba_formats() {
    let rgb = DynamicImage::ImageRgb8(fixture("sample1").to_rgb8());
    assert!(!process(&rgb, DEFAULT_THRESHOLD).image.color().has_alpha());
    assert!(
        process(&fixture("sample1"), DEFAULT_THRESHOLD)
            .image
            .color()
            .has_alpha()
    );
}

#[test]
fn small_images_do_not_panic() {
    let tiny = DynamicImage::ImageRgba8(RgbaImage::new(50, 50));
    assert!(process(&tiny, DEFAULT_THRESHOLD).detection.is_none());
}

fn gif_fixture(name: &str) -> Vec<u8> {
    let p = format!("{}/tests/fixtures/{name}.gif", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

fn gif_frames(bytes: &[u8]) -> Vec<RgbaImage> {
    use image::AnimationDecoder;
    let dec = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).unwrap();
    dec.into_frames()
        .map(|f| f.unwrap().into_buffer())
        .collect()
}

/// `gif_*` are 160x120 bottom-right crops (4 frames) of 640x360 Gemini GIFs.
#[test]
fn removes_logo_from_every_gif_frame() {
    for (name, logos) in [("gif_single", 1), ("gif_double", 2)] {
        let src = gif_fixture(name);
        let out = process_gif(&src, DEFAULT_THRESHOLD).unwrap();
        assert_eq!(out.detections.len(), logos, "{name}: {:?}", out.detections);
        assert!(out.detections.iter().all(|d| d.variant == Variant::Gif));
        let data = out.data.expect("cleaned gif");
        let (before, after) = (gif_frames(&src), gif_frames(&data));
        assert_eq!(before.len(), after.len(), "{name}: frame count");
        for (i, (b, a)) in before.iter().zip(&after).enumerate() {
            // Only the logo area changes.
            for (x, y, p) in a.enumerate_pixels() {
                let inside = out.detections.iter().any(|d| {
                    x + 1 >= d.x && y + 1 >= d.y && x <= d.x + d.size && y <= d.y + d.size
                });
                if !inside {
                    assert_eq!(p, b.get_pixel(x, y), "{name} frame {i} changed at {x},{y}");
                }
            }
            let again = detect(a).unwrap();
            assert!(
                again.score < DEFAULT_THRESHOLD,
                "{name} frame {i}: still detected ({again:?})"
            );
        }
    }
}

#[test]
fn gif_without_logo_is_left_alone() {
    let img = RgbaImage::from_fn(200, 150, |x, y| {
        Rgba([(x / 2) as u8, (y / 2) as u8, 90, 255])
    });
    let mut buf = Vec::new();
    image::codecs::gif::GifEncoder::new(&mut buf)
        .encode_frame(image::Frame::new(img))
        .unwrap();
    let out = process_gif(&buf, DEFAULT_THRESHOLD).unwrap();
    assert!(out.detections.is_empty() && out.data.is_none());
}

/// Logos stacked by editing an image again and again, a few pixels apart.
#[test]
fn removes_stacked_logos() {
    // Clean background: sample1 with its logo removed. Logo alpha: the logo
    // on black (pixel / 255).
    let base = process(&fixture("sample1"), DEFAULT_THRESHOLD)
        .image
        .to_rgb8();
    let logo = fixture("black_original").to_rgb8();
    let alpha = |x: u32, y: u32| logo.get_pixel(x, y).0[1] as f32 / 255.0;
    let cases: [&[(i32, i32)]; 4] = [
        &[(0, 0), (0, 0)],
        &[(0, 0), (2, 1)],
        &[(0, 0), (1, 0), (0, 1)],
        &[(0, 0), (3, 2), (-1, 2), (1, 1)],
    ];
    for offsets in cases {
        let mut img = base.clone();
        for &(ox, oy) in offsets {
            for y in 160..256u32 {
                for x in 160..256u32 {
                    let a = alpha(x, y);
                    let (tx, ty) = ((x as i32 + ox) as u32, (y as i32 + oy) as u32);
                    let p = img.get_pixel_mut(tx, ty);
                    for c in 0..3 {
                        p.0[c] = (a * 255.0 + (1.0 - a) * p.0[c] as f32).round() as u8;
                    }
                }
            }
        }
        let out = process(&DynamicImage::ImageRgb8(img), DEFAULT_THRESHOLD);
        assert_eq!(
            out.detections.len(),
            offsets.len(),
            "{offsets:?}: {:?}",
            out.detections
        );
        let clean = out.image.to_rgb8();
        let mut diff = 0.0;
        for y in 150..266u32 {
            for x in 150..266u32 {
                for c in 0..3 {
                    diff += (clean.get_pixel(x, y).0[c] as f32 - base.get_pixel(x, y).0[c] as f32)
                        .abs();
                }
            }
        }
        let mean = diff / (116.0 * 116.0 * 3.0);
        // Each layer quantizes to 8 bits again, and unblending four layers
        // (combined opacity 94%) magnifies that rounding.
        let limit = if offsets.len() >= 4 { 3.5 } else { 2.0 };
        assert!(mean < limit, "{offsets:?}: mean difference {mean:.2}");
    }
}
