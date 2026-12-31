"""Shared paths, constants and digest/load helpers for render2d scripts."""

import hashlib
import os
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parent.parent
EXTENTS = ((1920, 1080), (3456, 2234))
SPRITES = "sprites"
TONE = "display-referred tone encode"
PRESENT = "V1 surface present"
CPU = ("tick_cpu_ns", "extract_cpu_ns", "upload_cpu_ns", "encode_cpu_ns", "render_cpu_ns", "wall_ns")
PASSES = (SPRITES, TONE, PRESENT)


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def digest(path):
    with path.open("rb") as data:
        return hashlib.file_digest(data, "sha256").hexdigest()


def load():
    return {"averages": list(os.getloadavg()), "logical_cpus": os.cpu_count(),
            "processes": subprocess.check_output(["ps", "-A", "-r", "-o", "pcpu=,comm="],
                                                 encoding="utf-8", errors="replace").splitlines()[:12]}


