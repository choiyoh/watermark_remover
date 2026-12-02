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
- Detection (does the image actually have the logo, and where) is not implemented yet; the prototype assumes the fixed position.

## Update: pure black sample copied from the Gemini preview (1200 x 896, RGB PNG)

- Logo is **48 x 48 px**, but **96 px** from the right and bottom edges (not the 32 px guessed in the plan).
- Inside the shape the alpha is a flat **0.30**, not 0.50 as in the large samples.
- The shape matches the 96 px logo scaled down (correlation 0.998).
- Its own alpha map (`assets/gemini_alpha_48_black.png`) removes the logo exactly on this image (residual at most 3 of 255).

Conclusion: logo size, margin and strength are not fixed. The engine must find the position by template matching and fit the strength per image, instead of hard-coding 96 px / 64 px / 0.50. Confirmed: this sample was copied from the Gemini app's preview, not downloaded. So there are at least two variants: original download (96 px, 64 px margin, alpha 0.50) and preview copy (48 px, 96 px margin, alpha 0.30). Both should be supported.

## Update: pure black original download (2400 x 1792, RGBA PNG)

- Confirms the original-download variant: **96 x 96 px**, **64 px** margin, interior alpha **0.50**.
- `assets/gemini_alpha_96.png` is now taken directly from this image (alpha = pixel / 255 over a background of about 1/255). It differs from the earlier estimate by 0.004 on average.
- With the new map the faint texture that remained on smooth backgrounds is gone on all 7 samples (`docs/m0_before_after.png` regenerated).
