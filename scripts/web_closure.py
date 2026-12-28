"""Check a linked game binary before wasm-bindgen removes its function names."""
import argparse
from collections import Counter
import hashlib
from pathlib import Path
import re
import sys

# Count named functions, including monomorphizations retaining a type from this crate.
SPATIAL = {"thrum_asset_gpu", "thrum_sim3d", "thrum_dynamics3d", "thrum_land", "thrum_land_gpu", "thrum_nav",
           "thrum_nav_overlay", "thrum_npc", "thrum_animation", "thrum_deformables", "thrum_scenery"}
LAKES = {"thrum_water", "thrum_water_model", "thrum_sea", "thrum_sea_model", "thrum_rain_model"}
SKY = {"thrum_clouds"}
BASE = {"thrum_game", "thrum_render"}
PROFILES = {
    "flat": (BASE, SPATIAL | LAKES | SKY | {"thrum_cloud_model"}),
    "indoor": (BASE, LAKES | SKY | {"thrum_cloud_model"}),
    "weather": (BASE | SKY, LAKES),
    "water": (BASE | {"thrum_water"}, SKY),
    "both": (BASE | SKY | {"thrum_water"}, set()),
}
# Rust v0 encodes the byte length before an identifier. A reference to
# 17thrum_water_model must never also count as 11thrum_water.
CRATES = BASE | SPATIAL | LAKES | SKY | {"thrum_cloud_model", "thrum_cli", "thrum_cook", "thrum_link"}
IDENTIFIER = re.compile(rb"(?:^|[^a-z_])(" + b"|".join(
    name.encode() for name in sorted(CRATES, key=len, reverse=True)) + rb")(?![a-z_])")


class Reader:
    def __init__(self, data):
        self.data = memoryview(data)
        self.at = 0

    def __bool__(self):
        return self.at < len(self.data)

    def byte(self):
        if not self:
            raise ValueError("truncated section header")
        self.at += 1
        return self.data[self.at - 1]

    def count(self):
        value = 0
        for shift in range(0, 35, 7):
            byte = self.byte()
            if shift == 28 and byte >= 16:
                raise ValueError("invalid u32 LEB128")
            value |= (byte & 127) << shift
            if byte < 128:
                return value
        raise ValueError("invalid count")

    def blob(self):
        length = self.count()
        start = self.at
        self.at += length
        if self.at > len(self.data):
            raise ValueError("truncated Wasm section")
        return self.data[start:self.at]

    def sections(self):
        while self:
            yield self.byte(), Reader(self.blob())


def symbols(data):
    """Read the function name map (subsection 1), ignoring all data and debug sections."""
    if data[:8] != b"\0asm\1\0\0\0":
        raise ValueError("expected a linked Wasm v1 module")
    seen = set()
    for kind, body in Reader(memoryview(data)[8:]).sections():
        if kind != 0 or body.blob() != b"name":
            continue
        for which, names in body.sections():
            if which != 1:
                continue
            for _ in range(names.count()):
                index = names.count()
                if index in seen:
                    raise ValueError("duplicate function name index")
                seen.add(index)
                yield index, bytes(names.blob())
            if names:
                raise ValueError("trailing bytes in function name map")
    if not seen:
        raise ValueError("no named functions, use the linked .wasm before wasm-bindgen")


def check(data, profile):
    required, absent = PROFILES[profile]
    counts = Counter()
    total = 0
    for _, symbol in symbols(data):
        total += 1
        counts.update({name.decode() for name in IDENTIFIER.findall(symbol)})
    errors = [f"missing {name}" for name in sorted(required - counts.keys())]
    for name in sorted((absent | {"thrum_cli", "thrum_cook", "thrum_link"}) & counts.keys()):
        errors.append(f"{name} references = {counts[name]}")
    return total, counts, errors


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("profile", choices=PROFILES)
    parser.add_argument("module", type=Path)
    args = parser.parse_args()
    try:
        data = args.module.read_bytes()
        total, counts, errors = check(data, args.profile)
    except (OSError, ValueError) as error:
        print(f"{args.module}: {error}", file=sys.stderr)
        return 1
    print(args.profile, args.module, hashlib.sha256(data).hexdigest(), total, "named functions")
    print(" ".join(f"{key}={counts[key]}" for key in sorted(CRATES)))
    for error in errors:
        print(error, file=sys.stderr)
    return int(bool(errors))


if __name__ == "__main__":
    sys.exit(main())
