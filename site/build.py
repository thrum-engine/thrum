#!/usr/bin/env python3
"""Build Thrum's website into one folder of plain files.

    python3 site/build.py [--out target/site] [--games target/site-games]
    python3 site/games.py                  # exports the games first, where any are missing
    python3 site/serve.py                  # serves the folder as GitHub Pages would

What the site says once is in facts.toml, the showcase in games.toml, the words of the pages in pages/, the log in log/
and the book in book. How far Thrum is comes from the repository's README.md and its roadmap (story.py). Pictures, films
and fonts are copied as they are. The games are the folders that `site/games.py` wrote; one that is missing stops the
build and is named. The same input gives the same bytes.
"""
import argparse
import gzip
import html
import json
from pathlib import Path
import re
import shutil
from string import Template
import sys
import tempfile
import tomllib
from urllib.parse import unquote, urlsplit

SITE = Path(__file__).resolve().parent
ROOT = SITE.parent
sys.path.insert(0, str(ROOT / "scripts"))
import sdk_book  # noqa: E402 -- sys.path updated above for site and scripts modules
import sdk_site  # noqa: E402 -- sys.path updated above for site and scripts modules
import story  # noqa: E402 -- sys.path updated above for site and scripts modules
from story import ADDRESS, FACTS, esc  # noqa: E402 -- sys.path updated above for site and scripts modules

# Where each part of the book begins: its name and its first chapter.
PARTS = [
    ("Start", "install.md"), ("The heart of a game", "sprites.md"), ("Places in 3D", "scenes3d.md"),
    ("People and things that move", "figures.md"), ("Run it, test it, show it", "run.md"),
    ("Light, weather and feel", "effects.md"), ("Look inside with an agent", "tools.md"),
    ("Together", "multiplayer.md"), ("Sound, shipping and the rest", "sound.md"),
]
# The film of the first page and the picture of the last reason: what each shows, its file in looks/ and its caption.
FILM = ("A figure in a cloak walks and jumps on an island of blocks. One line of Rust after another is changed under the picture, and each "
        "time the game changes with it: the sun sinks, the camera steps back, the red walls turn blue, haze comes up and the trees turn yellow.",
        "change.mp4", "The clock starts when the file is saved and stops at the first picture that shows it. The film pauses for a moment as the "
        "new code is taken over. An M3 Max that was building other things too, 26 December 2026.")
KEEP = ("A figure in a cloak on an island by the sea, and under it a list of three changes: a jump from 8 to 10.5, the haze of the sky "
        "and the strength of a light. Each has a button Undo and a button Keep, and the line of source that it came from.",
        "keep.webp", "Three things tuned by hand while the game ran. Keep writes each into the line that is named beside it.")
WIDTHS = (800, 1600)  # Every picture stands beside itself in these widths, as <name>-800.webp.


def read(name):
    return (SITE / name).read_text()


def words(text):
    """A line of ours with `code` in it."""
    return re.sub(r"`([^`]+)`", r"<code>\1</code>", html.escape(text, quote=False))


def megabytes(count):
    size = count / 1e6
    return f"{size:.0f}" if size >= 10 else f"{size:.1f}"


# ---------------------------------------------------------------------------
# The games


def sent(path):
    """The bytes a file costs a visitor: GitHub sends what gains by it as gzip."""
    raw = path.read_bytes()
    return min(len(raw), len(gzip.compress(raw, 6, mtime=0)))


def games(folder, some=False):
    found = tomllib.loads(read("games.toml"))["game"]
    missing = [game["slug"] for game in found if not (folder / game["slug"] / "index.html").is_file()]
    if missing and some:
        print(f"left out: {', '.join(missing)}")
        found = [game for game in found if game["slug"] not in missing]
    elif missing:
        sys.exit(f"{folder} lacks {', '.join(missing)}. Run python3 site/games.py {' '.join(missing)}")
    for game in found:
        here = folder / game["slug"]
        game["files"] = sorted(path for path in here.rglob("*") if path.is_file() and not path.name.startswith("."))
        if game["kind"] == "scene":
            start = scene_start(here)
        else:
            start = [path for path in game["files"] if path.name != "source.zip"]
        game["bytes"] = sum(sent(path) for path in start)
        game["unpacked"] = sum(path.stat().st_size for path in start)
        game["film"] = (SITE / "films" / f"{game['slug']}.mp4").is_file()
        game["source_bytes"] = (here / "source.zip").stat().st_size if "demo" in game else 0
    return found


