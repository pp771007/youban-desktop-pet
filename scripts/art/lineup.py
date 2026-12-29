"""Draw every frame of a pet the size the engine shows it, on shared ground lines, to check a pack before shipping it.

usage: python lineup.py <pets/<pet> folder> <out.png>

What to look for:
  - heads: every row starts with the standing pose; all heads should be as big as that one.
    If not, fix heightRatio (docs/pet-pack-spec.md section 4 has the formula).
  - direction: a face turned to one side should look right.
  - leftover ground shadow: the backdrop is dark because a white patch under the feet is invisible on white.
  - snack: the red cross on the eat frames is where "mouth" lands. It should be on the mouth
    (just in front of the tip for a beak).
  - white line = height of the standing pose.
Still pictures only - play the animation too (scripts/frames-video.sh).
"""
import json
import re
import sys
from pathlib import Path

from PIL import Image, ImageDraw

STAND_H = 200
PER_ROW = 10  # frames per row, after the standing pose
GAP = 14
LABEL_H = 16
BACKDROP = (52, 62, 84, 255)
TOP_LINE = (255, 255, 255, 110)
GROUND_LINE = (20, 24, 34, 255)
CROSS = (230, 0, 0, 255)
CROSS_RIM = (255, 255, 255, 255)
ROOT = Path(__file__).resolve().parents[2]
STATES_RS = ROOT / "crates/petkit/src/states.rs"
SPRITES_RS = ROOT / "crates/petcore/src/sprites.rs"


def engine_alpha(name: str) -> int:
    """The engine's own limit, read from its source so there is no second copy to keep up to date."""
    found = re.search(rf"^const {name}: u8 = (\d+);", SPRITES_RS.read_text(encoding="utf-8"), re.M)
    if not found:
        sys.exit(f"no {name} found in {SPRITES_RS}")
    return int(found[1])


# Pixels this faint or fainter do not count as the character; this solid or more count as fully solid.
ALPHA_NOISE = engine_alpha("ALPHA_NOISE")
ALPHA_SOLID = engine_alpha("ALPHA_SOLID")


def default_ratios() -> dict[str, float]:
    """The engine's own table, read from its source so there is no second copy to keep up to date."""
    rows = re.findall(r"^\s+([A-Z]+) => d\(.*?([\d.]+)\),$", STATES_RS.read_text(encoding="utf-8"), re.M)
    if not rows:
        sys.exit(f"no height ratios found in {STATES_RS}")
    return {name.lower(): float(ratio) for name, ratio in rows}


def clean_alpha(a: int) -> int:
    return 0 if a <= ALPHA_NOISE else 255 if a >= ALPHA_SOLID else a


def trimmed(path: Path) -> Image.Image:
    """Haze cleared, then cut to the character: clean_and_bound in the engine's sprites.rs."""
    im = Image.open(path).convert("RGBA")
    im.putalpha(im.getchannel("A").point([clean_alpha(a) for a in range(256)]))
    return im.crop(im.getchannel("A").getbbox())


def center_x(im: Image.Image) -> float:
    """Opacity-weighted middle: the engine lines frames up on this, not on the middle of the box."""
    alpha, w = im.getchannel("A").tobytes(), im.width
    columns = [sum(alpha[x::w]) for x in range(w)]
    # Half a pixel more: the middle of a pixel, not its left edge (the engine does the same).
    return sum(x * a for x, a in enumerate(columns)) / sum(columns) + 0.5


def main(pet: Path, out: Path) -> None:
    manifest = pet / "pet.json"
    spec = json.loads(manifest.read_text(encoding="utf-8")) if manifest.exists() else {}
    states, defaults = spec.get("states", {}), default_ratios()

    def ratio(state: str, variant: str) -> float:
        s = states.get(state, {})
        own = next((v for v in s.get("variants", []) if v["id"] == variant), {})
        return own.get("heightRatio", s.get("heightRatio", defaults.get(state, 1.0)))

    groups: dict[str, list[Path]] = {}
    for f in sorted((pet / "frames").glob("*.png")):
        groups.setdefault(f.stem.rsplit("_", 1)[0], []).append(f)
    if "idle" not in groups:
        sys.exit(f"{pet} has no frames/idle_01.png")

    cells = []
    for group, files in groups.items():
        state, _, variant = group.partition("-")
        r = ratio(state, variant or "default")
        frames = [trimmed(f) for f in files]
        # One scale per group, set by its tallest frame - the way the engine does it.
        k = STAND_H * r / max(im.height for im in frames)
        for f, im in zip(files, frames):
            size = (max(1, round(im.width * k)), max(1, round(im.height * k)))
            cells.append((f.stem, f"{f.stem}  x{r:g}", im.resize(size, Image.LANCZOS)))

    stand = next(c for c in cells if c[0] == "idle_01")
    rest = [c for c in cells if c is not stand]
    rows = [[stand, *rest[i : i + PER_ROW]] for i in range(0, len(rest), PER_ROW)] or [[stand]]
    cell_w = max(im.width for *_, im in cells) + GAP
    row_h = max(im.height for *_, im in cells) + LABEL_H + GAP
    sheet = Image.new("RGBA", (cell_w * max(map(len, rows)), row_h * len(rows)), BACKDROP)
    draw = ImageDraw.Draw(sheet, "RGBA")
    mouth = spec.get("mouth")
    for r, row in enumerate(rows):
        ground = (r + 1) * row_h - GAP // 2
        draw.line((0, ground - STAND_H, sheet.width, ground - STAND_H), fill=TOP_LINE)
        draw.line((0, ground, sheet.width, ground), fill=GROUND_LINE)
        for c, (name, label, im) in enumerate(row):
            left = c * cell_w + (cell_w - im.width) // 2
            sheet.alpha_composite(im, (left, ground - im.height))
            draw.text((c * cell_w + 4, r * row_h + 2), label, fill=(255, 255, 255, 255))
            if mouth and name.startswith("eat"):
                # Placed by the standing pose's size, whatever the eat frame's own height is.
                x = left + center_x(im) + mouth[0] * stand[2].width - center_x(stand[2])
                y = ground - (1 - mouth[1]) * stand[2].height
                # White rim first: a bare red cross disappears on an orange beak.
                for fill, reach, width in ((CROSS_RIM, 9, 6), (CROSS, 7, 2)):
                    draw.line((x - reach, y, x + reach, y), fill=fill, width=width)
                    draw.line((x, y - reach, x, y + reach), fill=fill, width=width)
    sheet.convert("RGB").save(out)
    print(f"{out}: {len(cells)} frames")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(Path(sys.argv[1]), Path(sys.argv[2]))
