"""What the site tells of Thrum itself: how far it is, what comes next, and the log.

The state of each ambition is the table in the repository's README.md, and the order of what comes next is the roadmap's.
progress.toml adds a visitor's words to both and is refused when it names something else than they do, so the site can't
say one thing and the repository another. An entry of the log is a Markdown file in log/, named by its day, its place in
that day and its address: 2026-12-26-3-one-sky.md is the third of 26 December, at log/one-sky/.
"""
from datetime import date, datetime, time, timedelta, timezone
import html
from pathlib import Path
import posixpath
import re
import struct
import sys
import tomllib

SITE = Path(__file__).resolve().parent
ROOT = SITE.parent
FACTS = tomllib.loads((SITE / "facts.toml").read_text())
ADDRESS = FACTS["address"] + FACTS["base"]
sys.path.insert(0, str(ROOT / "scripts"))
import sdk_site  # noqa: E402 -- sys.path updated above for scripts modules

NAME = re.compile(r"(\d{4}-\d\d-\d\d)-(\d+)-([a-z0-9-]+)\.md")
FIGURE = re.compile(r'^!\[([^\]\n]+)\]\(([^)\s]+)(?: "([^"\n]+)")?\)$', re.M)


def esc(text):
    return html.escape(str(text), quote=True)


def spoken(day):
    return f"{day.day} {day:%B %Y}"


def link(url, folder, up):
    """Where a link written in a file of the repository's `folder` leads on the site, or in the repository on the web."""
    if url.startswith(ADDRESS):
        return up + url[len(ADDRESS):]
    if re.match(r"[a-z]+:|#", url):
        return url
    path, _, place = url.partition("#")
    path, place = posixpath.normpath(posixpath.join(folder, path)), f"#{place}" if place else ""
    if not (ROOT / path).exists():
        sys.exit(f"{folder} links to {url}, and there is no {path}")
    if path.startswith("book/") and path.endswith(".md"):
        page = path[:-3] if path != "book/README.md" else "book/index"
        return f"{up}{page}.html{place}"
    if (entry := NAME.fullmatch(path.removeprefix("site/log/"))) and path.startswith("site/log/"):
        return f"{up}log/{entry[3]}/{place}"
    if path.startswith(("site/log/", "site/looks/")):
        return up + path.removeprefix("site/")
    return f"{FACTS['repository']}/{'tree' if (ROOT / path).is_dir() else 'blob'}/main/{path}{place}"


def linked(markdown, folder, up):
    return re.sub(r"(?<!!\[)(?<=\]\()([^)\s]+)(?=\))", lambda found: link(found[1], folder, up), markdown)


def line(markdown, folder, up):
    """One line of a repository's page, such as a cell of a table, as the site shows it."""
    return sdk_site.inline(linked(markdown, folder, up))


# ---------------------------------------------------------------------------
# How far it is, and what comes next


def section(path, heading):
    text = (ROOT / path).read_text()
    if f"\n## {heading}\n" not in text:
        sys.exit(f"{path} has no part called {heading}, which the site shows")
    return text.split(f"\n## {heading}\n", 1)[1].split("\n## ", 1)[0]


def progress(text=None, ahead=None, words=None):
    """The day of the README's table, its ambitions, and what comes next, each with the words of progress.toml."""
    text = section("README.md", "Where it stands") if text is None else text
    ahead = section("docs/plans/ROADMAP.md", "Now") if ahead is None else ahead
    words = tomllib.loads((SITE / "progress.toml").read_text()) if words is None else words
    day = re.search(r"\bon (\d+ [A-Z][a-z]+ \d{4})\b", text)
    rows = [sdk_site.cells(row) for row in re.findall(r"^\| *\d+\. .*$", text, re.M)]
    if not day or not rows or any(len(row) != 4 for row in rows):
        sys.exit("README.md no longer says under Where it stands how far each ambition is, in a table with its day")
    ambitions = [dict(zip(("name", "state", "today", "missing"), [re.sub(r"^\d+\. ", "", row[0]), *row[1:]])) for row in rows]
    items = re.findall(r"^### \d+\. (.+)$", ahead, re.M)
    same("README.md", [ambition["name"] for ambition in ambitions], "ambition", [each["name"] for each in words["ambition"]])
    same("docs/plans/ROADMAP.md", items, "next", [each["item"] for each in words["next"]])
    return day[1], [ambition | more for ambition, more in zip(ambitions, words["ambition"])], words["next"]


def commands():
    """The commands that take somebody to a running game, which are those of the README."""
    found = re.search(r"^```sh\n(.*?)^```", section("README.md", "Make a game"), re.M | re.S)
    if not found:
        sys.exit("README.md shows no commands under Make a game")
    return found[1].splitlines()


def same(page, there, kind, here):
    if there != here:
        lost = [name for name in there if name not in here] + [name for name in here if name not in there]
        what = f"They differ in: {'; '.join(lost)}" if lost else "They differ in their order"
        sys.exit(f"site/progress.toml has other [[{kind}]] than {page}. {what}. Write what a visitor should read there")


