"""Work of others inside the engine's own crates, and the notice that goes out with each: `.config/ported.toml`.

Cargo knows nothing of an algorithm that somebody wrote again in Rust, so nothing that asks Cargo misses its notice."""

import re
import subprocess
import tomllib

LIST = ".config/ported.toml"
LICENCE = re.compile(r"licen[sc]e", re.IGNORECASE)
# Texts that a program chooses from for the packages of others, and no notice of ours.
TEXTS = "crates/thrum-engine/licences/"


def works(root):
    return tomllib.loads((root / LIST).read_text())["work"]


def check(root, known=None):
    """The notices that are not where the list says, and those in our crates that it says nothing of."""
    listed = works(root)
    if known is None:
        said = subprocess.run(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "crates", "tools"],
                              cwd=root, text=True, capture_output=True, check=True).stdout.split("\0")
    else:
        said = (name for name in known if name.startswith(("crates/", "tools/")))
    notices = {name for name in said if LICENCE.search(name.rpartition("/")[2]) and not name.startswith(TEXTS)
               and name.rpartition(".")[2] not in ("rs", "py") and (root / name).is_file()}
    unknown = sorted(notices - {work["notice"] for work in listed})
    return absent(listed, root) + [f"{name} is a notice, and {LIST} does not say of whose work" for name in unknown]


def absent(works, root):
    """The notices that do not lie in a copy of the source."""
    wrong = []
    for work in works:
        notice = root / work["notice"]
        if not notice.is_file() or work["line"] not in notice.read_text():
            wrong.append(f"{work['notice']} does not say \"{work['line']}\", and {', '.join(work['in'])} has the work of {work['of']}")
        wrong += [f"{LIST} names {folder}, which is no package" for folder in work["in"] if not (root / folder / "Cargo.toml").is_file()]
    return wrong


def lost(works, name, text, folders):
    """What the notices of a program say nothing of, though it has a crate with that work in it."""
    return [f"{name} has no notice for {work['of']}, whose work is in {' and '.join(sorted(folders & set(work['in'])))}"
            for work in works if folders & set(work["in"]) and work["line"] not in text]
