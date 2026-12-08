# Draws the Riffo app icon: the riff.o end-repeat sign (same shape as
# theme::repeat_icon) in black on orange.
import sys
from PIL import Image, ImageDraw
out = sys.argv[1]
N = 1024; SS = 4; W = N * SS
img = Image.new("RGBA", (W, W), (0, 0, 0, 0))
d = ImageDraw.Draw(img)
# macOS icon grid: 824px tile centred in 1024, corner radius ~185.
m = 100 * SS
d.rounded_rectangle([m, m, W - m, W - m], radius=185 * SS, fill=(0xFF, 0x4F, 0x00, 255))
# The sign on a 52-unit-tall grid centred in the tile; bars are 52 units tall.
INK = (0x11, 0x11, 0x11, 255)
u = 824 * SS * 0.52 / 52  # bars fill about half the tile's height
c = W / 2
def bar(x0, w, r):
    d.rounded_rectangle([c + x0 * u, c - 26 * u, c + (x0 + w) * u, c + 26 * u], radius=r * u, fill=INK)
for dy in (-9, 9):
    x, y, r = c - 14 * u, c + dy * u, 5.5 * u
    d.ellipse([x - r, y - r, x + r, y + r], fill=INK)
bar(-3, 4.5, 1.5)
bar(8, 11, 2)
img.resize((N, N), Image.LANCZOS).save(out)