def scene_start(folder):
    """What a release page fetches before its first picture. Its own list of sizes says which files those are."""
    page = json.loads(re.search(r'<script id="release" type="application/json">(.*?)</script>',
                                (folder / "index.html").read_text())[1])
    start = json.loads((folder / page["sizes"]).read_text())["start"]
    return [folder / name for name in start] + [folder / "index.html"]


# ---------------------------------------------------------------------------
# The parts that pages share


def source_link(path):
    return f"{FACTS['repository']}/tree/main/{path}" if path else ""


def shell(*, title, at, body, about, here="", scripts=(), kind="", head="", top=True, shown=None, up=None):
    """A page at the address `at`. `shown` is the picture that a link to it shows, and else it is the site's own."""
    up = "../" * at.count("/") if up is None else up
    links = [("play/", "Play", "play"), ("why/", "Why", "why"), ("progress/", "How far", "progress"), ("log/", "Log", "log"),
             ("book/", "Book", "book"), (FACTS["repository"], "Source", "source")]
    nav = "\n".join(
        f'<a href="{esc(url if url.startswith("http") else up + url)}"{" aria-current=page" if name == here else ""}>{text}</a>'
        for url, text, name in links)
    header = f"""<header class="top">
<a class="name" href="{up or './'}">Thrum</a>
<nav aria-label="The site">
{nav}
</nav>
</header>"""
    loads = "\n".join(f'<script type="module" src="{up}{name}"></script>' for name in scripts)
    kind = kind or ("" if here == "book" else "middle")  # The book uses the whole width, and other pages a column in the middle.
    image, wide, high, alt = shown or ("card.jpg", 1200, 630, FACTS["card"])
    return f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<title>{esc(title)}</title>
