#!/usr/bin/env python3
"""Generates examples/assets/tileset.png: a 16px pixel-art tile atlas (8 x 6 tiles).

Layout (atlas coordinates):
  (0..3, 0..3)  "grass" terrain, 16 tiles for side matching
  (4..7, 0..3)  "stone" terrain, 16 tiles for side matching
  (0, 4) one-way wooden plank   (1, 4) spikes   (2, 4) bush   (3, 4) flowers
  (4, 4) crate                  (5, 4) torch    (6, 4) sign   (7, 4) gem
  (0..3, 5) animated torch: 4 frames of a flickering flame
  (4..7, 5) animated lava: 4 frames of rolling waves and bubbles

Terrain tile for a neighbour mask m (N=1, E=2, S=4, W=8; a bit is set when the
neighbour has the same terrain) sits at origin + (m % 4, m // 4).

Run: python3 tools/gen_tileset.py   (needs Pillow)
"""
from pathlib import Path
from PIL import Image

T = 16
img = Image.new("RGBA", (8 * T, 6 * T), (0, 0, 0, 0))
px = img.load()

def put(tx, ty, x, y, c):
    px[tx * T + x, ty * T + y] = c

def noise(x, y, s):
    return ((x * 73856093) ^ (y * 19349663) ^ (s * 83492791)) & 0xFF

GRASS_TOP = [(120, 200, 80, 255), (90, 170, 60, 255), (60, 130, 50, 255)]
DIRT = [(150, 100, 60, 255), (135, 88, 52, 255), (165, 112, 68, 255)]
DIRT_EDGE = (95, 60, 36, 255)
STONE = [(130, 136, 150, 255), (118, 124, 138, 255), (142, 148, 162, 255)]
STONE_EDGE = (78, 82, 96, 255)
MORTAR = (98, 102, 116, 255)

def terrain(origin_x, kind):
    for m in range(16):
        tx, ty = origin_x + m % 4, m // 4
        n, e, s, w = m & 1, m & 2, m & 4, m & 8
        for y in range(T):
            for x in range(T):
                v = noise(x, y, m + origin_x)
                if kind == "grass":
                    c = DIRT[v % 3]
                    if (x + y * 3) % 7 == 0 and v > 200:
                        c = (120, 80, 50, 255)
                else:
                    brick_row = y // 4
                    offset = 4 if brick_row % 2 else 0
                    c = MORTAR if y % 4 == 3 or (x + offset) % 8 == 7 else STONE[v % 3]
                edge = DIRT_EDGE if kind == "grass" else STONE_EDGE
                if not w and x == 0: c = edge
                if not e and x == T - 1: c = edge
                if not s and y == T - 1: c = edge
                if not n:
                    if kind == "grass":
                        if y < 3: c = GRASS_TOP[0] if y == 0 else GRASS_TOP[1]
                        elif y == 3 and v % 3: c = GRASS_TOP[2]
                        elif y == 4 and v % 5 == 0: c = GRASS_TOP[2]
                    elif y == 0:
                        c = (170, 176, 190, 255)
                put(tx, ty, x, y, c)

terrain(0, "grass")
terrain(4, "stone")

# (0,4) one-way plank: a thin board with posts
for x in range(T):
    for y in range(0, 5):
        c = (196, 142, 84, 255) if y < 4 else (120, 80, 44, 255)
        if y == 0: c = (222, 172, 110, 255)
        if x % 8 == 7 and y < 4: c = (150, 104, 60, 255)
        put(0, 4, x, y, c)
    if x in (2, 13):
        for y in range(5, 9):
            put(0, 4, x, y, (120, 80, 44, 255))
# (1,4) spikes
for i in range(4):
    for y in range(8):
        half = (y + 1) // 2
        for x in range(4 * i + 2 - half, 4 * i + 2 + half):
            if 0 <= x < T:
                put(1, 4, x, 8 + y, (200, 206, 220, 255) if x < 4 * i + 2 else (150, 156, 170, 255))
