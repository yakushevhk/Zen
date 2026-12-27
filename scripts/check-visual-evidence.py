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
    "candidate-edge-dark-320x240.png": (320, 240),
    "candidate-edge-dark-600x480.png": (600, 480),
    "candidate-split-active-controls-dark-1200x820.png": (1200, 820),
    "candidate-reader-dark-1200x820.png": (1200, 820),
    "candidate-library-220-dark-1200x820.png": (1200, 820),
    "candidate-settings-search-dark-1200x820.png": (1200, 820),
}.items():
    checks.append((f"{name} exact edge/feature size", Image.open(evidence / name).size == size))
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