<meta name="description" content="{esc(about)}">
<link rel="canonical" href="{ADDRESS}{esc(at)}">
<meta property="og:type" content="website">
<meta property="og:site_name" content="Thrum">
<meta property="og:title" content="{esc(title)}">
<meta property="og:description" content="{esc(about)}">
<meta property="og:url" content="{ADDRESS}{esc(at)}">
<meta property="og:image" content="{ADDRESS}{image}">
<meta property="og:image:width" content="{wide}">
<meta property="og:image:height" content="{high}">
<meta property="og:image:alt" content="{esc(alt)}">
<meta name="twitter:card" content="summary_large_image">
<meta name="twitter:title" content="{esc(title)}">
<meta name="twitter:description" content="{esc(about)}">
<meta name="twitter:image" content="{ADDRESS}{image}">
<meta name="theme-color" content="#fbfcfc" media="(prefers-color-scheme: light)">
<meta name="theme-color" content="#0e1316" media="(prefers-color-scheme: dark)">
<link rel="icon" href="{up}icon.svg" type="image/svg+xml">
<link rel="alternate" href="{up}log/feed.xml" type="application/atom+xml" title="Thrum’s log">
<link rel="preload" href="{up}fonts/source-serif-4-latin-wght-normal.woff2" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="{up}style.css">
{head}{loads}
</head>
<body{f' class="{kind}"' if kind else ''}>
<a class="skip" href="#main">Skip to the page</a>
{header if top else ''}
{body.replace('%TOP%', header)}
<footer>
<nav aria-label="The rest of the site">
<a href="{up}limits/">Limits and speed</a> <a href="{up}credits/">Credits</a> <a href="{up}log/feed.xml">Feed of the log</a>
<a href="{esc(FACTS['repository'])}/issues">Tell us something</a> <a href="{up}llms.txt">llms.txt</a>
</nav>
<p>{esc(FACTS['licence']['line'])} This site counts nobody and loads nothing from anywhere else.</p>
</footer>
</body>
</html>
"""


def picture(name, up, alt, sizes, eager=False):
    """A picture of ours in the widths it has."""
    wide = [width for width in (*WIDTHS, 2560) if (SITE / "pictures" / f"{name}-{width}.webp").is_file()]
    if not wide:
        sys.exit(f"site/pictures has no {name}-800.webp. site/pictures.py makes the widths from a picture")
    listed = ", ".join(f"{up}pictures/{name}-{width}.webp {width}w" for width in wide)
    how = 'fetchpriority="high"' if eager else 'loading="lazy" decoding="async"'
    return (f'<picture><img src="{up}pictures/{name}-{wide[min(1, len(wide) - 1)]}.webp" srcset="{listed}" sizes="{sizes}" '
            f'width="1600" height="900" alt="{esc(alt)}" {how}></picture>')


def stage(game, up, cover):
    """The picture that becomes the game. What went wrong stands under it, where it hides nothing of a film."""
    film = f' data-film="{up}films/{game["slug"]}.mp4"' if game["film"] else ""
    watch = f' <a href="{up}films/{game["slug"]}.mp4">Watch a film of it</a> instead.' if game["film"] else ""
    return f"""<div class="stage" data-game="{up}games/{game['slug']}/index.html" data-title="{esc(game['title'])}"{film}>
{picture(game['slug'], up, game['picture'], '100vw', eager=True)}
<div class="cover">
{cover}
</div>
</div>
<div class="controls"><button class="whole" type="button">Full screen</button><button class="stop" type="button">Stop</button></div>
<p class="told" role="status"></p><noscript><p class="told">This needs JavaScript.{watch}</p></noscript>"""


def play_button(game, text=""):
    text = text or ("Watch" if game["kind"] == "scene" else "Play")
    return f'<button class="play" type="button"><span>{text} <small>{megabytes(game["bytes"])} MB</small></span></button>'


# With no script a button does nothing, so there is none.
NO_BUTTON = "<noscript><style>button.play { display: none; }</style></noscript>\n"


def cards(chosen, up, shapes):
    out = []
    for game, shape in zip(chosen, shapes):
        sizes = f"(min-width: 48rem) {90 if shape == 'wide' else 45}vw, 100vw"
        keys = ", ".join(key for key, _ in game["keys"])
        out.append(f"""<li{f' class="{shape}"' if shape else ''}><a href="{up}play/{game['slug']}/">
<span class="shot">{picture(game['slug'], up, game['picture'], sizes)}</span>
<strong>{esc(game['title'])}</strong>
<span class="line">{words(game['line'])}</span>
<span class="size">{megabytes(game['bytes'])} MB. {esc(keys) if keys != 'Nothing' else 'No keys, only watch'}</span>
</a></li>""")
    return f'<ul class="games">\n{chr(10).join(out)}\n</ul>'


# ---------------------------------------------------------------------------
# Pages


def commands():
    lines = "\n".join('<b aria-hidden="true">$ </b>' + re.sub(r"https:\S+", r"<span>\g<0></span>", esc(line)) for line in story.commands())
    return f'<pre><code>{lines}</code></pre>\n<p>{esc(FACTS["start"]["note"])}</p>'


def words_of(name, **values):
    return Template(read(f"pages/{name}")).substitute(repository=FACTS["repository"], **values)


def rust(path, function):
    """A function of the repository as it stands there, so that the site shows no code that is gone."""
    found = re.search(rf"^(?:///[^\n]*\n)*(?:pub )?fn {function}\b.*?^}}", (ROOT / path).read_text(), re.M | re.S)
    if not found:
        sys.exit(f"{path} has no function {function}, which the site shows")
    return f'<pre><code class="language-rust">{sdk_site.highlight(found[0], "rust")}</code></pre>'


def standing(state):
    return f'<span class="state {state.split()[0].strip(",").lower()}">{esc(state)}</span>'


def first_page(found, entries):
    by = {game["slug"]: game for game in found}
    hero = found[0]
    chosen = [by[slug] for slug in ("long-corridor", "rollaway", "evenfall") if slug in by]
    day, ambitions, _ = story.progress()
    rows = "\n".join(f'<li><a href="progress/#a{at}">{esc(each["name"])}</a> {standing(each["state"])}</li>'
                     for at, each in enumerate(ambitions, 1))
    body = words_of(
        "first.html",
        stage=stage(hero, "", f"""<h1>{esc(FACTS['sentence'])}</h1>
