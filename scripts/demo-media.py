#!/usr/bin/env python3
"""Builds docs/media (README banner, social preview and GIFs).

  Ferry.app/Contents/MacOS/Ferry --render-demo /tmp/frames     # Debug build, sample data
  scripts/demo-media.py /tmp/frames

Without a frames directory only the still images are rendered. Needs Pillow, ffmpeg and a Chromium
binary (set CHROMIUM if it is not on PATH).
"""
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs/media"
SIZE = (1200, 720)
FPS = 20

# GIF -> [(frame, seconds)]. Each scene is one feature; the overview joins them with short fades.
SEARCH = [("search-0", 1.2), ("search-1", 0.25), ("search-2", 0.25), ("search-3", 2.0)]
FILES = [("files-0", 1.2), ("files-1", 1.2)] + [(f"files-{i}", 0.35) for i in range(2, 8)] + [("files-8", 2.0)]
TUNNELS = [("tunnels-0", 1.2), ("tunnels-1", 0.9), ("tunnels-2", 1.4), ("tunnels-3", 1.0), ("tunnels-4", 1.0),
           ("tunnels-5", 2.0)]
POWER = [("power-0", 1.2), ("power-1", 0.4), ("power-2", 0.4), ("power-3", 1.0), ("power-4", 2.0)]
TOUR = [("tour-0", 1.8), ("tour-1", 1.4), ("tour-2", 1.4)]
GIFS = {
    "overview": [TOUR, SEARCH, FILES, TUNNELS],
    "search": [SEARCH],
    "files": [FILES],
    "tunnels": [TUNNELS],
    "power": [POWER],
}


def chromium() -> str:
    for name in (os.environ.get("CHROMIUM"), "chromium", "google-chrome"):
        if name and (path := shutil.which(name)):
            return path
    sys.exit("Chromium not found; set CHROMIUM to its path")


def page(mode: str, size: tuple[int, int], scale: int, out: Path) -> None:
    url = (ROOT / "design/banner/banner.html").as_uri() + f"?mode={mode}"
    subprocess.run([chromium(), "--headless", "--no-sandbox", "--hide-scrollbars", "--allow-file-access-from-files",
                    f"--window-size={size[0]},{size[1]}", f"--force-device-scale-factor={scale}",
                    f"--screenshot={out}", url], check=True, stderr=subprocess.DEVNULL, stdout=subprocess.DEVNULL)


def compose(backdrop: Image.Image, frame: Path) -> Image.Image:
    """The window centered on the backdrop, with rounded corners and a shadow."""
    shot = Image.open(frame).convert("RGB")
    if frame.stem.startswith("search"):  # drop the margin around the floating panel
        shot = shot.crop((64, 64, shot.width - 64, shot.height - 64))
    fit = min((SIZE[0] - 96) / shot.width, (SIZE[1] - 96) / shot.height)
    if not frame.stem.startswith(("files", "tunnels", "tour")):
        fit = min(fit, 0.68)  # dialogs keep a size close to the window scenes' text
    shot = shot.resize((round(shot.width * fit), round(shot.height * fit)), Image.LANCZOS)
    radius = 34 if frame.stem.startswith("search") else 14
    big = Image.new("L", (shot.width * 4, shot.height * 4))
    ImageDraw.Draw(big).rounded_rectangle((0, 0, big.width - 1, big.height - 1), radius * 4, 255)
    mask = big.resize(shot.size, Image.LANCZOS)
    at = ((SIZE[0] - shot.width) // 2, (SIZE[1] - shot.height) // 2)
    shadow = Image.new("L", SIZE)
    shadow.paste(mask, (at[0], at[1] + 10))
    shadow = shadow.filter(ImageFilter.GaussianBlur(18)).point(lambda v: v * 0.45)
    out = Image.composite(Image.new("RGB", SIZE, "#04101c"), backdrop, shadow)
    edge = ImageChops.subtract(mask, mask.filter(ImageFilter.MinFilter(3)))
    shot = Image.composite(Image.blend(shot, Image.new("RGB", shot.size, "white"), 0.18), shot, edge)
    out.paste(shot, at, mask)
    return out


def gif(name: str, scenes: list, frames: Path, backdrop: Image.Image, tmp: Path) -> None:
    work = tmp / name
    work.mkdir()
    n, lines, last = 0, [], None

    def add(img: Image.Image, seconds: float) -> None:
        nonlocal n
        img.save(work / f"{n:04}.png")
        lines.append(f"file '{work}/{n:04}.png'\nduration {max(1, round(seconds * FPS)) / FPS}\n")
        n += 1

    for scene in scenes:
        for i, (frame, seconds) in enumerate(scene):
            img = compose(backdrop, frames / f"{frame}.png")
            if i == 0 and last is not None:
                for t in (0.25, 0.5, 0.75):
                    add(Image.blend(last, img, t), 1 / FPS)
            add(img, seconds)
            last = img
    lines.append(f"file '{work}/{n - 1:04}.png'\n")
    (work / "list.txt").write_text("".join(lines))
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", str(work / "list.txt"),
                    "-vf", f"fps={FPS},split[a][b];[a]palettegen=stats_mode=full[p];"
                    "[b][p]paletteuse=dither=none:diff_mode=rectangle", "-loop", "0", str(OUT / f"{name}.gif")],
                   check=True)
    print(f"{name}.gif {(OUT / f'{name}.gif').stat().st_size / 1e6:.2f} MB")


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    page("banner", (1280, 460), 2, OUT / "banner.png")
    page("social", (1280, 640), 1, OUT / "social-preview.png")
    if len(sys.argv) < 2:
        return
    with tempfile.TemporaryDirectory() as tmp:
        backdrop = Path(tmp) / "backdrop.png"
        page("backdrop", SIZE, 1, backdrop)
        image = Image.open(backdrop).convert("RGB")
        for name, scenes in GIFS.items():
            gif(name, scenes, Path(sys.argv[1]), image, Path(tmp))


if __name__ == "__main__":
    main()
