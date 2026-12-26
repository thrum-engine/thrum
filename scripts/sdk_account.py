"""An empty account on this Mac, for whoever plays a person that installs the engine: `sdk_arrival.py`.

It has a home of its own with nothing in it, and gets the registry, the downloads and Rust itself from this Mac over the
loopback. What a person types there is what they would type."""

from contextlib import contextmanager
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import tomllib

import device_lock
from rust_compiler import CHANNEL
from sdk_publish_registry import Downloads, serve

COMPUTER = "aarch64-apple-darwin"
# A Rust that this Mac has and no release was compiled with.
OTHER = "1.99.1"


def say(text):
    print(f"{time.strftime('%H:%M:%S')}  load {os.getloadavg()[0]:4.0f}  {text}", flush=True)


class Account:
    """A person's account with nothing in it, and the commands they type."""

    def __init__(self, folder, address, rustup_home, downloads, extra=None):
        self.home, self.downloads, self.took = folder, downloads, 0.0
        cargo = folder / ".cargo"
        cargo.mkdir(parents=True)
        # Everything a person types is as it will be. Only where crates.io is differs.
        (cargo / "config.toml").write_text(
            f'[source.crates-io]\nreplace-with = "loopback"\n\n[source.loopback]\nregistry = "{address}/package/"\n')
        rustup = Path(shutil.which("rustup")).parent
        self.env = {"HOME": str(folder), "RUSTUP_HOME": str(rustup_home), "TMPDIR": str(folder / "tmp"),
                    "PATH": f"{cargo}/bin:{rustup}:/usr/bin:/bin:/usr/sbin:/sbin",
                    "THRUM_DOWNLOADS": address.removeprefix("sparse+") + "/downloads", **(extra or {})}
        if jobs := os.environ.get("CARGO_BUILD_JOBS"):
            self.env["CARGO_BUILD_JOBS"] = jobs
        (folder / "tmp").mkdir()

    @property
    def thrum(self):
        return Path(self.env.get("THRUM_HOME", self.home / ".thrum"))

    def type(self, line, folder=None, fails=False, **env):
        """Type a line, which has to end well unless it `fails`, and get what the terminal shows."""
        started = time.time()
        done = subprocess.run(line, shell=True, cwd=folder or self.home, env={**self.env, **env}, text=True,
                              stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        self.took = time.time() - started
        say(f"$ {line}   {self.took:.1f} s")
        if bool(done.returncode) != fails:
            raise SystemExit(f"it ended with {done.returncode}\n{done.stdout}")
        return done.stdout

    def has(self):
        """How large the folder of engines is."""
        return subprocess.run(["du", "-sh", self.thrum], capture_output=True, text=True).stdout.split()[0]


@contextmanager
def turn(*devices, timed=False):
    """Hold devices for commands that draw, beside others that do, or alone for one that is timed. A lock around this script
    is enough for both."""
    files = []
    try:
        for name in device_lock.DEVICES if timed and not device_lock.held() else devices:
            if name not in device_lock.held():
                taken = device_lock.take(name, 7200, timed, device_lock.TURN if name == "gpu" else None)
                if taken is None:
                    sys.exit(device_lock.UNJUDGED)
                files += taken
        yield
    finally:
        for file in files:
            file.close()


@contextmanager
def person(folders, work, other=False, extra=None):
    """An empty account beside a server that has the releases in some folders. Add to that list, and one more is out."""
    downloads = Downloads(folders)
    cargo_home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    work.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="account-", dir=work) as folder:
        folder = Path(folder)
        with serve(cargo_home, folders, downloads=downloads) as address:
            rustup_home, more = own_rustup(), dict(extra or {})
            if other:
                rustup_home = folder / "rustup"
                more["RUSTUP_DIST_SERVER"] = address.removeprefix("sparse+") + "/downloads/rust"
                # Packed once, because it is the same for every release with this Rust.
                downloads.rust = work / f"rust-{CHANNEL}"
                rust_mirror(downloads.rust, more["RUSTUP_DIST_SERVER"])
                another_rust(rustup_home)
            try:
                yield Account(folder / "home", address, rustup_home, downloads, more)
            finally:
                # What a command left running behind it, which is under this folder's own name.
                while subprocess.run(["pkill", "-f", str(folder)], check=False).returncode == 0:
                    time.sleep(0.2)


def own_rustup():
    return Path(os.environ.get("RUSTUP_HOME", Path.home() / ".rustup"))


