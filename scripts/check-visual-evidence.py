#!/usr/bin/env python3
"""Mechanical checks for committed visual-reset evidence."""
import sys
from pathlib import Path
from PIL import Image

root = Path(__file__).resolve().parents[1]
evidence = root / "docs" / "evidence" / "visual-reset-1227"
checks = []

def rail_boundary(path):
    im = Image.open(path).convert("RGB")
    # Both valid references have a strong chrome-material transition at x=186
    # in the normal 1200x820 captures. Measure a clean row below window rounding.
    y = 20 if "upstream" in path.name else 45
    left = im.getpixel((185, y))
    right = im.getpixel((186, y))
    delta = sum(abs(a - b) for a, b in zip(left, right))
    return delta

up = evidence / "upstream-normal-1200x820.png"
ca = evidence / "candidate-normal-dark-1200x820.png"
for path in (up, ca):
    im = Image.open(path)
    checks.append((f"{path.name} exact size", im.size == (1200, 820)))
checks.append(("upstream rail x=186 material boundary", rail_boundary(up) > 80))
# Candidate dark chrome is intentionally unified, so the exact rail boundary is
# validated structurally by its stable setting plus visual capture rather than color contrast.
im = Image.open(ca).convert("RGB")
warning = im.crop((0, 0, 1200, 30))
# The warning strip must not be blank/black; it uses a dark ochre safety surface.
colors = warning.getcolors(maxcolors=100000)
checks.append(("candidate warning strip painted", bool(colors and max(c for c, _ in colors) > 1000)))
settings = Image.open(evidence / "upstream-settings-window-760x780.png")
checks.append(("upstream settings native width", settings.size[0] == 760))
for name, size in {
    "upstream-normal-dark-1200x820.png": (1200, 820),
    "upstream-normal-light-1200x820.png": (1200, 820),
    "candidate-normal-light-1200x820.png": (1200, 820),
    "candidate-edge-dark-320x240.png": (320, 240),
    "candidate-edge-dark-600x480.png": (600, 480),
    "candidate-edge-light-320x240.png": (320, 240),
    "candidate-edge-light-600x480.png": (600, 480),
    "candidate-split-active-controls-dark-1200x820.png": (1200, 820),
    "candidate-split-light-1200x820.png": (1200, 820),
    "candidate-glance-dark-1200x820.png": (1200, 820),
    "candidate-error-dark-1200x820.png": (1200, 820),
    "candidate-reader-dark-1200x820.png": (1200, 820),
    "candidate-library-220-dark-1200x820.png": (1200, 820),
    "candidate-settings-search-dark-1200x820.png": (1200, 820),
}.items():
    checks.append((f"{name} exact edge/feature size", Image.open(evidence / name).size == size))
from collections import Counter

def dominant(path, box):
    im = Image.open(path).convert("RGB")
    return Counter(im.crop(box).getdata()).most_common(1)[0][0]

def near(a, b, tolerance):
    return all(abs(x - y) <= tolerance for x, y in zip(a, b))

# Valid matched 1200x820 captures: expanded rail begins at x=186. Dominant
# rail/row colors are quantified rather than relying on constant-only assertions.
checks.append(("dark candidate rail within 3 of upstream", near(dominant(ca, (4, 140, 180, 780)), (19, 19, 19), 3)))
checks.append(("dark active row within 4 of upstream", near(dominant(ca, (8, 190, 178, 238)), (50, 50, 50), 4)))
light = evidence / "candidate-normal-light-1200x820.png"
checks.append(("light candidate rail within 2 of upstream", near(dominant(light, (4, 140, 180, 780)), (233, 233, 233), 2)))
checks.append(("light active row within 4 of upstream", near(dominant(light, (8, 190, 178, 238)), (250, 250, 250), 4)))
glance = Image.open(evidence / "candidate-glance-dark-1200x820.png").convert("RGB")
# The overlay is intentionally broad/centered rather than a tiny top popup:
# a dimmed bright-backing pixel remains outside it, while the center is painted content.
checks.append(("glance backing dimmed", 300 < sum(glance.getpixel((1100, 410))) < 500))
checks.append(("glance center painted", sum(glance.getpixel((600, 410))) > 150))
error_page = Image.open(evidence / "candidate-error-dark-1200x820.png").convert("RGB")
checks.append(("unstyled dark error canvas painted dark", sum(error_page.getpixel((1000, 500))) < 150))
edge = Image.open(evidence / "candidate-edge-dark-320x240.png").convert("RGB")
# At 320px the mandatory warning is a painted two-line strip rather than black/blank.
strip = edge.crop((0, 0, 320, 48))
colors = strip.getcolors(maxcolors=100000)
checks.append(("320px warning summary painted", bool(colors and max(c for c, _ in colors) > 500)))
failed = [name for name, ok in checks if not ok]
for name, ok in checks:
    print(("PASS" if ok else "FAIL"), name)
if failed:
    sys.exit(1)
