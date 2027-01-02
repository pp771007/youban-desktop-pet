"""Check pet packs before handing them over: everything a program can judge without looking.

usage: python checkpack.py <pets/<pet> folder>...

ERROR = the engine refuses the pack, silently ignores something, or plays it wrong. Exit code 1.
LOOK  = usually a mistake, but only an eye can tell. Exit code stays 0.

What it cannot judge: head size (heightRatio), whether "mouth" is on the mouth (mouth.py works it out),
which way a sleeping pet lies, white shadow left under the feet, a bottom edge cut flat (a sitting pet is
flat there too), extra or missing limbs, limbs on the wrong side of the body, patched-up spots, small
twitches between frames, the last frame joining up with the first.
Use compare.py, lineup.py and scripts/frames-video.sh for those (docs/pet-pack-spec.md, section 4.1).
Needs numpy and Pillow. Reads only - never changes a pack.
"""
import json
import re
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter, ImageOps

import thumb
from lineup import ALPHA_NOISE, STATES_RS, center_x, default_ratios, trimmed

MANIFEST_RS = STATES_RS.with_name("manifest.rs")
FRAME_NAME = re.compile(r"([^-]+?)(?:-(.+))?_(\d+)\.png")
DEFAULT_VARIANT = "default"

# What each Rust type in manifest.rs accepts from JSON.
TYPE_NAMES = {
    "u32": "a whole number, 0 or more", "usize": "a whole number, 0 or more", "f32": "a number",
    "bool": "true or false, without quotes", "String": "text in quotes",
}
HEX_COLOR = re.compile(r"#[0-9a-fA-F]{6}")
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
# The engine puts the rightmost pixel of a climbing frame against the wall. When that is a whisker or one raised paw,
# the rest hangs in the air: the top, middle and bottom third should each come close to the wall. This is the furthest
# one, as a share of the height. Measured on the bundled pets: climbing with one leg stretched down, or flying up,
# reaches 0.125; hanging in the air next to the wall starts at 0.158.
WALL_GAP = 0.14
# Bright magenta left on the outline by background removal: no pet is that colour, and a clean pack has 2 such
# pixels at most.
PINK_RIM_PIXELS = 20
RIM_WIDTH = 7
# A fainter rim in the colour of the backdrop. Only a LOOK: a pet can be green or blue itself. An outline drawn in
# that colour has it all the way through, a leftover only in the outermost pixel - so that pixel is compared with
# the one right inside it. Dark pixels do not count, nobody sees the tint there.
# Leftovers run from faint to strong without a gap, so there is no measured line between them: the faintest rim
# somebody noticed by eye was 0.22, and this stays a little below it.
BACKDROPS = ("magenta", "green", "blue")
RIM_ALPHA = 60
RIM_TINT = 12
RIM_BRIGHT = 90
RIM_SHARE = 0.15
# Green mixed into pink hair, skin or fur turns olive, not green: red may be this much above green. Clean frames
# stay below 0.04 with it; at 20 golden fur starts to count.
RIM_OLIVE = 10
BACKGROUND_OPAQUE = 0.5
# thumb.py leaves no empty border and hits its size exactly; this much off is still fine to look at.
PICTURE_BORDER = 0.05
PICTURE_SIZE_OFF = 0.1


def known_states() -> set[str]:
    return set(re.findall(r'^pub const [A-Z]+: &str = "(\w+)";', STATES_RS.read_text(encoding="utf-8"), re.M))


def supported_spec() -> int:
    found = re.search(r"^pub const SUPPORTED_SPEC: u32 = (\d+);", MANIFEST_RS.read_text(encoding="utf-8"), re.M)
    if not found:
        sys.exit(f"no SUPPORTED_SPEC found in {MANIFEST_RS}")
    return int(found[1])


def known_fields() -> dict[str, dict[str, str]]:
    """Field name -> Rust type per struct, read from the engine's source so there is no second list to keep up to date."""
    out = {}
    source = MANIFEST_RS.read_text(encoding="utf-8")
    for name, body in re.findall(r"^pub struct (\w+) \{\n(.*?)^\}", source, re.M | re.S):
        fields, flattened = {}, []
        for attrs, field, kind in re.findall(r"((?:^\s+#\[.*\]\n)*)^\s+pub (\w+): (.+),$", body, re.M):
            renamed = re.search(r'rename = "(\w+)"', attrs)
            if "flatten" in attrs:
                flattened.append(kind)
            else:
                fields[renamed[1] if renamed else re.sub(r"_(\w)", lambda m: m[1].upper(), field)] = kind
        out[name] = (fields, flattened)
    if not {"Manifest", "StateSpec", "VariantSpec"} <= out.keys():
        sys.exit(f"cannot read the field names from {MANIFEST_RS}")
    return {
        name: fields | {k: v for inner in flattened for k, v in out[inner][0].items()}
        for name, (fields, flattened) in out.items()
    }


