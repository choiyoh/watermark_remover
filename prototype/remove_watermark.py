"""Prototype: remove the visible Gemini sparkle watermark by reverse alpha blending.

Usage:
    python prototype/remove_watermark.py IN.png [IN2.png ...] [-o OUT_DIR]

Writes <name>_clean.png next to each input (or into OUT_DIR). Originals are never overwritten.
Only the visible logo is handled; SynthID (invisible) is out of scope.
"""
import argparse
from pathlib import Path

import numpy as np
from PIL import Image

ALPHA_PATH = Path(__file__).resolve().parent.parent / "assets" / "gemini_alpha_96.png"
LOGO_SIZE = 96   # measured on 7 samples, all larger than 1024px on both sides
MARGIN = 64      # distance from the right and bottom edges
LOGO_VALUE = 255.0
MAX_ALPHA = 0.99


def load_alpha() -> np.ndarray:
    a = np.asarray(Image.open(ALPHA_PATH)).astype(np.float64) / 65535.0
    return np.clip(a, 0.0, MAX_ALPHA)[..., None]


def remove(img: Image.Image, alpha: np.ndarray) -> Image.Image:
    has_alpha = img.mode in ("RGBA", "LA")
    rgb = np.asarray(img.convert("RGB")).astype(np.float64)
    h, w, _ = rgb.shape
    if h < MARGIN + LOGO_SIZE or w < MARGIN + LOGO_SIZE:
        raise ValueError(f"image too small: {w}x{h}")
    y, x = h - MARGIN - LOGO_SIZE, w - MARGIN - LOGO_SIZE
    patch = rgb[y:y + LOGO_SIZE, x:x + LOGO_SIZE]
    rgb[y:y + LOGO_SIZE, x:x + LOGO_SIZE] = np.clip(
        (patch - alpha * LOGO_VALUE) / (1.0 - alpha), 0, 255
    )
    out = Image.fromarray(np.round(rgb).astype(np.uint8), "RGB")
    if has_alpha:
        out.putalpha(img.getchannel("A"))
    return out


def main() -> None:
    p = argparse.ArgumentParser()
    p.add_argument("inputs", nargs="+", type=Path)
    p.add_argument("-o", "--out-dir", type=Path)
    args = p.parse_args()
    alpha = load_alpha()
    for src in args.inputs:
        out_dir = args.out_dir or src.parent
        out_dir.mkdir(parents=True, exist_ok=True)
        dst = out_dir / f"{src.stem}_clean.png"
        remove(Image.open(src), alpha).save(dst)
        print(f"{src} -> {dst}")


if __name__ == "__main__":
    main()
