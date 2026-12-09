"""Build assets/flow_alpha_112.png, the alpha map of the Google Flow sparkle.

The Flow logo (Nano Banana images saved from Google Flow) is a fatter 4-point
star than the Gemini one. Its shape was fitted on two 2720x1530 Flow images:
per-pixel alpha estimated against an inpainted background, then a superellipse
|u/rx|^p + |v/ry|^p <= 1 with uniform opacity and a slight blur fitted to it.
In those images the star's center sits 255.4 px from the right edge and 255.1 px
from the bottom; this 112 px box sits 200 px from both edges.
"""

import numpy as np
from PIL import Image

N, SS = 112, 8
CX, CY = 56.625, 56.875  # star center inside the box
RX, RY, P = 51.375, 52.9375, 0.7125
ALPHA, SIGMA = 0.331875, 1.140625

g = (np.arange(N * SS) + 0.5) / SS
X, Y = np.meshgrid(g, g)
mask = (np.abs((X - CX) / RX) ** P + np.abs((Y - CY) / RY) ** P) <= 1
a = ALPHA * mask.reshape(N, SS, N, SS).mean((1, 3))

k = np.arange(-5, 6)
k = np.exp(-(k**2) / (2 * SIGMA**2))
k /= k.sum()
a = np.apply_along_axis(lambda v: np.convolve(v, k, "same"), 0, a)
a = np.apply_along_axis(lambda v: np.convolve(v, k, "same"), 1, a)

Image.fromarray(np.round(a * 65535).astype(np.uint16)).save("assets/flow_alpha_112.png")
print("peak alpha", a.max())