def type_error(value, kind: str) -> str | None:
    """What the engine wants instead, or None when it accepts the value. Structs inside are checked on their own."""
    if m := re.fullmatch(r"Option<(.+)>", kind):
        return None if value is None else type_error(value, m[1])
    if m := re.fullmatch(r"Vec<(.+)>", kind):
        if not isinstance(value, list):
            return "a list, [ ... ]"
        wrong = next((e for v in value if (e := type_error(v, m[1]))), None)
        return wrong and f"a list where each one is {wrong}"
    if m := re.fullmatch(r"\[(.+); (\d+)\]", kind):
        if not isinstance(value, list) or len(value) != int(m[2]) or any(type_error(v, m[1]) for v in value):
            return f"a list of {m[2]}, each one {TYPE_NAMES[m[1]]}"
        return None
    if kind not in TYPE_NAMES:
        return None if isinstance(value, dict) else "a group of settings, { ... }"
    if kind == "String":
        ok = isinstance(value, str)
    elif kind == "bool":
        ok = isinstance(value, bool)
    elif kind == "f32":
        ok = isinstance(value, (int, float)) and not isinstance(value, bool)
    else:
        ok = isinstance(value, int) and not isinstance(value, bool) and value >= 0
    return None if ok else TYPE_NAMES[kind]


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
        self.rims: dict[str, list[tuple[float, str]]] = {}

    def check(self) -> None:
        self.read_frames()
        self.read_manifest()
        self.check_images()
        self.check_picture()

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
                self.looks.append(f"{state}: not a state the engine plays (docs/pet-pack-spec.md section 2.1)")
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
        if wrong := type_error(self.spec, "Manifest"):
            self.errors.append(f"pet.json: must be {wrong}")
            self.spec = {}
            return
        self.check_fields("pet.json", self.spec, fields["Manifest"])
        if self.spec.get("spec") is not None and self.spec["spec"] > supported_spec():
            self.errors.append(
                f'pet.json: "spec" is {self.spec["spec"]}, the engine refuses anything above {supported_spec()}'
            )
        accent = self.spec.get("accent")
        if accent is not None and not HEX_COLOR.fullmatch(accent):
            self.errors.append(f'pet.json: "accent" must look like "#C8925A", not {accent!r} - the engine ignores it')
        self.check_mouth()
        for state, s in self.spec.get("states", {}).items():
            variants = {v: files for (st, v), files in self.groups.items() if st == state}
            if not variants:
                self.errors.append(f"pet.json {state}: has settings but no frames")
                continue
            self.check_fields(f"pet.json {state}", s, fields["StateSpec"])
            if state in LIFTED and s.get("procedural") is False:
                self.errors.append(f'pet.json {state}: "procedural": false keeps the pet on the ground')
            listed = {}
            for v in s.get("variants", []):
                if "id" not in v:
                    self.errors.append(f'pet.json {state}: a variant has no "id" - the engine refuses the whole pack')
                    continue
                self.check_fields(f"pet.json {label(state, str(v['id']))}", v, fields["VariantSpec"])
                if "id" in v:
                    listed[v["id"].lower()] = v
            for vid in listed.keys() - variants.keys():
                self.errors.append(f"pet.json {label(state, vid)}: has settings but no frames")
            for vid, files in variants.items():
                self.check_counts(state, vid, s, listed.get(vid, {}), len(files))

    def check_fields(self, where: str, spec: dict, known: dict[str, str]) -> None:
        """Reports what the engine cannot read and drops the wrong types, so the checks after this can rely on them."""
        for name, value in list(spec.items()):
            if name not in known:
                self.errors.append(f'{where}: the engine does not read "{name}" (misspelled, or not a setting)')
            elif wrong := type_error(value, known[name]):
                self.errors.append(f'{where}: "{name}" must be {wrong}, not {value!r} - the engine refuses the whole pack')
                del spec[name]
            elif name == "states":
                for state in [s for s, v in value.items() if not isinstance(v, dict)]:
                    self.errors.append(f"{where} {state}: must be a group of settings, {{ ... }}")
                    del value[state]

    def check_mouth(self) -> None:
        mouth = self.spec.get("mouth")
        if mouth is None:
            self.looks.append('no "mouth": snacks are eaten off the ground')
            return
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
        value = own.get("heightRatio")
        value = s.get("heightRatio") if value is None else value
        return defaults.get(state, 1.0) if value is None else value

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
            if state == "climb":
                self.check_wall(label(state, variant), frames)
        for colour, found in self.rims.items():
            share, worst = max(found)
            names = ", ".join(name for _, name in sorted(found, key=lambda x: x[1]))
            self.looks.append(
                f"{colour} rim left by background removal? {len(found)} frames, worst {worst} "
                f"({share:.0%} of the outline): {names}"
            )

    def check_wall(self, where: str, frames: list[tuple[Path, Image.Image]]) -> None:
        away = [f"{f.stem} ({gap:.0%})" for f, im in frames if (gap := wall_gap(im)) > WALL_GAP]
        if away:
            self.looks.append(
                f"{where}: part of the body is far from the wall on the right (share of the height): {', '.join(away)}"
            )

    def open_frame(self, f: Path) -> Image.Image | None:
        with Image.open(f) as raw:
            alpha = raw.convert("RGBA").getchannel("A")
        a = np.asarray(alpha)
        border = np.concatenate([a[0], a[-1], a[:, 0], a[:, -1]])
        if (border > ALPHA_NOISE).mean() > BACKGROUND_OPAQUE:
            self.errors.append(f"{f.name}: the background is not transparent")
            return None
        if not (a > ALPHA_NOISE).any():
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
        else:
            share, colour = max(zip(backdrop_rims(im), BACKDROPS))
            if share >= RIM_SHARE:
                self.rims.setdefault(colour, []).append((share, f.stem))
        return im

    def check_picture(self) -> None:
        """The settings page fits the whole picture into a box, empty border included."""
        picture, standing = self.folder / thumb.OUT, self.folder / thumb.SOURCE
        if not standing.exists():
            return
        with Image.open(standing) as raw:
            idle = raw.convert("RGBA")
        idle_box = thumb.character_box(idle)
        if idle_box is None:
            return
        im, box, where = idle, idle_box, f"no {thumb.OUT}, so picking a pet shows {standing.name}"
        problems = []
        if picture.exists():
            with Image.open(picture) as raw:
                im = raw.convert("RGBA")
            box, where = thumb.character_box(im), thumb.OUT
            if box is None:
                self.errors.append(f"{thumb.OUT}: empty picture")
                return
            # A standing frame smaller than that is not enlarged.
            wanted = min(thumb.MAX_SIDE, max(idle_box[2] - idle_box[0], idle_box[3] - idle_box[1]))
            if abs(max(im.size) / wanted - 1) > PICTURE_SIZE_OFF:
                problems.append(f"{im.width}x{im.height}, the long side should be about {wanted}")
        left, top, right, bottom = box
        borders = {
            "left": left / im.width, "top": top / im.height,
            "right": 1 - right / im.width, "bottom": 1 - bottom / im.height,
        }
        if max(borders.values()) > PICTURE_BORDER:
            sizes = ", ".join(f"{side} {share:.0%}" for side, share in borders.items())
            problems.append(f"empty border ({sizes}), the pet may look small or off to one side")
        if problems:
            self.looks.append(f"{where}: {'; '.join(problems)} - run scripts/art/thumb.py")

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