# (2,4) bush
for y in range(T):
    for x in range(T):
        d = ((x - 7.5) ** 2) / 49 + ((y - 11) ** 2) / 25
        if d < 1:
            put(2, 4, x, y, (70, 150, 60, 255) if d > 0.6 else (100, 185, 80, 255))
# (3,4) flowers
for x, col in ((3, (240, 90, 110, 255)), (8, (250, 210, 80, 255)), (12, (150, 120, 240, 255))):
    for y in range(9, T):
        put(3, 4, x, y, (70, 150, 60, 255))
    for dx, dy in ((0, -1), (1, 0), (-1, 0), (0, 1), (0, 0)):
        put(3, 4, x + dx, 8 + dy, col if (dx, dy) != (0, 0) else (255, 240, 200, 255))
# (4,4) crate
for y in range(T):
    for x in range(T):
        c = (176, 120, 64, 255)
        if x in (0, 15) or y in (0, 15): c = (110, 70, 36, 255)
        elif x == y or x == 15 - y: c = (140, 92, 48, 255)
        put(4, 4, x, y, c)
# (5,4) torch
for y in range(6, T):
    for x in (7, 8):
        put(5, 4, x, y, (100, 66, 40, 255))
for y in range(1, 7):
    for x in range(5, 11):
        if abs(x - 7.5) < (y + 1) / 2:
            put(5, 4, x, y, (255, 200, 60, 255) if y > 3 else (255, 120, 40, 255))
# (6,4) sign
for y in range(3, 10):
    for x in range(2, 14):
        put(6, 4, x, y, (196, 142, 84, 255) if 2 < x < 13 and 3 < y < 9 else (120, 80, 44, 255))
for y in range(10, T):
    put(6, 4, 7, y, (120, 80, 44, 255))
    put(6, 4, 8, y, (120, 80, 44, 255))
# (7,4) gem
for y in range(4, 14):
    w = 5 - abs(y - 8) if y >= 8 else min(5, y - 3)
    for x in range(8 - w, 8 + w):
        put(7, 4, x, y, (90, 220, 255, 255) if x < 8 else (40, 160, 220, 255))

# (0..3, 5) animated torch: the flame sways and changes height frame by frame
import math
for f in range(4):
    for y in range(6, T):
        for x in (7, 8):
            put(f, 5, x, y, (100, 66, 40, 255))
    sway = [0, 1, 0, -1][f]
    top = [1, 0, 2, 1][f]
    for y in range(top, 7):
        h = (y - top + 1) / 2
        cx = 7.5 + sway * (6 - y) / 6
        for x in range(3, 13):
            d = abs(x - cx)
            if d < h:
                c = (255, 120, 40, 255)
                if y > 3 and d < h - 1: c = (255, 200, 60, 255)
                if y > 4 and d < h - 2: c = (255, 245, 190, 255)
                put(f, 5, x, y, c)
# (4..7, 5) animated lava: waves roll right one quarter of a period per frame
for f in range(4):
    for y in range(T):
        for x in range(T):
            wave = 3 + 1.5 * math.sin((x + f * 4) / 16 * 2 * math.pi)
            if y < wave:
                continue
            v = noise(x, y, 40)
            c = (200, 50, 20, 255) if v % 3 else (180, 40, 16, 255)
            if y < wave + 2: c = (255, 150, 40, 255)
            elif y < wave + 3: c = (240, 100, 30, 255)
            put(4 + f, 5, x, y, c)
    # A bubble rises through the frames.
    bx, by = 5 + f, 13 - 3 * f
    for dx, dy in ((0, 0), (1, 0), (0, 1), (1, 1)):
        if by + dy < T:
            put(4 + f, 5, bx + dx, by + dy, (255, 210, 90, 255))

out = Path(__file__).resolve().parent.parent / "crates/rge/examples/assets/tileset.png"
out.parent.mkdir(parents=True, exist_ok=True)
img.save(out)
img.resize((img.width * 4, img.height * 4), Image.NEAREST).save("/tmp/tileset_preview.png")
print("wrote", out)