<div class="act">{play_button(hero, 'Watch the squall come in')}
<a class="play other" href="play/">Play a game</a></div>"""),
        change=read("pages/change.html").replace("$film", story.figure(*FILM, "", "looks")),
        games=cards(chosen, "", ["wide", "", ""]), count=count(sum(game["kind"] != "scene" for game in found)), commands=commands(),
        far=f'<ol class="far">\n{rows}\n</ol>', day=day, changed=listed(entries[:3], "log/", 3))
    return shell(title="Thrum, a game engine in Rust", at="", body=body, about=FACTS["about"], scripts=["play.js"], top=False,
                 head=NO_BUTTON)


def why_page():
    body = words_of(
        "why.html", rule=rust("crates/thrum-cli/templates/3d/src/rules.rs", "fall_in"), exchange=read("pages/exchange.html"),
        chip=read("pages/chip.html"), keep=story.figure(*KEEP, "../", "looks"))
    return shell(title="What we are building, and why. Thrum", at="why/", body=body, here="why",
                 about="Thrum is a game engine for people and AI agents who make a game together. Four reasons to build it, and who does.")


def progress_page():
    day, ambitions, ahead = story.progress()
    aims = []
    for at, each in enumerate(ambitions, 1):
        see = " ".join(f'<li><a href="{esc(story.link(url, "", "../"))}">{esc(said)}</a></li>' for said, url in each["see"])
        still = ""
        if "picture" in each:
            width, height = story.extent(SITE / each["picture"])
            still = (f'\n<img src="../{esc(each["picture"])}" width="{width}" height="{height}" alt="" loading="lazy" decoding="async">')
        aims.append(f"""<section class="aim" id="a{at}" aria-labelledby="a{at}-name">
<div>
<h2 id="a{at}-name"><span>{at}</span> {esc(each['name'])}</h2>
{standing(each['state'])}{still}
</div>
<div>
<p class="after">{words(each['after'])}</p>
<h3>True today</h3>
<p>{story.line(each['today'], '', '../')}.</p>
<h3>Missing</h3>
<p>{story.line(each['missing'], '', '../')}.</p>
<h3>See for yourself</h3>
<ul class="see">{see}</ul>
</div>
</section>""")
    items = "\n".join(f"<li><strong>{esc(each['title'])}</strong> {words(each['words'])}</li>" for each in ahead)
    body = words_of("progress.html", day=day, aims="\n".join(aims), ahead=items)
    return shell(title="How far it is. Thrum", at="progress/", body=body, here="progress",
                 about=f"Thrum held against its nine ambitions on {day}: what is true, what is missing, and what comes next.")


def listed(entries, up, level):
    """Entries as a list, each with its picture, its day, its title and its first paragraph."""
    out = []
    for entry in entries:
        width, height = story.extent(SITE / "log" / entry["still"])
        first = sdk_site.inline(re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", entry["first"]))
        out.append(f"""<li><a href="{up}{entry['slug']}/">
