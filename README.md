# watermark_remover

Desktop app (Windows, macOS) that removes the visible Gemini sparkle watermark from images generated in the Gemini app. Batch upload, automatic detection, and clean removal. Planned stack: Tauri 2 + Rust.

Only the visible logo is removed. The invisible SynthID watermark is out of scope and left intact.

## Status

- M0 (watermark analysis): done, see [docs/m0-watermark-analysis.md](docs/m0-watermark-analysis.md)
- M1 (processing engine): Rust engine and `gwr` CLI in `engine/`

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
