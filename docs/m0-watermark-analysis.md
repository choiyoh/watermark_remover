# M0: Gemini watermark analysis

Measured on 7 Gemini-generated PNG samples (2026-12-02).

## Samples

| Size (W x H) | Count |
| --- | --- |
| 2752 x 1536 | 3 |
| 1536 x 2752 | 1 |
| 2048 x 2048 | 1 |
| 2400 x 1792 | 1 |
| 1792 x 2400 | 1 |

All are RGBA PNGs with a fully opaque alpha channel.

## Findings

- Logo: white four-point sparkle, **96 x 96 px**, **64 px** from the right and bottom edges, in every sample.
- Blending: `out = a * 255 + (1 - a) * original`. Inside the shape a is about **0.50**; edges are anti-aliased down to 0.
- The alpha map is in `assets/gemini_alpha_96.png` (16-bit grayscale, value / 65535 = a).

## How the alpha map was estimated

For each sample, the background under the logo was estimated by harmonic (Laplace) interpolation from an 8 px ring around the 96 x 96 box. Per pixel, a = (W - B) / (255 - B) by least squares over RGB. The final map is the median of the three samples with the smoothest backgrounds. One sample with a dark diagonal object crossing the logo was excluded because interpolation failed there.

## Result

Reverse blending removes the logo cleanly on all 7 samples (see `docs/m0_before_after.png`, left before, right after). A very faint texture can remain on smooth backgrounds, caused by noise in the estimated map.

## Open items

- No sample smaller than 1024 px yet, so the small-logo variant (expected 48 x 48 px, 32 px margin) is unverified.
- A cleaner map needs 2 to 3 images with a pure black background (prompt Gemini for "solid black image").
- Detection (does the image actually have the logo, and where) is not implemented yet; the prototype assumes the fixed position.
