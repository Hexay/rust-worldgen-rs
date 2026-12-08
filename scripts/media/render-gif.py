#!/usr/bin/env python3
"""Render `generate`'s stage-boundary dumps (MAPX_BOUNDARY_DUMP) as an animated 2D map GIF.

    py -3 scripts/media/render-gif.py --orders                      # the orders to dump, comma-separated
    py -3 scripts/media/render-gif.py --dump DIR --size 3000 --seed 31337 --out docs/media/generation.gif

Driven by scripts/media/gif.sh (`task media:gif`). Ground colours are the viewer's fitted 2D palette
(viewer crates/rustmap-format/src/shade.rs); layer layout is the probe's: plane-major, z north.
"""
import argparse
import pathlib
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFont

# (order, caption, style). Orders are build 27148878's schedule (artefacts/<build>/schedule/stages.jsonl);
# they renumber when the game's schedule changes, so re-check them on a retarget.
FRAMES = [
    (3, "Height map", "height"),
    (5, "Biomes", "biome"),
    (9, "Splat textures", "splat"),
    (21, "Erosion", "splat"),
    (33, "Rivers", "splat"),
    (45, "Monuments", "splat"),
    (85, "Roads and rails", "splat"),
    (189, "Final map", "splat"),
]
HOLD_MS, FINAL_MS = 900, 3200
TICK_MS, MAX_TICKS = 50, 40  # the bar runs at real time, but no stage's run plays longer than 2 s

HEIGHT_ENCODE_MAX = 32766.0
SEA_RAW = HEIGHT_ENCODE_MAX / 2  # TerrainMeta.Position.y = -500 over a 1000 m range: sea level is mid-range
WATER_DEPTH_RAW = 600.0

# [splat][biome] — Dirt Snow Sand Rock Grass Forest Stones Gravel × Arid Temperate Tundra Arctic Jungle
PALETTE = np.array([
    [[0.618, 0.535, 0.395], [0.657, 0.551, 0.394], [0.628, 0.535, 0.384], [0.695, 0.597, 0.454], [0.525, 0.482, 0.318]],
    [[0.977, 0.995, 0.996], [0.791, 0.881, 0.949], [0.657, 0.755, 0.786], [0.984, 1.000, 1.000], [0.977, 0.995, 0.996]],
    [[0.818, 0.767, 0.627], [0.731, 0.686, 0.589], [0.776, 0.741, 0.612], [0.742, 0.716, 0.600], [0.786, 0.746, 0.624]],
    [[0.439, 0.428, 0.374], [0.441, 0.432, 0.371], [0.444, 0.436, 0.362], [0.513, 0.523, 0.488], [0.481, 0.464, 0.398]],
    [[0.430, 0.434, 0.279], [0.435, 0.445, 0.272], [0.435, 0.443, 0.275], [0.565, 0.500, 0.454], [0.401, 0.388, 0.315]],
    [[0.391, 0.416, 0.217], [0.326, 0.367, 0.154], [0.333, 0.375, 0.150], [0.476, 0.425, 0.380], [0.329, 0.379, 0.134]],
    [[0.445, 0.468, 0.384], [0.322, 0.392, 0.298], [0.300, 0.362, 0.291], [0.712, 0.817, 0.828], [0.359, 0.405, 0.261]],
    [[0.413, 0.397, 0.327], [0.363, 0.356, 0.280], [0.364, 0.363, 0.283], [0.478, 0.486, 0.458], [0.333, 0.339, 0.250]],
], dtype=np.float32)
BIOME_TINT = np.array([
    [0.80, 0.68, 0.45], [0.45, 0.51, 0.27], [0.56, 0.53, 0.40], [0.93, 0.95, 0.97], [0.24, 0.42, 0.17],
], dtype=np.float32)
HYPSO = [  # metres above sea, colour
    (0, (0.82, 0.77, 0.62)), (3, (0.55, 0.58, 0.34)), (25, (0.43, 0.47, 0.26)),
    (50, (0.36, 0.38, 0.21)), (80, (0.50, 0.45, 0.34)), (120, (0.72, 0.70, 0.66)),
]
RIVER = np.array([0.290, 0.373, 0.379], dtype=np.float32)
WATER_SHALLOW = np.array([0.383, 0.486, 0.493], dtype=np.float32)
WATER_DEEP = np.array([0.056, 0.245, 0.307], dtype=np.float32)
ROAD = np.array([0.62, 0.56, 0.44], dtype=np.float32)
RAIL = np.array([0.30, 0.28, 0.26], dtype=np.float32)
SHADE_BIAS = np.array([0.850, 0.880, 0.890], dtype=np.float32)
SHADE_GAIN = np.array([0.165, 0.133, 0.118], dtype=np.float32)

