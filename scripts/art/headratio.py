"""Work out "heightRatio" for pet.json from the head width, measured in the standing pose and in the action.

usage: python headratio.py <pets/<pet> folder> <frame name> <x1,y1> <x2,y2> <x1,y1> <x2,y2>
  frame name    the picture of the action you measured, e.g. drag_01 or idle-look_02
  first pair    the two ends of the head width in idle_01.png
  second pair   the same two ends in the picture of the action
  Pixels from the top left corner of each picture, as any image viewer shows them; do not trim it first.

Where to measure: the head at its widest, straight across, outline included; without ears, hair or anything
worn. A tilted head is measured along its own tilt - the distance is taken in a straight line.
When the back of the head runs into the body, use two other points that are easy to find in both pictures
(eye to tip of the nose). What matters is that both pairs are the same two spots, far apart, seen from the
same side. Standing pose from the front and the action from the side: measure top of the head to chin instead,
because the width from the side includes the back of the head and gives a number that is too big.
Put the number under the state, or under the variant when the frame belongs to one. Picking points by eye
moves the result by about 0.03; that is fine (4 pixels on a pet of medium size).
Needs Pillow. Prints the value, changes nothing. Then compare the heads in lineup.py.
"""
import json
import math
import sys
from pathlib import Path

from lineup import default_ratios, trimmed


def point(text: str) -> tuple[float, float]:
    x, y = text.split(",")
    return float(x), float(y)


def main(pet: Path, frame: str, ends: list[tuple[float, float]]) -> None:
    group = frame.rsplit("_", 1)[0]
    for name in ("idle_01", frame):
        if not (pet / "frames" / f"{name}.png").exists():
            sys.exit(f"{pet} has no frames/{name}.png")
    stand_w, action_w = math.dist(*ends[:2]), math.dist(*ends[2:])
    if not stand_w or not action_w:
        sys.exit("the two ends of a width are the same point")

    def tallest(name: str) -> int:
        return max(trimmed(f).height for f in (pet / "frames").glob(f"{name}_*.png"))

    manifest = pet / "pet.json"
    idle = json.loads(manifest.read_text(encoding="utf-8")).get("states", {}).get("idle", {}) if manifest.exists() else {}
    own = next((v for v in idle.get("variants", []) if v["id"].lower() == "default"), {})
    idle_ratio = own.get("heightRatio", idle.get("heightRatio", default_ratios()["idle"]))
    ratio = idle_ratio * tallest(group) / tallest("idle") * stand_w / action_w
    print(f'{group}: "heightRatio": {ratio:.2f}')


if __name__ == "__main__":
    if len(sys.argv) != 7:
        sys.exit(__doc__)
    main(Path(sys.argv[1]), sys.argv[2], [point(a) for a in sys.argv[3:]])