def backdrop_rims(im: Image.Image) -> list[float]:
    """For each of BACKDROPS: how much more of the outermost pixels has that tint than of the pixels right inside."""
    pad = 2
    solid = ImageOps.expand(im.getchannel("A").point(lambda a: 255 * (a > RIM_ALPHA)), pad)
    shrunk = solid.filter(ImageFilter.MinFilter(3))
    layers = [np.asarray(m)[pad:-pad, pad:-pad] > 0 for m in (solid, shrunk, shrunk.filter(ImageFilter.MinFilter(3)))]
    outermost, next_to_it = layers[0] & ~layers[1], layers[1] & ~layers[2]
    if not next_to_it.any():
        return [0.0] * len(BACKDROPS)
    r, g, b = np.moveaxis(np.asarray(im)[..., :3].astype(int), 2, 0)
    out = []
    purple = np.minimum(r, b)
    for tinted in (
        (purple - g > RIM_TINT) & (purple > RIM_BRIGHT),
        (g - b > RIM_TINT) & (g - r > -RIM_OLIVE) & (g > RIM_BRIGHT),
        (b - np.maximum(r, g) > RIM_TINT) & (b > RIM_BRIGHT),
    ):
        out.append(float(tinted[outermost].mean() - tinted[next_to_it].mean()))
    return out


def wall_gap(im: Image.Image) -> float:
    """How far the top, middle or bottom third stays from the rightmost pixel, whichever is furthest."""
    solid = np.asarray(im.getchannel("A")) > 128
    if not solid.any():
        return 0.0
    solid = solid[np.ix_(solid.any(1), solid.any(0))]
    gaps = np.where(solid.any(1), solid[:, ::-1].argmax(1), solid.shape[1]) / len(solid)
    return float(max(third.min() for third in np.array_split(gaps, 3) if third.size))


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
