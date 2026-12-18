# Gemini Watermark Cleaner

**English** · [한국어](README.ko.md) · [日本語](README.ja.md) · [中文](README.zh-CN.md) · [Español](README.es.md)

A desktop app for Windows and macOS that removes the visible Gemini sparkle logo from images made in the Gemini app. Drop in many images at once; each one is checked automatically and the logo is removed cleanly.

![App screenshot](docs/m2_app_compare.png)

## Features

- **Batch processing**: drag in many images or whole folders at once (PNG, JPEG, WebP, GIF). Animated GIFs keep all frames, timing and colors; only the logo pixels change.
- **Automatic detection**: tells the original download (96 px logo) apart from a copy taken from the preview (48 px logo) and handles both. Nano Banana images saved from Google Flow (a differently shaped logo further from the corner) work too, and resized images are found by searching other logo sizes. Logos stamped more than once (it happens after regenerating or editing in Gemini again and again), even right on top of each other, are peeled off layer by layer. Images without the logo are left alone.
- **Clean removal**: the logo is a semi-transparent white overlay, so the app calculates the original pixels back instead of painting over them. The result is almost identical to the image before the logo was added.
- **Before/after check**: compare with a slider, or zoom into the logo area.
- **Videos** (MP4, MOV, WebM, MKV): the logo is found on frames averaged over the whole video and removed from every frame; the sound is kept. The cleaned video is saved as H.264 MP4 (MOV stays MOV). Videos made from an image that already had a watermark often show that older, smaller logo too, fading in and out and drifting; it is found again in every frame and removed where it shows. Videos need FFmpeg: the app offers to download it once (about 20–30 MB, checked against a fixed checksum) unless FFmpeg is already installed.
- **Safe saving**: saves `name_clean.ext` next to the original or into a folder you choose. Originals are never changed or overwritten.
- **Offline**: everything runs on your computer. Nothing is uploaded.
- **Five languages**: Korean, English, Japanese, Chinese and Spanish, following your system language. You can change it in the top-right menu.

Only the visible logo is removed. Google's invisible SynthID watermark is out of scope and stays in the image.

## Download

Get the latest installer from the **[Releases page](https://github.com/choiyoh/watermark_remover/releases/latest)**.

| OS | File |
| --- | --- |
| Windows (64-bit) | `GeminiWatermarkCleaner_<version>_windows_x64_setup.exe` (or `.msi`) |
| macOS (Apple Silicon and Intel) | `GeminiWatermarkCleaner_<version>_macos_universal.dmg` |

Builds of every change are also available under **Actions → app → Artifacts**.

## First launch

The app is not signed with a paid certificate, so the system warns you the first time.

- **Windows**: if SmartScreen appears, click **More info** → **Run anyway**.
- **macOS**: move the app to Applications and open it. If you are told the developer cannot be verified, go to **System Settings → Privacy & Security** and click **Open Anyway**.
  - If an older build says the app **is damaged**, run this in Terminal and open it again:
    ```sh
    xattr -cr "/Applications/Gemini Watermark Cleaner.app"
    ```

## How to use

1. Drag images or folders onto the window, or click **Add files**.
2. The list shows each image's status: **Removed**, **No watermark** or **Failed**.
3. Click an image to compare before and after. **Logo close-up** shows the logo area enlarged.
4. Choose where to save under **Save to** if needed (default: same folder as the original), then click **Save**.

## How it works

Gemini blends a white logo into the bottom-right corner: `result = α × 255 + (1 − α) × original`. The app knows the logo's transparency map (α), finds where the logo is, and computes `original = (result − α × 255) / (1 − α)`.

| Type | Logo size | Margin from right and bottom | Opacity |
| --- | --- | --- | --- |
| Original download | 96 × 96 px | 64 px | about 50% |
| Copy from preview | 48 × 48 px | 96 px | about 30% |
| Google Flow (Nano Banana, 2720 × 1530) | 112 × 112 px box, fatter star | 200 px | about 33% |
| Gemini GIF (640 × 360) | 24 × 24 px | 48 px | about 30% |
| Gemini video (1080 × 1920; other sizes scale with the short side) | 72 × 72 px | 144 px | about 30% |

If none of these fit (for example a resized image), the app also searches logo sizes from 40 to 200 px with equal right and bottom margins.

Details are in [docs/m0-watermark-analysis.md](docs/m0-watermark-analysis.md).

## Build from source

Requirements: [Rust](https://rustup.rs) (stable), Node.js 22. On Linux also `libwebkit2gtk-4.1-dev libsoup-3.0-dev librsvg2-dev`.

```sh
cd app
npm install
npx tauri dev      # run in development
npx tauri build    # build an installer for this OS
```

There is also a command-line tool that uses the same engine:

```sh
cd engine
cargo run --release -- -o out/ image1.png image2.jpg
```

## Project layout

| Path | Contents |
| --- | --- |
| `app/` | Desktop app (Tauri 2 + React). UI strings are in `app/src/i18n.ts` |
| `engine/` | Detection and removal engine (Rust) and the `gwr` CLI |
| `assets/` | Logo transparency maps |
| `docs/` | Watermark analysis and screenshots |
| `prototype/` | First Python prototype |

## Notes

- Use it only on images you made yourself, and follow Gemini's terms of service.
- If Gemini changes the logo's look or position, detection may stop working until the app is updated.
