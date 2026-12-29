"""Turn "the mouth is at this pixel of the eating picture" into the "mouth" value for pet.json.

usage: python mouth.py <pets/<pet> folder> <x> <y> [frame name, default eat_01]
  x, y  where the mouth is in that picture, in pixels from its top left corner (as any image viewer shows
        it; do not trim the picture first). For a beak: just in front of the tip.

The engine measures "mouth" on the standing pose but shows the eating picture, lined up by the middle of the
body and scaled by heightRatio. Reading the number off the standing pose is only right when both are drawn in
the same pose; this works for any pose. Give the mouth itself - the engine hangs the snack a little below it.
Run it again after changing heightRatio of eat, or the first frame of idle or eat.
Needs Pillow. Prints the value, changes nothing. Then look at the red cross in lineup.py.
"""
import json
import sys
from pathlib import Path

from PIL import Image

from lineup import ALPHA_NOISE, center_x, default_ratios, trimmed


def main(pet: Path, x: float, y: float, frame: str) -> None:
    manifest = pet / "pet.json"
    states = json.loads(manifest.read_text(encoding="utf-8")).get("states", {}) if manifest.exists() else {}
    state = frame.rsplit("_", 1)[0]

    def ratio(name: str) -> float:
        return states.get(name, {}).get("heightRatio", default_ratios().get(name, 1.0))

    def tallest(name: str) -> int:
        return max(trimmed(f).height for f in (pet / "frames").glob(f"{name}_*.png"))

    path = pet / "frames" / f"{frame}.png"
    alpha = Image.open(path).convert("RGBA").getchannel("A")
    left, top, right, bottom = alpha.point(lambda a: 255 if a >= ALPHA_NOISE else 0).getbbox()
    if not (left <= x <= right and top <= y <= bottom):
        print(f"note: {x:g},{y:g} is outside the character ({left},{top} to {right},{bottom})", file=sys.stderr)
    im, idle = trimmed(path), trimmed(pet / "frames" / "idle_01.png")
    # Pixels of the standing picture per pixel of the eating one, as the engine shows them.
    k = (ratio(state) / tallest(state)) / (ratio("idle") / tallest("idle"))
    mouth_x = (center_x(idle) + (x - left - center_x(im)) * k) / idle.width
    mouth_y = 1 - (bottom - y) * k / idle.height
    print(f'"mouth": [{mouth_x:.2f}, {mouth_y:.2f}]')


if __name__ == "__main__":
    if len(sys.argv) not in (4, 5):
        sys.exit(__doc__)
    main(Path(sys.argv[1]), float(sys.argv[2]), float(sys.argv[3]), sys.argv[4] if len(sys.argv) == 5 else "eat_01")