def another_rust(home):
    """An own folder for rustup that has one Rust, and not the right one."""
    (home / "toolchains").mkdir(parents=True)
    name = f"{OTHER}-{COMPUTER}"
    subprocess.run(["cp", "-Rc", own_rustup() / "toolchains" / name, home / "toolchains"], check=True)
    (home / "settings.toml").write_text(f'version = "12"\ndefault_toolchain = "{name}"\n\n[overrides]\n')


# The parts of Rust that somebody needs: for the Mac, and to make a game for Chrome and the iPhone.
PACKED = [*((name, COMPUTER) for name in ("rustc", "cargo", "rust-std", "clippy-preview", "rustfmt-preview")), ("rust-src", "*"),
          *(("rust-std", target) for target in ("wasm32-unknown-unknown", "aarch64-apple-ios", "aarch64-apple-ios-sim"))]
KNOWN = {target for _, target in PACKED}


def rust_mirror(folder, address):
    """What Rust's own server has of the release's compiler, packed again from the one on this Mac."""
    rust = own_rustup() / "toolchains" / f"{CHANNEL}-{COMPUTER}"
    manifest = (rust / "lib/rustlib/multirust-channel-manifest.toml").read_text()
    packages = tomllib.loads(manifest)["pkg"]
    dist = folder / "dist"
    if not dist.is_dir():
        say(f"packing Rust {CHANNEL} as its server has it, once")
        dist.mkdir(parents=True)
        for package, target in PACKED:
            component = package if target == "*" else f"{package}-{target}"
            name = f"{component}-{CHANNEL}"
            # The folder inside carries the target for the standard library alone.
            inner = component if package == "rust-std" else package
            with subprocess.Popen(["xz", "-6", "-T0", "-c"], stdin=subprocess.PIPE,
                                  stdout=(dist / f"{name}.tar.xz").open("wb")) as xz:
                with tarfile.open(fileobj=xz.stdin, mode="w|") as tar:
                    def text(path, value):
                        entry = tarfile.TarInfo(f"{name}/{path}")
                        entry.size = len(value)
                        tar.addfile(entry, io.BytesIO(value.encode()))
                    listed = (rust / f"lib/rustlib/manifest-{component}").read_text()
                    files = [line.split(":", 1)[1] for line in listed.splitlines()]
                    for parent in sorted({str(parent) for path in files for parent in Path(inner, path).parents}):
                        entry = tarfile.TarInfo(f"{name}/{parent}")
                        entry.type, entry.mode = tarfile.DIRTYPE, 0o755
                        tar.addfile(entry)
                    text("rust-installer-version", "3")
                    text("components", inner + "\n")
                    text(f"{inner}/manifest.in", listed)
                    for path in files:
                        tar.add(rust / path, f"{name}/{inner}/{path}")
    kept = ['manifest-version = "2"', f'date = "{tomllib.loads(manifest)["date"]}"']
    for package, says in packages.items():
        # A package that this Mac has no use for still needs its table of targets.
        kept += [f"[pkg.{package}]", f'version = {json.dumps(says["version"])}', f"[pkg.{package}.target]"]
        for target, what in says.get("target", {}).items():
            if target not in KNOWN:
                continue
            component = package if target == "*" else f"{package}-{target}"
            file = dist / f"{component}-{CHANNEL}.tar.xz"
            here = file.is_file()
            kept += [f'[pkg.{package}.target."{target}"]', f"available = {str(here or package == 'rust').lower()}"]
            if here:
                digest = hashlib.sha256(file.read_bytes()).hexdigest()
                url = f"{address}/dist/{file.name}"
                kept += [f'url = "{url}"', f'hash = "{digest}"', f'xz_url = "{url}"', f'xz_hash = "{digest}"']
            elif package == "rust":
                kept += ['url = ""', 'hash = ""']
            for role in ("components", "extensions"):
                for part in what.get(role, []):
                    if part["target"] in KNOWN:
                        kept += [f'[[pkg.{package}.target."{target}".{role}]]', f'pkg = "{part["pkg"]}"',
                                 f'target = "{part["target"]}"']
    whole = tomllib.loads(manifest)
    kept.append("[renames]")
    kept += [f'{name} = {{ to = "{where["to"]}" }}' for name, where in whole["renames"].items()]
    kept.append("[profiles]")
    kept += [f"{name} = {json.dumps(parts)}" for name, parts in whole["profiles"].items()]
    said = "\n".join(kept) + "\n"
    channel = dist / f"channel-rust-{CHANNEL}.toml"
    channel.write_text(said)
    digest = hashlib.sha256(said.encode()).hexdigest()
    channel.with_name(channel.name + ".sha256").write_text(f"{digest}  {channel.name}\n")
