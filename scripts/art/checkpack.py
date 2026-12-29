"""Check pet packs before handing them over: everything a program can judge without looking.

usage: python checkpack.py <pets/<pet> folder>...

ERROR = the engine refuses the pack, silently ignores something, or plays it wrong. Exit code 1.
LOOK  = usually a mistake, but only an eye can tell. Exit code stays 0.

What it cannot judge: head size (heightRatio), whether "mouth" is on the mouth (mouth.py works it out),
which way a sleeping pet lies, white shadow left under the feet, a bottom edge cut flat (a sitting pet is
flat there too), small twitches between frames, the last frame joining up with the first.
Use lineup.py and scripts/frames-video.sh for those (docs/pet-pack-spec.md, section 4.1).
Needs numpy and Pillow. Reads only - never changes a pack.
"""
import json
import re
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter, ImageOps

from lineup import ALPHA_NOISE, STATES_RS, center_x, default_ratios, trimmed

MANIFEST_RS = STATES_RS.with_name("manifest.rs")
FRAME_NAME = re.compile(r"([^-]+?)(?:-(.+))?_(\d+)\.png")
DEFAULT_VARIANT = "default"

INTEGER, NUMBER = "a whole number, 0 or more", "a number"
FIELD_TYPES = {
    "spec": INTEGER, "frames": INTEGER, "weight": INTEGER,
    "fps": NUMBER, "speed": NUMBER, "heightRatio": NUMBER,
}
# Where the engine clamps "mouth" (MOUTH_X_RANGE in crates/petkit/src/pack.rs).
MOUTH_RANGES = (("x", -0.5, 1.5), ("y", 0.0, 1.0))

# The engine lifts the pet in these; "procedural": false leaves it on the ground.
LIFTED = ("hop", "happy")
# Every frame of these holds the pose of the first one (blink: the pose of idle). For idle only the
# default variant: the others are there to move.
SAME_POSE = ("idle", "sleep", "talk", "eat", "blink")
COMPARE_H = 96
# Mean colour difference (0-255) from the first frame. Measured on the ten bundled pets: good packs
# reach 20, frames that turned over or changed pose start at 25.
POSE_CHANGED = 23
# Share of the left, right or top side covered by one straight run. Bundled pets reach 0.13;
# frames that were cut off start at 0.20.
CUT_FLAT = 0.16
# Magenta left on the outline by background removal: a clean pack has 2 such pixels at most.
PINK_RIM_PIXELS = 20
RIM_WIDTH = 7
BACKGROUND_OPAQUE = 0.5


def known_states() -> set[str]:
    return set(re.findall(r'^pub const [A-Z]+: &str = "(\w+)";', STATES_RS.read_text(encoding="utf-8"), re.M))


def known_fields() -> dict[str, set[str]]:
    """Field names per struct, read from the engine's source so there is no second list to keep up to date."""
    out = {}
    source = MANIFEST_RS.read_text(encoding="utf-8")
    for name, body in re.findall(r"^pub struct (\w+) \{\n(.*?)^\}", source, re.M | re.S):
        fields = set()
        for attrs, field, kind in re.findall(r"((?:^\s+#\[.*\]\n)*)^\s+pub (\w+): (.+),$", body, re.M):
            renamed = re.search(r'rename = "(\w+)"', attrs)
            if "flatten" in attrs:
                fields.add(kind)
            elif renamed:
                fields.add(renamed[1])
            else:
                fields.add(re.sub(r"_(\w)", lambda m: m[1].upper(), field))
        out[name] = fields
    for fields in out.values():
        for inner in fields & out.keys():
            fields.remove(inner)
            fields |= out[inner]
    if not {"Manifest", "StateSpec", "VariantSpec"} <= out.keys():
        sys.exit(f"cannot read the field names from {MANIFEST_RS}")
    return out


def is_type(value, kind: str) -> bool:
    if isinstance(value, bool):
        return False
    if kind == INTEGER:
        return isinstance(value, int) and value >= 0
    return isinstance(value, (int, float))


def longest_run(line: np.ndarray) -> int:
    best = run = 0
    for solid in line:
        run = run + 1 if solid else 0
        best = max(best, run)
    return best


