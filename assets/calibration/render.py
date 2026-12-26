#!/usr/bin/env python3
"""Renders the sample pictures of the CALIBRATE tab from steps.toml.

    python3 render.py TEST.gcode [STEP ...]

TEST.gcode is the sliced 3D printer test (100 x 100 x 60.4 mm, PLA). Needs `cargo build --release`, Python 3.11 and
Pillow.
"""
import json, math, subprocess, sys, tempfile, tomllib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
LAYERLENS = HERE.parents[1] / "target/release/layerlens"
SIZE = (960, 720)
BOX = (100, 100, 60.4)  # the print
HERO = (0.55, 0.42)  # the studio's camera, which the zoom is measured with
DIST = 2.2 * 100
AT_ONCE = 3  # pictures at a time; each needs about 1 GB of graphics memory


def dot(a, b):
    return sum(x * y for x, y in zip(a, b))


def project(yaw, pitch, p):
    """`p` (mm from the print's corner) as right and up over depth, as `Camera::basis` in the engine sees it."""
    out = [math.cos(pitch) * math.sin(yaw), -math.cos(pitch) * math.cos(yaw), math.sin(pitch)]
    right = [math.cos(yaw), math.sin(yaw), 0]
    up = [-math.sin(pitch) * math.sin(yaw), math.sin(pitch) * math.cos(yaw), math.cos(pitch)]
    v = [x - b / 2 for x, b in zip(p, BOX)]
    depth = DIST - dot(v, out)
    return dot(v, right) / depth, dot(v, up) / depth


def camera(yaw, pitch, zoom, target):
    corners = [project(*HERO, [b * (i >> k & 1) for k, b in enumerate(BOX)]) for i in range(8)]
    fit = 0.86 * min(SIZE[k] / 2 / max(abs(c[k]) for c in corners) for k in (0, 1))
    x, y = project(yaw, pitch, target)
    return f"--camera={yaw},{pitch},{zoom},{-x * fit * zoom},{y * fit * zoom}"


def render(gcode, out, settings, cam, light):
    config = {"enabled": True, "seed": 1}
    for path, value in settings.items():
        *parents, field = path.split(".")
        at = config
        for p in parents:
            at = at.setdefault(p, {})
        at[field] = value
    with tempfile.TemporaryDirectory() as tmp:
        sim, png = Path(tmp, "sim.json"), Path(tmp, "out.png")
        sim.write_text(json.dumps(config))
        cmd = [LAYERLENS, "render", gcode, "--out", png, "--sim", sim, "--size", "{}x{}".format(*SIZE), "--samples", "256"]
        cmd += ["--setting", "studio", "--look", "clean", "--no-dof", "--filament", "T0=#8FA3B5:4:basic", cam]
        cmd += [f"--light={light[0]},{light[1]}"] if light else []
        subprocess.run(cmd, check=True, capture_output=True)
        Image.open(png).convert("RGB").save(out, quality=82, optimize=True)
    print(out.name)


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    gcode, only = sys.argv[1], sys.argv[2:]
    jobs = []
    if not only or "overview" in only:
        jobs.append((HERE / "overview.jpg", {}, camera(0.55, 0.42, 1.0, [50, 50, 25]), None))
    for step in tomllib.loads((HERE / "steps.toml").read_text())["step"]:
        if only and step["id"] not in only:
            continue
        cam = camera(*step["camera"], step["target"])
        for i in range(len(next(iter(step["set"].values())))):
            values = {path: v[i] for path, v in step["set"].items()}
            jobs.append((HERE / f"{step['id']}-{i}.jpg", values, cam, step.get("light")))
    with ThreadPoolExecutor(AT_ONCE) as pool:
        list(pool.map(lambda job: render(gcode, *job), jobs))

main()
