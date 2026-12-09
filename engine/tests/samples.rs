//! Fixtures are 320x320 bottom-right crops of real Gemini images, so the logo
//! keeps the same offset from the right and bottom edges as in the full image.
//! `flow*` come from 2720x1530 Nano Banana images saved from Google Flow.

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