class Pack:
    def __init__(self, folder: Path):
        self.folder = folder
        self.errors: list[str] = []
        self.looks: list[str] = []
        self.spec: dict = {}
        self.groups: dict[tuple[str, str], list[tuple[int, Path]]] = {}

    def check(self) -> None:
        self.read_frames()
        self.read_manifest()
        self.check_images()

    def read_frames(self) -> None:
        frames = self.folder / "frames"
        for f in sorted(frames.iterdir()) if frames.is_dir() else []:
            m = FRAME_NAME.fullmatch(f.name)
            if not m:
                self.errors.append(f"{f.name}: not named <state>[-<variant>]_<nn>.png, so the engine ignores it")
                continue
            key = (m[1].lower(), (m[2] or DEFAULT_VARIANT).lower())
            self.groups.setdefault(key, []).append((int(m[3]), f))
        if not any(state == "idle" for state, _ in self.groups):
            self.errors.append("no frames/idle_01.png: the only frame a pack must have")
        states = known_states()
        for (state, variant), files in self.groups.items():
            files.sort()
            if state not in states:
                self.looks.append(f"{state}: not a state the engine plays (docs/pet-pack-spec.md section 1)")
            numbers = [n for n, _ in files]
            if numbers != list(range(1, len(numbers) + 1)):
                self.errors.append(
                    f"{label(state, variant)}: numbered {numbers}, should run 1 to {len(numbers)} "
                    "- a frame is missing or there twice"
                )

    def read_manifest(self) -> None:
        path = self.folder / "pet.json"
        if not path.exists():
            self.looks.append("no pet.json: every setting is the default and the name is the folder name")
            return
        try:
            self.spec = json.loads(path.read_text(encoding="utf-8"))
        except ValueError as e:
            self.errors.append(f"pet.json: {e}")
            return
        fields = known_fields()
        self.check_fields("pet.json", self.spec, fields["Manifest"])
        self.check_mouth()
        for state, s in self.spec.get("states", {}).items():
            variants = {v: files for (st, v), files in self.groups.items() if st == state}
            if not variants:
                self.errors.append(f"pet.json {state}: has settings but no frames")
                continue
            self.check_fields(f"pet.json {state}", s, fields["StateSpec"])
            if state in LIFTED and s.get("procedural") is False:
                self.errors.append(f'pet.json {state}: "procedural": false keeps the pet on the ground')
            listed = {v.get("id", "").lower(): v for v in s.get("variants", [])}
            for vid, v in listed.items():
                self.check_fields(f"pet.json {label(state, vid)}", v, fields["VariantSpec"])
                if vid not in variants:
                    self.errors.append(f"pet.json {label(state, vid)}: has settings but no frames")
            for vid, files in variants.items():
                self.check_counts(state, vid, s, listed.get(vid, {}), len(files))

    def check_fields(self, where: str, spec: dict, known: set[str]) -> None:
        for name, value in spec.items():
            if name not in known:
                self.errors.append(f'{where}: the engine does not read "{name}" (misspelled, or not a setting)')
            elif name in FIELD_TYPES and not is_type(value, FIELD_TYPES[name]):
                self.errors.append(f'{where}: "{name}" must be {FIELD_TYPES[name]}, not {value!r}')
            elif name == "durations" and not all(is_type(d, INTEGER) for d in value):
                self.errors.append(f'{where}: every one of "durations" must be {INTEGER} (milliseconds)')

    def check_mouth(self) -> None:
        mouth = self.spec.get("mouth")
        if mouth is None:
            self.looks.append('no "mouth": snacks are eaten off the ground')
        elif not (isinstance(mouth, list) and len(mouth) == 2 and all(is_type(v, NUMBER) for v in mouth)):
            self.errors.append('"mouth" must be two numbers, [x, y]')
        else:
            for value, (axis, low, high) in zip(mouth, MOUTH_RANGES):
                if not low <= value <= high:
                    self.errors.append(f'"mouth" {axis} is {value}, outside {low} to {high}')

    def check_counts(self, state: str, variant: str, s: dict, v: dict, count: int) -> None:
        where = f"pet.json {label(state, variant)}"
        # A variant with a speed of its own does not use the state's (the engine's rule).
        timing = v if v.get("fps") is not None or v.get("durations") is not None else s
        durations = timing.get("durations")
        if durations is not None and len(durations) != count:
            self.errors.append(
                f"{where}: {len(durations)} durations for {count} frames - the engine refuses the whole pack"
            )
        frames = v.get("frames", s.get("frames") if variant == DEFAULT_VARIANT else None)
        if frames is not None and frames != count:
            self.errors.append(f'{where}: "frames" says {frames}, there are {count}')

    def ratio(self, state: str, variant: str, defaults: dict[str, float]) -> float:
        s = self.spec.get("states", {}).get(state, {})
        own = next((v for v in s.get("variants", []) if v.get("id", "").lower() == variant), {})
        value = own.get("heightRatio", s.get("heightRatio", defaults.get(state, 1.0)))
        return value if is_type(value, NUMBER) else 1.0

    def check_images(self) -> None:
        defaults = default_ratios()
        idle = None
        # idle first: blink is compared with it.
        for (state, variant), files in sorted(self.groups.items(), key=lambda g: g[0] != ("idle", DEFAULT_VARIANT)):
            frames = [(f, im) for _, f in files if (im := self.open_frame(f))]
            if not frames:
                continue
            k = COMPARE_H * self.ratio(state, variant, defaults) / max(im.height for _, im in frames)
            if idle is None:
                idle = (frames[0][1], k)
            if state in SAME_POSE and (state != "idle" or variant == DEFAULT_VARIANT):
                first = idle if state == "blink" else (frames[0][1], k)
                rest = frames if state == "blink" else frames[1:]
                self.check_same_pose("idle_01" if state == "blink" else frames[0][0].stem, first, rest, k)
            if state == "hop" and len(frames) > 1 and frames[0][1].height >= frames[1][1].height:
                self.looks.append("hop: the first frame should crouch, so be shorter than the second")

    def open_frame(self, f: Path) -> Image.Image | None:
        with Image.open(f) as raw:
            alpha = raw.convert("RGBA").getchannel("A")
        a = np.asarray(alpha)
        border = np.concatenate([a[0], a[-1], a[:, 0], a[:, -1]])
        if (border > ALPHA_NOISE).mean() > BACKGROUND_OPAQUE:
            self.errors.append(f"{f.name}: the background is not transparent")
            return None
        if not (a >= ALPHA_NOISE).any():
            self.errors.append(f"{f.name}: empty picture")
            return None
        im = trimmed(f)
        px = np.asarray(im).astype(int)
        solid = px[..., 3] > 128
        body = solid[np.ix_(solid.any(1), solid.any(0))]
        if body.size:
            for side, line in (("top", body[0]), ("left", body[:, 0]), ("right", body[:, -1])):
                if longest_run(line) / len(line) >= CUT_FLAT:
                    self.looks.append(f"{f.name}: the {side} side is a straight line - cut off?")
        r, g, b, alpha_px = (px[..., i] for i in range(4))
        # Padded first, so the outline counts as the rim where the picture was trimmed to it.
        padded = ImageOps.expand(im.getchannel("A"), RIM_WIDTH)
        inside = np.asarray(padded.filter(ImageFilter.MinFilter(RIM_WIDTH)))
        inside = inside[RIM_WIDTH:-RIM_WIDTH, RIM_WIDTH:-RIM_WIDTH] > 128
        low = np.minimum(r, b)
        pink = (alpha_px > 60) & ~inside & (low > 150) & (g < 0.55 * low)
        if pink.sum() >= PINK_RIM_PIXELS:
            self.errors.append(f"{f.name}: pink rim left by background removal ({pink.sum()} pixels)")
        return im

    def check_same_pose(self, first_name: str, first, rest, k: float) -> None:
        first_im, first_k = first
        reference = on_ground(first_im, first_k)
        turned = on_ground(ImageOps.mirror(first_im), first_k)
        for f, im in rest:
            frame = on_ground(im, k)
            same, mirrored = difference(reference, frame), difference(turned, frame)
            if mirrored < same:
                self.errors.append(f"{f.name}: faces the other way from {first_name}")
            elif same > POSE_CHANGED:
                self.looks.append(f"{f.name}: the pose or size differs from {first_name} (difference {same:.0f})")