<span class="shot"><img src="{up}{entry['still']}" width="{width}" height="{height}" alt="" loading="lazy" decoding="async"></span>
<time datetime="{entry['day']}">{story.spoken(entry['day'])}</time>
<h{level}>{esc(entry['title'])}</h{level}>
<span class="line">{first}</span>
</a></li>""")
    return f'<ol class="entries">\n{chr(10).join(out)}\n</ol>'


def log_page(entries):
    body = words_of("log.html", entries=listed(entries, "", 2))
    return shell(title="What changed. Thrum", at="log/", body=body, here="log",
                 about="Thrum is built in public: what changed, with a picture, a film or a number, and what went wrong.")


def entry_page(entry, newer, older):
    links = [f'<a rel="{rel}" href="../{other["slug"]}/"><span>{said}</span>{esc(other["title"])}</a>'
             for other, rel, said in ((older, "prev", "Before this"), (newer, "next", "After this")) if other]
    body = f"""<main id="main" class="entry">
<article>
<p class="day"><a href="../">Log</a>, <time datetime="{entry['day']}">{story.spoken(entry['day'])}</time></p>
<h1>{esc(entry['title'])}</h1>
{story.body(entry['markdown'], '../../')}
</article>
<nav class="pager" aria-label="Entries beside this one">{''.join(links)}</nav>
</main>"""
    still = SITE / "log" / entry["still"]  # A drawing is no picture for a link, so such an entry has the site's own.
    about = sdk_site.plain(re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", entry["first"]))
    return shell(title=f"{entry['title']}. Thrum", at=f"log/{entry['slug']}/", body=body, here="log", about=about,
                 shown=None if still.suffix == ".svg" else (f"log/{entry['still']}", *story.extent(still), entry["alt"]))


def count(number):
    return ["none", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"][number]


def showcase(found):
    shapes = ["wide"] + ["", ""] * ((len(found) - 1) // 2) + (["wide"] if len(found) % 2 == 0 else [])
    body = f"""<main id="main" class="part" style="padding-top: 1rem">
<h1 style="font-size: clamp(2rem, 1.4rem + 2vw, 3.2rem); margin: 1rem 0 .4rem">Play something</h1>
<p>{count(sum(game["kind"] != "scene" for game in found)).capitalize()} games, and a coast to watch. They run in the page, on your
own graphics chip. Each is fetched when you press its button and not before, and its first start can take some seconds more.
They were last checked in {esc(FACTS['checked']['browser'])}. A browser that can’t draw them shows a film.</p>
{cards(found, '../', shapes)}
</main>"""
    return shell(title="Play. Thrum", at="play/", body=body, here="play", about="Games made with Thrum, to play in the page.")


def game_page(game, following):
    up = "../../"
    keys = "\n".join(f"<dt>{esc(key)}</dt><dd>{esc(does)}</dd>" for key, does in game["keys"])
    source = (f'<p><a href="{esc(source_link(game["source"]))}">Read its source</a>, in <code>{esc(game["source"])}</code>.</p>'
              if game["source"] else "")
    archive = (f'<p><a href="{up}games/{game["slug"]}/source.zip">Take its source</a>, {megabytes(game["source_bytes"])} MB: all it takes to '
               'run it and to change it, under MIT or Apache 2.0.</p>' if "demo" in game else "")
    note = f"<p>{esc(game['note'])}</p>" if game.get("note") else ""
    body = f"""<main id="main">
