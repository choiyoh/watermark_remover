"""Build assets/gemini_alpha_24_gif.png, the logo in GIFs made by Gemini.

Gemini's animated GIFs (640x360) carry the regular Gemini sparkle shrunk to a
24 px box, 48 px from the right and bottom, at about 30% opacity. Fitted on the
average of all frames of a sample GIF: the 96 px alpha map, scaled and shifted
with sub-pixel precision, unblended against a background interpolated from the
box border (least squares). Result: scale 0.25, center (580.0, 300.0), gain
0.596 on the 96 px map.
"""

import numpy as np
from PIL import Image

A = np.array(Image.open("assets/gemini_alpha_96.png")).astype(np.float64) / 65535
N, C = 96, 47.5  # source map size and center
SCALE, GAIN, SIZE = 0.25, 0.595625, 24
CX = CY = 12.0  # center inside the 24 px box (box at 568, 288 in 640x360)
SS = 8


def bilinear(x, y):
    x = np.clip(x, 0, N - 1.001)
    y = np.clip(y, 0, N - 1.001)
    x0, y0 = np.floor(x).astype(int), np.floor(y).astype(int)
    fx, fy = x - x0, y - y0
    return (A[y0, x0] * (1 - fx) * (1 - fy) + A[y0, x0 + 1] * fx * (1 - fy)
            + A[y0 + 1, x0] * (1 - fx) * fy + A[y0 + 1, x0 + 1] * fx * fy)


ys, xs = np.mgrid[0:SIZE, 0:SIZE]
acc = np.zeros((SIZE, SIZE))
for oy in (np.arange(SS) + 0.5) / SS:
    for ox in (np.arange(SS) + 0.5) / SS:
        u = (xs + ox - CX) / SCALE + C
        v = (ys + oy - CY) / SCALE + C
        inside = (u >= 0) & (u < N - 1) & (v >= 0) & (v < N - 1)
        acc += np.where(inside, bilinear(u, v), 0)
a = acc / SS / SS * GAIN
Image.fromarray(np.round(a * 65535).astype(np.uint16)).save("assets/gemini_alpha_24_gif.png")
print("peak alpha", a.max())
