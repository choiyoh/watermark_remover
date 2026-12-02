# watermark_remover

Desktop app (Windows, macOS) that removes the visible Gemini sparkle watermark from images generated in the Gemini app. Batch upload, automatic detection, and clean removal. Planned stack: Tauri 2 + Rust.

Only the visible logo is removed. The invisible SynthID watermark is out of scope and left intact.

## Status

- M0 (watermark analysis): done, see [docs/m0-watermark-analysis.md](docs/m0-watermark-analysis.md)
- M1 (processing engine): Rust engine and `gwr` CLI in `engine/`
- M2 (desktop app): Tauri 2 + React app in `app/`

## Desktop app

Drag images or folders onto the window (or use 파일 추가). Each image is checked in the background; the list shows 제거됨 / 워터마크 없음 / 실패. Select one to compare before and after with a slider, or zoom into the logo area. 저장 writes `<name>_clean.<ext>` next to the original (or into a chosen folder) and never overwrites anything.

```sh
cd app
npm install
npx tauri dev      # run in development
npx tauri build    # build an installer for this OS
```

Linux needs `libwebkit2gtk-4.1-dev libsoup-3.0-dev librsvg2-dev`. Installers for Windows (.msi, .exe) and macOS (.dmg) are built by the `app` GitHub Actions workflow and attached to each run as artifacts. They are not signed with a paid certificate, so Windows SmartScreen and macOS Gatekeeper will warn on first launch. The macOS app is ad-hoc signed and universal (Apple Silicon and Intel). On first launch macOS says it cannot verify the developer: open System Settings > Privacy & Security and click Open Anyway. If an older build says the app is damaged, run `xattr -cr "/Applications/Gemini Watermark Cleaner.app"`.

## Try the engine (CLI)

```sh
cd engine
cargo run --release -- -o out/ image1.png image2.jpg
```

It detects the logo (original download: 96 px, 64 px margin; preview copy: 48 px, 96 px margin), removes it by reverse alpha blending, and writes `<name>_clean.<ext>`. Images without the logo are skipped.

## Python prototype

```sh
pip install pillow numpy
python prototype/remove_watermark.py image1.png image2.png
```

Each input gets a `<name>_clean.png` beside it. Originals are never overwritten.
