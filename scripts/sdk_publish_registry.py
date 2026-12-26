"""A registry of crates on this Mac alone, and beside it the files that a release has its crates fetch.

It has every released crate of one or more folders, and other people's crates as Cargo's cache of crates.io has them. It
takes a crate from `cargo publish` too, if it is given a folder for that, so that the owner's own commands can be tried."""

from contextlib import contextmanager
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import re
import struct
import tarfile
import threading
import time
import tomllib


def crates_cache(cargo_home):
    registries = cargo_home / "registry"
    # Cargo's sparse crates.io index. Ignore custom registries in the maker's cache.
    for index in sorted((registries / "index").glob("index.crates.io-*")):
        archives = registries / "cache" / index.name
        if archives.is_dir():
            return index / ".cache", archives
    raise RuntimeError("Cargo's sparse crates.io cache is missing")


def index_path(name):
    if len(name) < 3:
        return f"{len(name)}/{name}"
    if len(name) == 3:
        return f"3/{name[0]}/{name}"
    return f"{name[:2]}/{name[2:4]}/{name}"


def package_index(archive):
    with tarfile.open(archive, "r:gz") as tar:
        manifest = tomllib.loads(tar.extractfile(f"{archive.stem}/Cargo.toml").read().decode())
    package = manifest["package"]
    deps = []
    for target, scope in [(None, manifest), *manifest.get("target", {}).items()]:
        for section, kind in [("dependencies", "normal"), ("build-dependencies", "build"),
                              ("dev-dependencies", "dev")]:
            for alias, dependency in scope.get(section, {}).items():
                if isinstance(dependency, str):
                    dependency = {"version": dependency}
                deps.append({
                    "name": alias, "package": dependency.get("package"),
                    "req": dependency["version"], "kind": kind, "target": target,
                    "default_features": dependency.get("default-features", True),
                    "features": dependency.get("features", []), "optional": dependency.get("optional", False),
                    "registry": None,
                })
    return {
        "name": package["name"], "vers": package["version"], "deps": deps,
        "cksum": hashlib.sha256(archive.read_bytes()).hexdigest(),
        "features": {}, "features2": manifest.get("features", {}), "v": 2,
        "yanked": False, "rust_version": package.get("rust-version"), "links": package.get("links"),
    }


class Downloads:
    """The `downloads` folders of some releases, Rust's own server beside them, and what may happen to a file on its way."""

    def __init__(self, releases):
        self.releases, self.rust = releases, None
        # A part of a name, and "damaged" or "stopped" for what happens to that file.
        self.fault = None
        # When the last byte of each file left.
        self.sent = {}

    def send(self, handler, name):
        places = [release / "downloads" / name for release in self.releases]
        if self.rust:
            places.append(self.rust / name.removeprefix("rust/"))
        file = next((place for place in places if place.is_file()), None)
        if not file or ".." in name:
            handler.send_error(404)
            return
        size = file.stat().st_size
        fault = self.fault[1] if self.fault and self.fault[0] in name else None
        handler.send_response(200)
        handler.send_header("Content-Length", str(size))
        handler.end_headers()
        left = size // 2 if fault == "stopped" else size
        with file.open("rb") as data:
            while left and (block := data.read(min(left, 1 << 20))):
                left -= len(block)
                if fault == "damaged" and not left:
                    block = block[:-1] + bytes([block[-1] ^ 1])
                handler.wfile.write(block)
        if fault == "stopped":
            handler.close_connection = True
            return
        self.sent[name] = time.time()


def as_here(versions, archives):
    """A crate's versions as a registry that has what this Mac has. One that is not here counts as yanked beside one that is and
    would do as well: a lock file may still name it, and Cargo takes the other for a new line."""
    def fits(version):
        numbers = version["vers"].split("-")[0].split("+")[0].split(".")
        first = next((at for at, number in enumerate(numbers) if number != "0"), 2)
        return tuple(numbers[:first + 1])
    here = {version["vers"] for version in versions if (archives / f"{version['name']}-{version['vers']}.crate").is_file()}
    kept = {fits(version) for version in versions if version["vers"] in here}
    for version in versions:
        version["yanked"] |= version["vers"] not in here and fits(version) in kept
    return "".join(json.dumps(version) + "\n" for version in versions).encode()


def published(body, folder):
    """Keep the crate that `cargo publish` sent, whose name and version are before it."""
    length, = struct.unpack("<I", body[:4])
    said = json.loads(body[4:4 + length])
    data = body[8 + length:]
    if struct.unpack("<I", body[4 + length:8 + length])[0] != len(data):
        raise ValueError("the crate is not as long as Cargo said")
    file = folder / f"{said['name']}-{said['vers']}.crate"
    if file.exists():
        raise ValueError(f"{file.stem} was published before, and a version is for ever")
    file.write_bytes(data)


@contextmanager
def serve(cargo_home, folders, downloads=None, takes=None):
    """The registry's address while it is there. It has the crates in a list of folders, which may grow meanwhile, and `takes`
    is one of them if crates can be published."""
    index_cache, archive_cache = crates_cache(cargo_home)

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, _format, *_args):
            pass

        def answer(self, data):
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            if downloads and self.path.startswith("/downloads/"):
                downloads.send(self, self.path.removeprefix("/downloads/"))
                return
            data = self.payload()
            if data is None:
                self.send_error(404)
                return
            self.answer(data)

        def do_PUT(self):
            if not takes or self.path != "/package/api/v1/crates/new":
                self.send_error(404)
                return
            try:
                published(self.rfile.read(int(self.headers["Content-Length"])), takes)
            except ValueError as why:
                self.answer(json.dumps({"errors": [{"detail": str(why)}]}).encode())
                return
            self.answer(b'{"warnings":{"invalid_categories":[],"invalid_badges":[],"other":[]}}')

        def payload(self):
            route = self.path.strip("/").split("/")
            if len(route) < 2 or route[0] != "package":
                return None
            if route[1:] == ["config.json"]:
                here = f"http://127.0.0.1:{self.server.server_port}/package"
                return json.dumps({"dl": f"{here}/api/{{crate}}/{{version}}", "api": here}).encode()
            if len(route) == 4 and route[1] == "api":
                name, version = route[2:]
                files = [folder / f"{name}-{version}.crate" for folder in [*folders, archive_cache]]
                return next((file.read_bytes() for file in files if file.is_file()), None)
            name = route[-1]
            if "/".join(route[1:]) != index_path(name):
                return None
            ours = [file for folder in folders for file in sorted(folder.glob(f"{name}-*.crate"))
                    if re.fullmatch(rf"{re.escape(name)}-\d[^-]*", file.stem)]
            if ours:
                return "".join(json.dumps(package_index(file)) + "\n" for file in ours).encode()
            cached = index_cache / index_path(name)
            if cached.is_file():
                return as_here([json.loads(line) for line in cached.read_bytes().split(b"\0") if line.startswith(b'{"name"')], archive_cache)
            return None

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f"sparse+http://127.0.0.1:{server.server_port}"
        finally:
            server.shutdown()
            thread.join()