TOPO_MONUMENT, TOPO_ROAD, TOPO_RIVER, TOPO_LAKE, TOPO_RAIL = 1024, 2048, 16384, 65536, 524288


def planes(path, count, dtype):
    raw = np.fromfile(path, dtype=dtype)
    res = int(round((raw.size // count) ** 0.5))
    return raw.reshape(count, res, res)[:, ::-1, :]  # z north -> image row 0


def load(dir_):
    height = planes(dir_ / "height.bin", 1, "<i2")[0].astype(np.float32)
    topology = planes(dir_ / "topology.bin", 1, "<i4")[0]
    biome = planes(dir_ / "biome.bin", 5, np.uint8).astype(np.float32)
    splat = planes(dir_ / "splat.bin", 8, np.uint8).astype(np.float32)
    res = splat.shape[1]
    height = height[-res:, :res]  # the height grid is res+1: drop the extra north row and east column
    prefabs = []
    for line in (dir_ / "prefabs.tsv").read_text().splitlines():
        category, _id, x, _y, z = line.split("\t")
        prefabs.append((category, float(x), float(z)))
    return height, topology, biome, splat, prefabs


def lambert(height, size):
    """The viewer's fitted north-west light, from slopes in metres per metre."""
    spacing = size / height.shape[0]
    metres = height * (1000.0 / HEIGHT_ENCODE_MAX)
    dzdy, dzdx = np.gradient(metres, spacing)  # rows run south, as the light's y does
    return np.maximum((dzdx * 0.5 + dzdy * 0.5 + 0.7071) / np.sqrt(dzdx ** 2 + dzdy ** 2 + 1), 0)


def normalise(weights):
    total = weights.sum(axis=0)
    return weights / np.where(total > 0, total, 1)


def ground(style, height, biome, splat):
    b = normalise(biome)
    if style == "height":
        metres = (height - SEA_RAW) * (1000.0 / HEIGHT_ENCODE_MAX)
        stops = np.array([s for s, _ in HYPSO], dtype=np.float32)
        cols = np.array([c for _, c in HYPSO], dtype=np.float32)
        return np.stack([np.interp(metres, stops, cols[:, c]) for c in range(3)], axis=-1).astype(np.float32)
    if style == "biome":
        return np.einsum("bhw,bc->hwc", b, BIOME_TINT)
    return np.einsum("shw,bhw,sbc->hwc", normalise(splat), b, PALETTE)


def render(dir_, style, size):
    height, topology, biome, splat, prefabs = load(dir_)
    rgb = ground(style, height, biome, splat)
    shade = np.clip(SHADE_BIAS + SHADE_GAIN * lambert(height, size)[..., None], 0.4, 1.15)
    rgb = rgb * shade
    for bit, colour, weight in ((TOPO_ROAD, ROAD, 0.65), (TOPO_RAIL, RAIL, 0.7)):
        on = (topology & bit) != 0
        rgb[on] = rgb[on] * (1 - weight) + colour * weight
    rgb[(topology & (TOPO_RIVER | TOPO_LAKE)) != 0] = RIVER
    ocean = height < SEA_RAW
    depth = np.clip((SEA_RAW - height) / WATER_DEPTH_RAW, 0, 1)[..., None]
    water = WATER_SHALLOW + (WATER_DEEP - WATER_SHALLOW) * depth
    rgb = np.where(ocean[..., None], water, rgb)
    image = Image.fromarray((np.clip(rgb, 0, 1) * 255 + 0.5).astype(np.uint8))
    return image, prefabs


def font(size, bold=False):
    names = ["segoeuib.ttf", "arialbd.ttf", "DejaVuSans-Bold.ttf"] if bold else ["segoeui.ttf", "arial.ttf", "DejaVuSans.ttf"]
    for name in names:
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            continue
    return ImageFont.load_default(size)


ACCENT = (214, 72, 48, 255)
BAND = (16, 20, 22, 205)
TEXT, MUTED = (245, 242, 235), (190, 196, 196)


def mark_monuments(image, monuments, world):
    px = image.width
    draw = ImageDraw.Draw(image, "RGBA")
    for x, z in monuments:
        cx, cy = (x / world + 0.5) * px, (0.5 - z / world) * px
        draw.ellipse((cx - 4, cy - 4, cx + 4, cy + 4), fill=ACCENT[:3] + (230,), outline=(250, 245, 230, 230), width=1)
    return image


def chrome(map_image, caption, stage, stages, seconds, progress, world, seed):
    """The map under a top band (caption, stage x / y) and a bottom band (progress bar, timer)."""
    image = map_image.copy()
    px, band = image.width, 52
    draw = ImageDraw.Draw(image, "RGBA")
    draw.rectangle((0, 0, px, band), fill=BAND)
    draw.text((20, band / 2), caption, font=font(24, bold=True), fill=TEXT, anchor="lm")
    draw.text((px - 20, band / 2), f"Stage {stage} / {stages}", font=font(20, bold=True), fill=TEXT, anchor="rm")
    draw.rectangle((0, px - band, px, px), fill=BAND)
    draw.rectangle((0, px - band, px, px - band + 5), fill=(70, 76, 78, 255))
    draw.rectangle((0, px - band, round(px * progress), px - band + 5), fill=ACCENT)
    mid = px - band / 2 + 2
    draw.text((20, mid), f"seed {seed} · size {world}", font=font(17), fill=MUTED, anchor="lm")
    draw.text((px - 20, mid), f"{seconds:5.1f} s", font=font(22, bold=True), fill=TEXT, anchor="rm")
    return image


def read_clock(dir_):
    stage, total, seconds = (dir_ / "clock.txt").read_text().split()
    return int(stage), int(total), float(seconds)


def ease(t):
    return t * t * (3 - 2 * t)


def animate(shots, world, seed):
    """Per shot: the previous map stays up while the bar, timer and stage counter run (at real
    time, clamped) to the shot's boundary; then the new map appears and holds."""
    stages, end = shots[-1]["total"], shots[-1]["seconds"]
    frames, durations = [], []
    prev = {"map": shots[0]["map"], "caption": shots[0]["caption"], "stage": 0, "seconds": 0.0}
    for i, shot in enumerate(shots):
        span = shot["seconds"] - prev["seconds"]
        steps = max(1, min(round(span * 1000 / TICK_MS), MAX_TICKS))
        for k in range(1, steps):
            t = ease(k / steps)
            seconds = prev["seconds"] + span * t
            stage = round(prev["stage"] + (shot["stage"] - prev["stage"]) * t)
            frames.append(chrome(prev["map"], prev["caption"], stage, stages, seconds, seconds / end, world, seed))
            durations.append(TICK_MS)
        frames.append(chrome(shot["map"], shot["caption"], shot["stage"], stages, shot["seconds"],
                             shot["seconds"] / end, world, seed))
        durations.append(FINAL_MS if i == len(shots) - 1 else HOLD_MS)
        prev = shot
    return frames, durations


def to_palette(frames):
    """One shared palette, so unchanged pixels stay unchanged and the GIF stores only band deltas."""
    keys = [frames[i] for i in range(0, len(frames), max(1, len(frames) // 8))] + [frames[-1]]
    sheet = Image.new("RGB", (keys[0].width, keys[0].height * len(keys)))
    for i, key in enumerate(keys):
        sheet.paste(key, (0, i * key.height))
    palette = sheet.quantize(colors=255, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE)
    return [f.quantize(palette=palette, dither=Image.Dither.NONE) for f in frames]


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--orders", action="store_true", help="print the stage orders to dump and exit")
    parser.add_argument("--dump", type=pathlib.Path)
    parser.add_argument("--size", type=int)
    parser.add_argument("--seed", type=int)
    parser.add_argument("--out", type=pathlib.Path)
    parser.add_argument("--px", type=int, default=720)
    parser.add_argument("--frames", type=pathlib.Path, help="also write each frame as a PNG here")
    args = parser.parse_args()
    if args.orders:
        print(",".join(str(order) for order, _, _ in FRAMES))
        return 0
    if not (args.dump and args.size and args.seed is not None and args.out):
        parser.error("--dump, --size, --seed and --out are required")

    shots = []
    for step, (order, caption, style) in enumerate(FRAMES, 1):
        matches = sorted(args.dump.glob(f"{order:03}-*"))
        if not matches:
            sys.exit(f"render-gif: no dump for order {order} in {args.dump}")
        image, prefabs = render(matches[0], style, args.size)
        image = image.resize((args.px, args.px), Image.LANCZOS)
        monuments = [(x, z) for category, x, z in prefabs if category == "Monument"]
        stage, total, seconds = read_clock(matches[0])
        shots.append({"map": mark_monuments(image, monuments, args.size), "caption": caption,
                      "stage": stage, "total": total, "seconds": seconds})
        print(f"  {step}/{len(FRAMES)} {matches[0].name}: {caption}, stage {stage}/{total} at {seconds:.2f}s")

    frames, durations = animate(shots, args.size, args.seed)
    if args.frames:
        args.frames.mkdir(parents=True, exist_ok=True)
        for i, frame in enumerate(frames):
            frame.save(args.frames / f"{i:03}.png")
    frames = to_palette(frames)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    frames[0].save(args.out, save_all=True, append_images=frames[1:], duration=durations, loop=0, optimize=True)
    print(f"render-gif: {args.out}: {len(frames)} frames, {sum(durations) / 1000:.1f}s, "
          f"{args.out.stat().st_size / 1e6:.2f} MB")
    return 0


if __name__ == "__main__":
    sys.exit(main())