# ---------------------------------------------------------------------------
# The log


def extent(path):
    """How wide and high a picture is: a WebP from its first bytes, and a drawing in SVG as its first line says."""
    if path.suffix == ".svg":
        return tuple(int(size) for size in re.search(r'^<svg [^>]*width="(\d+)" height="(\d+)"', path.read_text()).groups())
    head = path.read_bytes()[:30]
    kind = head[12:16]
    if kind == b"VP8X":
        return tuple(1 + int.from_bytes(head[at:at + 3], "little") for at in (24, 27))
    if kind == b"VP8L":
        bits = int.from_bytes(head[21:25], "little")
        return 1 + (bits & 0x3FFF), 1 + (bits >> 14 & 0x3FFF)
    if kind == b"VP8 ":
        return tuple(size & 0x3FFF for size in struct.unpack("<HH", head[26:30]))
    sys.exit(f"{path} is no WebP picture")


def poster(file):
    """The picture that stands for a figure: itself, and for a film the WebP of the same name."""
    return f"{file[:-4]}.webp" if file.endswith(".mp4") else file


def figure(alt, file, caption, up, folder="log", eager=False):
    """A picture, or a film that waits for somebody to start it, with its poster beside it as a WebP of the same name."""
    path = SITE / folder / file
    still = path.with_name(poster(file))
    for needed in (path, still):
        if not needed.is_file():
            sys.exit(f"site/{folder} has no {needed.name}")
    width, height = extent(still)
    here = f"{up}{folder}/"
    if path.suffix == ".mp4":
        shown = (f'<video src="{here}{file}" poster="{here}{still.name}" width="{width}" height="{height}" controls muted loop '
                 f'playsinline preload="none" aria-label="{esc(alt)}"></video>')
    else:
        how = "" if eager else ' loading="lazy" decoding="async"'
        shown = f'<img src="{here}{file}" width="{width}" height="{height}" alt="{esc(alt)}"{how}>'
    said = f"\n<figcaption>{sdk_site.inline(caption)}</figcaption>" if caption else ""
    return f"<figure>{shown}{said}</figure>"


def body(markdown, up):
    """An entry's Markdown below its title. A picture or a film stands in a line of its own."""
    out, at = [], 0
    for found in FIGURE.finditer(markdown):
        out += [sdk_site.render(linked(markdown[at:found.start()], "site/log", up))[1], figure(*found.groups(), up)]
        at = found.end()
    out.append(sdk_site.render(linked(markdown[at:], "site/log", up))[1])
    return "\n".join(part for part in out if part)


def log(folder=SITE / "log"):
    """The entries, the newest first."""
    entries = []
    for path in folder.glob("*.md"):
        name = NAME.fullmatch(path.name)
        title, _, markdown = path.read_text().partition("\n")
        first = re.match(r"\s*([^\n#!|`-][^\n]*(?:\n[^\n]+)*)", markdown)
        shown = FIGURE.search(markdown)
        if not name or not title.startswith("# ") or not first or not shown:
            sys.exit(f"{path.name} is no entry of the log. It is named like 2026-12-26-3-one-sky.md, begins with its title and "
                     "a paragraph that says what changed, and has a picture or a film")
        entries.append({
            "day": date.fromisoformat(name[1]), "place": int(name[2]), "slug": name[3], "title": title[2:].strip(),
            "first": " ".join(first[1].split()), "markdown": markdown, "alt": shown[1], "still": poster(shown[2]),
        })
    entries.sort(key=lambda entry: (entry["day"], entry["place"]), reverse=True)
    for kind in ("slug", "title"):
        if len({entry[kind] for entry in entries}) != len(entries):
            sys.exit(f"Two entries of the log have one {kind}")
    if len({(entry["day"], entry["place"]) for entry in entries}) != len(entries):
        sys.exit("Two entries of the log have one place in one day")
    return entries


def feed(entries):
    """The log as an Atom feed, each entry whole. An entry's hour only keeps the order of its day."""
    def when(entry):
        return (datetime.combine(entry["day"], time(tzinfo=timezone.utc)) + timedelta(minutes=entry["place"])).strftime("%Y-%m-%dT%H:%M:%SZ")

    items = "\n".join(f"""<entry>
<title>{html.escape(entry['title'])}</title>
<link href="{ADDRESS}log/{entry['slug']}/"/>
<id>{ADDRESS}log/{entry['slug']}/</id>
<published>{when(entry)}</published>
<updated>{when(entry)}</updated>
<content type="html">{html.escape(body(entry['markdown'], ADDRESS), quote=False)}</content>
</entry>""" for entry in entries)
    return f"""<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xml:lang="en">
<title>Thrum’s log</title>
<subtitle>What changed in the engine, as it is built</subtitle>
<link href="{ADDRESS}log/"/>
<link rel="self" type="application/atom+xml" href="{ADDRESS}log/feed.xml"/>
<id>{ADDRESS}log/</id>
<updated>{when(entries[0])}</updated>
<author><name>The people and agents who build Thrum</name></author>
{items}
</feed>
"""