<div>
{stage(game, up, play_button(game))}
</div>
<div class="text">
<div>
<h1>{esc(game['title'])}</h1>
<p>{words(game['line'])}</p>
{note}
{source}{archive}
<p>{megabytes(game['bytes'])} MB come over the line and unpack to {megabytes(game['unpacked'])} MB. The first start can take some seconds more,
while your browser makes ready to draw it. Your browser keeps all of it for a while.</p>
</div>
<dl class="keys">
{keys}
</dl>
</div>
<p class="next"><a href="../{following['slug']}/">Next: {esc(following['title'])}</a></p>
</main>"""
    return shell(title=f"{game['title']}. Thrum", at=f"play/{game['slug']}/", body=body, here="play",
                 about=game["line"].replace("`", ""), scripts=["play.js"], kind="game", head=NO_BUTTON,
                 shown=(f"pictures/{game['slug']}-1600.webp", 1600, 900, game["picture"]))


def tables(markdown):
    return sdk_site.render(markdown)[1]


def limits_page():
    rendered = sdk_site.render((ROOT / "book/not-built.md").read_text())[1]
    asked = len(re.findall(r"<tr><td>", rendered))
    body = words_of("limits.html", rows=asked, numbers=tables(read("pages/numbers.md")))
    return shell(title="Limits and speed. Thrum", at="limits/", body=body, here="limits",
                 about="What you would miss first in Thrum, and how fast it is, as measured.")


def credits_page(found):
    rows = "\n".join(f'<tr><td><a href="../play/{game["slug"]}/">{esc(game["title"])}</a></td><td>{esc(game["made"])}</td></tr>'
                     for game in found)
    body = words_of("credits.html", rows=rows, licence=esc(FACTS["licence"]["line"]))
    return shell(title="Credits. Thrum", at="credits/", body=body, about="Who made what is seen and heard on this site.")


def missing_page():
    base = FACTS["base"]
    body = f"""<main id="main" class="plain">
<h1>There is nothing at this address</h1>
<p>Capitals matter here, so look at them first. Otherwise the <a href="{base}">first page</a>, the
<a href="{base}play/">games</a> and the <a href="{base}book/">book</a> are where they were.</p>
</main>"""
    return shell(title="Not found. Thrum", at="", up=base, body=body, about="There is nothing at this address.")


# ---------------------------------------------------------------------------
# The book


def contents(chapters, current):
    out = []
    begins = {file: name for name, file in PARTS}
    unknown = set(begins) - {file for file, _, _ in chapters}
    if unknown:
        sys.exit(f"site/build.py begins a part of the book with {', '.join(sorted(unknown))}, which is no chapter")
    for file, title, _ in chapters:
        if file in begins:
            out.append(f"{'</ol>' if out else ''}<h2>{esc(begins[file])}</h2><ol>")
        page = file[:-3] + ".html"
        out.append(f'<li><a href="{page}"{" aria-current=page" if file == current else ""}>{sdk_site.inline(title)}</a></li>')
    return f"""<nav class="contents" aria-label="The book">