def label(state: str, variant: str) -> str:
    return state if variant == DEFAULT_VARIANT else f"{state}-{variant}"


def on_ground(im: Image.Image, k: float) -> np.ndarray:
    """The frame placed the way the engine does it: feet on one line, lined up on its middle."""
    im = im.resize((max(1, round(im.width * k)), max(1, round(im.height * k))), Image.BOX)
    canvas = Image.new("RGBA", (COMPARE_H * 6, COMPARE_H * 3))
    canvas.paste(im, (round(canvas.width / 2 - center_x(im)), canvas.height - im.height))
    px = np.asarray(canvas).astype(float)
    px[..., :3] *= px[..., 3:] / 255
    return px


def difference(a: np.ndarray, b: np.ndarray) -> float:
    drawn = (a[..., 3] > 40) | (b[..., 3] > 40)
    return np.abs(a - b)[drawn].mean()


def main(folders: list[Path]) -> int:
    failed = False
    for folder in folders:
        pack = Pack(folder)
        pack.check()
        failed |= bool(pack.errors)
        count = sum(map(len, pack.groups.values()))
        print(f"{folder.name}: {count} frames, {len(pack.errors)} errors, {len(pack.looks)} to look at")
        for line in pack.errors:
            print(f"  ERROR {line}")
        for line in pack.looks:
            print(f"  LOOK  {line}")
    return int(failed)


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    sys.exit(main([Path(a) for a in sys.argv[1:]]))
