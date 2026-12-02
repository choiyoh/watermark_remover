# watermark_remover

Desktop app (Windows, macOS) that removes the visible Gemini sparkle watermark from images generated in the Gemini app. Batch upload, automatic detection, and clean removal. Planned stack: Tauri 2 + Rust.

Only the visible logo is removed. The invisible SynthID watermark is out of scope and left intact.

## Status

- M0 (watermark analysis): done, see [docs/m0-watermark-analysis.md](docs/m0-watermark-analysis.md)
- M1 (processing engine): Python prototype in `prototype/`, Rust engine next

## Try the prototype

```sh
pip install pillow numpy
python prototype/remove_watermark.py image1.png image2.png
```

Each input gets a `<name>_clean.png` beside it. Originals are never overwritten.