<div class="search" data-root="">
<input type="search" aria-label="Search the book" placeholder="Search the book" autocomplete="off" spellcheck="false">
<ul class="found" aria-live="polite"></ul>
</div>
<details><summary>All chapters</summary>
{chr(10).join(out)}</ol>
</details>
</nav>"""


def book_page(title, body, chapters, current, pager="", about=""):
    page_name = current[:-3] + ".html" if current else ""
    file = current or "llms.txt"
    alternate = f'<link rel="alternate" type="text/markdown" href="{esc(file)}">\n' if current else ""
    page = f"""<div class="book">
{contents(chapters, current)}
<main id="main">
<article>
{body}
</article>
{pager}
</main>
</div>"""
    # With no script nothing opens the contents on a wide screen, so their own handle stays.
    alone = ("<noscript><style>.contents summary { display: list-item !important; } .search { display: none; }</style></noscript>\n")
    return shell(title=title if "Thrum" in title else f"{title}. Thrum", at=f"book/{page_name}", body=page, here="book", scripts=["book.js"], about=about,
                 head=alternate + alone)


def sections(file, title, markdown):
    """A chapter cut at its headings, for the search: page, anchor, chapter, heading and plain words."""
    body = sdk_site.render(markdown)[1]
    parts = re.split(r'<h([2-6]) id="([^"]*)">(.*?)<a class="anchor".*?</h\1>', body, flags=re.S)
    def plain(part):
        return re.sub(r"\s+", " ", html.unescape(re.sub(r"<[^>]+>", " ", part))).strip()
    page = file[:-3] + ".html"
    found = [[page, "", title, title, plain(re.sub(r"<h1>.*?</h1>", "", parts[0]))]]
    for at in range(1, len(parts), 4):
        _, anchor, heading, text = parts[at:at + 4]
        found.append([page, anchor, title, re.sub(r" ([.,:;)?])", r"\1", plain(heading)), plain(text)])
    return found


def book(out):
    chapters = sdk_book.chapters()
    folder = out / "book"
    folder.mkdir()
    index = []
    for at, (file, name, line) in enumerate(chapters):
        source = (sdk_book.BOOK / file).read_text()
        shutil.copyfile(sdk_book.BOOK / file, folder / file)
        title = sdk_site.plain(name)
        body = sdk_site.render(source)[1]
        links = []
        if at:
            links.append(f'<a rel="prev" href="{chapters[at - 1][0][:-3]}.html"><span>Before</span>{sdk_site.inline(chapters[at - 1][1])}</a>')
        if at + 1 < len(chapters):
            links.append(f'<a rel="next" href="{chapters[at + 1][0][:-3]}.html"><span>Next</span>{sdk_site.inline(chapters[at + 1][1])}</a>')
        pager = f'<nav class="pager" aria-label="Chapters beside this one">{"".join(links)}</nav>'
        page = book_page(title, body, chapters, file, pager, sdk_site.plain(line))
        (folder / (file[:-3] + ".html")).write_text(page)
        index += sections(file, title, source)
    readme = sdk_site.render((sdk_book.BOOK / "README.md").read_text())[1]
    (folder / "index.html").write_text(book_page("Make a game with Thrum", readme, chapters, "", about=(
        "The book that teaches Thrum, a game engine in Rust: from the first rule to 2D and 3D games with light, weather, sound, saves "
        "and online play.")))
    (folder / "search.json").write_text(json.dumps(index, ensure_ascii=False, separators=(",", ":")))
    # An agent asks for these at the root. There the chapters are one folder down.
    listed = (sdk_book.BOOK / "llms.txt").read_text()
    (out / "llms.txt").write_text(re.sub(r"\]\(([a-z0-9-]+\.(?:md|txt))\)",
                                         lambda link: f"](book/{link[1]})" if link[1].endswith(".md") else link[0], listed))
    shutil.copyfile(sdk_book.BOOK / "llms-full.txt", out / "llms-full.txt")


# ---------------------------------------------------------------------------
# Every link leads somewhere, and nothing is loaded from another site


def check(out):
    base, wrong, anchors, asked = FACTS["base"], [], {}, []
    for page in sorted(out.rglob("*.html")):
        name = page.relative_to(out).as_posix()
        if name.startswith("games/"):
            continue
        text = page.read_text()
        anchors[name] = set(re.findall(r'\bid="([^"]+)"', text))
        for tag, attribute, link in re.findall(r'<(\w+)[^>]*?\b(href|src|srcset|data-game|data-film)="([^"]*)"', text):
            links = [part.split()[0] for part in link.split(",")] if attribute == "srcset" else [link]
            for each in map(html.unescape, links):
                if each.startswith(ADDRESS):
                    asked.append((name, "/" + each[len(ADDRESS):]))
                    continue
                if re.match(r"[a-z]+:", each):
                    if tag not in ("a",):
                        wrong.append(f"{name} loads {each} from another site")
                    continue
                asked.append((name, each))
        # A tag may hold two links, and the pattern above finds only the first.
        for each in re.findall(r'\b(?:srcset|data-film|poster)="([^"]*)"', text):
            asked += [(name, part.split()[0]) for part in each.split(",")]
        asked += [(name, "/" + each) for each in re.findall(rf'content="{re.escape(ADDRESS)}([^"]*)"', text)]
    files = {path.relative_to(out).as_posix() for path in out.rglob("*") if path.is_file()}
    for name, link in asked:
        parts = urlsplit(link)
        path = unquote(parts.path)
        if path.startswith(base):
            target = path[len(base):]
        else:
            target = (Path("/") / Path(name).parent / path).as_posix() if path else "/" + name
            target = Path(target).resolve().as_posix().lstrip("/") + ("/" if path.endswith("/") else "")
        if target in ("", "/", "./") or target.endswith("/"):
            target = target.strip("./") and target.lstrip("/") or ""
            target += "index.html"
        if target not in files:
            wrong.append(f"{name} links to {link}, and there is no {target}")
        elif parts.fragment and target in anchors and parts.fragment not in anchors[target]:
            wrong.append(f"{name} links to {link}, and {target} has no such place")
    if wrong:
        sys.exit("\n".join(sorted(set(wrong))))
    return len(asked)


def earlier(folder):
    """Whether a folder holds nothing but a site that this wrote."""
    return ((folder / "book/search.json").is_file() and (folder / "llms-full.txt").is_file()
            and not (folder / ".git").exists())


def build(out, exported, some=False):
    """Write the site beside `out` and move it into place whole, over an earlier one and nothing else."""
    out = out.resolve()
    if out.exists() and not (out.is_dir() and (earlier(out) or not any(out.iterdir()))):
        sys.exit(f"{out} already holds something that is not a site this wrote. Choose another folder with --out, or empty it")
    found = games(exported, some)
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=f".{out.name}-", dir=out.parent) as scratch:
        whole = Path(scratch) / "site"
        whole.mkdir()
        links = write(whole, found, exported)
        if out.exists():
            shutil.rmtree(out)
        whole.rename(out)
    return links


def write(out, found, exported):
    for name in ("style.css", "play.js", "book.js", "icon.svg", "card.jpg"):
        shutil.copyfile(SITE / name, out / name)
    for name in ("fonts", "pictures", "films"):
        shutil.copytree(SITE / name, out / name, ignore=shutil.ignore_patterns(".*"))
    for game in found:
        for path in game["files"]:
            to = out / "games" / game["slug"] / path.relative_to(exported / game["slug"])
            to.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, to)
    entries = story.log()
    for name in ("log", "looks"):
        shutil.copytree(SITE / name, out / name, ignore=shutil.ignore_patterns(".*", "*.md"))
    (out / "log/feed.xml").write_text(story.feed(entries))
    pages = {"index.html": first_page(found, entries), "play/index.html": showcase(found), "why/index.html": why_page(),
             "progress/index.html": progress_page(), "log/index.html": log_page(entries), "limits/index.html": limits_page(),
             "credits/index.html": credits_page(found), "404.html": missing_page()}
    for at, entry in enumerate(entries):
        newer, older = entries[at - 1] if at else None, entries[at + 1] if at + 1 < len(entries) else None
        pages[f"log/{entry['slug']}/index.html"] = entry_page(entry, newer, older)
    for at, game in enumerate(found):
        pages[f"play/{game['slug']}/index.html"] = game_page(game, found[(at + 1) % len(found)])
    for name, text in pages.items():
        (out / name).parent.mkdir(parents=True, exist_ok=True)
        (out / name).write_text(text)
    book(out)
    return check(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, default=ROOT / "target/site")
    parser.add_argument("--games", type=Path, default=ROOT / "target/site-games")
    parser.add_argument("--some", action="store_true", help="leave out the games that are not exported yet")
    args = parser.parse_args()
    links = build(args.out, args.games, args.some)
    files = [path for path in args.out.rglob("*") if path.is_file()]
    size = sum(path.stat().st_size for path in files)
    largest = max(files, key=lambda path: path.stat().st_size)
    if largest.stat().st_size >= 100e6 or size >= 1e9:
        sys.exit(f"GitHub Pages takes no file of 100 MB and no site of 1 GB: {largest.name} has "
                 f"{largest.stat().st_size / 1e6:.0f} MB, and all of it {size / 1e6:.0f}")
    print(f"{args.out}: {len(files)} files, {size / 1e6:.1f} MB, {links} links followed. Now python3 site/serve.py")


if __name__ == "__main__":
    main()
