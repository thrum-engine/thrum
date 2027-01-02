"""The page that a release ends with: what was tried, what the owner decides, and what they run."""

from html import escape
from pathlib import Path
import re
import shlex
import subprocess

from sdk_release_source import ROOT, SETTINGS, section

# What each undecided name means to somebody who has to choose it, and what speaks for which choice.
QUESTIONS = {
    "engine": ("The crate that games name", "A name in the registry is for ever. In a game's code it is thrum whatever it is called here."),
    "starter": ("The crate that people install", "It brings the command, which is thrum whatever the crate is called."),
    "licence": ("The licence", "What goes out under it stays so for ever. MIT OR Apache-2.0, as the user chooses, is what Rust and wgpu "
                "have, and it adds a grant of patents."),
    "holder": ("Who holds the copyright", "The name in the licence text, in every copy."),
    "home": ("The public repository", "An organisation of its own keeps this repository's old links working."),
    "author": ("Who makes the public commits", "One name and an address nobody can write to, both shown for ever."),
}

STYLE = """
:root { color-scheme: light dark; --ink: #1d2433; --soft: #5a6478; --line: #d9dee8; --paper: #fbfcfe; --box: #eef1f7; --good: #1c7a4a; --wait: #9a5b00 }
@media (prefers-color-scheme: dark) { :root { --ink: #e6eaf2; --soft: #9aa5b8; --line: #2e3646; --paper: #131722; --box: #1c2230; --good: #5fd39a; --wait: #f0b45a } }
body { font: 16px/1.55 -apple-system, "Segoe UI", sans-serif; color: var(--ink); background: var(--paper); margin: 0 }
main { max-width: 58rem; margin: 0 auto; padding: 3rem 1.25rem 5rem }
h1 { font-size: 2rem; margin: 0 } h2 { font-size: 1.25rem; margin: 2.75rem 0 .5rem } p { max-width: 44rem }
.state { font-weight: 600; margin: .4rem 0 0 } .ready { color: var(--good) } .trial { color: var(--wait) }
table { border-collapse: collapse; width: 100%; font-variant-numeric: tabular-nums; font-size: .94rem }
th { text-align: left; color: var(--soft); font-weight: 500 } td, th { padding: .4rem .9rem .4rem 0; border-bottom: 1px solid var(--line); vertical-align: top }
td.n, th.n { text-align: right; white-space: nowrap } code, pre { font: .86rem/1.5 ui-monospace, Menlo, monospace }
pre { background: var(--box); padding: .8rem 1rem; border-radius: 8px; white-space: pre-wrap; overflow-wrap: anywhere } .wide { overflow-x: auto } li { margin: .3rem 0 }
.drawn { display: grid; grid-template-columns: repeat(auto-fill, minmax(13rem, 1fr)); gap: .9rem; margin: 1rem 0 }
figure { margin: 0 } figure img { width: 100%; aspect-ratio: 16 / 10; object-fit: cover; border-radius: 6px; display: block }
figcaption { color: var(--soft); font-size: .86rem; margin-top: .25rem }
"""


def works_in(slug):
    """Whether the work itself is done in the public repository, so that a release is a tag in it."""
    said = subprocess.run(["git", "remote", "get-url", "origin"], cwd=ROOT, text=True, capture_output=True).stdout.strip()
    return bool(re.fullmatch(rf"(git@github\.com:|(ssh|https)://([^/@]+@)?github\.com/){re.escape(slug)}(\.git)?/?", said, re.IGNORECASE))


def of_the_owner(tree, author):
    """The repositories in the account of whoever makes the commits that the public pages lead to, by their addresses."""
    account = re.search(r"<(?:\d+\+)?([^@<>]+)@", author)[1]
    link = re.compile(rf"https://github\.com/{re.escape(account)}/[\w.-]*\w", re.IGNORECASE)
    pages = [*tree.glob("*.md"), *(tree / "docs").rglob("*.md")]
    return sorted({address.removesuffix(".git") for page in pages for address in link.findall(page.read_text())})


def commands(release):
    """What the owner runs, in the order that never names a file which is not out: a sentence and the lines for each step.
    A trial says what it will be for the release itself, whose files are not the trial's."""
    names, version = release.names, release.version
    slug = names.home.removeprefix("https://github.com/")
    folder = ROOT / "release" if release.trial else release.options.to
    first = not (folder / "public/.git").is_dir() if release.trial else release.last is None
    here = shlex.quote(str(folder.relative_to(ROOT) if folder.is_relative_to(ROOT) else folder))
    public, out = f"{here}/public", f"{here}/{version}"
    steps = []
    if release.trial:
        steps.append((f"Settle the names in `{SETTINGS}`, give the changelog its section, commit both on `main` and make the files that go out. "
                      "It ends with a page like this one, and nothing is sent.", [f"./dev release {version}"]))
    private = f"gh api --method PUT repos/{slug}/private-vulnerability-reporting"
    if works_in(slug):
        made_from = "main" if release.trial else release.made_from
        steps.append(("The version is a tag on the commit that it was made from." + (" And people can report a fault in private." if first else ""),
                      ["git push origin main", f"git tag v{version} {made_from}", *([private] if first else [])]))
        public = "."
    elif first:
        steps.append(("The public repository is made, with its one commit, and people can report a fault there in private. `gh auth status` says whose "
                      "account this is. An organisation is made by hand before, at https://github.com/account/organizations/new.",
                      [f"gh repo create {slug} --public --source {public} --remote origin --push",
                       private]))
    else:
        steps.append(("The public repository gets its commit.", [f"git -C {public} push origin main"]))
    steps += [("The downloads go beside it, before anything names them.",
               [f"git{'' if public == '.' else f' -C {public}'} push origin v{version}",
                f"gh release create v{version} --repo {slug} --verify-tag --title 'Thrum {version}' --notes-file {out}/notes.md {out}/downloads/*"]),
              ("The crates go to the registry, which keeps them for ever. It wants a confirmed mail address and takes a token from "
               "https://crates.io/settings/tokens with the scope " + ("`publish-new`" if first else "`publish-update`")
               + f", for {names.engine} and {names.starter} alone and for a few days. `cargo login` asks for it and `cargo logout` forgets it.",
               ["cargo login",
                *(f"cargo publish --no-verify --manifest-path {out}/crates/{name}/Cargo.toml" for name in (names.engine, names.starter)),
                "cargo logout"]),
              ("Then try it as everybody will, in a folder outside this repository.",
               [f"cargo install {names.starter}", "thrum new hello && cd hello && thrum run"])]
    return steps


def megabytes(size):
    return f"{size / 1e6:.1f} MB" if size > 1e5 else f"{size / 1e3:.0f} KB"


def before(release):
    """The sizes of the last release's files, by what they are."""
    file = release.options.to / str(release.last) / "release.txt"
    if not file.is_file():
        return {}
    return {line.split()[1]: int(line.split()[2]) for line in file.read_text().splitlines() if line.startswith("part ")}


def tidy(text):
    return re.sub(r"`([^`]+)`", r"<code>\1</code>", escape(text))


# What each picture beside the page shows, in the order a person meets them.
PICTURES = {"first.png": "The first picture of a new game", "templates/platformer.png": "platformer", "templates/top-down.png": "top-down",
            "templates/3d.png": "3d", "templates/3d-empty.png": "3d-empty", "templates/first-person.png": "first-person",
            "templates/stealth.png": "stealth", "templates/multiplayer.png": "multiplayer", "templates/soundscape.png": "soundscape",
            "chrome-3d-person.png": "3d, exported to Chrome",
            "phone.png": "On the iPhone simulator"}


def drawn(folder):
    """The pictures that the stranger's games drew."""
    shown = [f"<figure><img src='{name}' alt=''><figcaption>{said}</figcaption></figure>" for name, said in PICTURES.items() if (folder / name).is_file()]
    return f"<div class=drawn>{''.join(shown)}</div>" if shown else ""


def table(head, rows, numbers=()):
    cell = lambda tag, at, text: f"<{tag}{' class=n' if at in numbers else ''}>{text}</{tag}>"
    line = lambda tag, row: "<tr>" + "".join(cell(tag, at, text) for at, text in enumerate(row)) + "</tr>"
    return f"<div class=wide><table>{line('th', head)}{''.join(line('td', row) for row in rows)}</table></div>"


def write(release, tried):
    """Write the page and the notes, and return what the terminal says."""
    names, version = release.names, release.version
    said = section((release.tree / "CHANGELOG.md").read_text(), version) or ""
    home = f"{names.home}/blob/v{version}/book/"
    (release.out / "notes.md").write_text(
        f"```sh\ncargo install {names.starter}\nthrum new starboard\n```\n\nIn a game you have, write `{names.engine} = \"={version}\"` in `Cargo.toml` and run "
        f"any `thrum` command. It fetches what it needs from the files below, which are not meant to be downloaded by hand.\n\n{said.replace('](book/', f']({home}')}\n")
    parts = [f"<h1>Thrum {escape(version)}</h1>"]
    if release.trial:
        parts.append("<p class='state trial'>A trial. No registry takes these files.</p>")
    else:
        parts.append("<p class='state ready'>Ready to go out. Nothing has left this Mac.</p>")
    revision = subprocess.run(["git", "log", "-1", "--format=%h %s", release.made_from], cwd=ROOT, text=True, capture_output=True).stdout.strip()
    parts.append(f"<p>Made from <code>{escape(revision)}</code>{' and what is saved and in no commit yet' if release.unsaved else ''}. The public "
                 f"repository has it as <code>{release.commit[:12]}</code> in <code>{escape(str(release.public))}</code>.</p>")
    theirs = [address for address in of_the_owner(release.tree, names.author) if address.lower() != names.home.lower()]
    if names.undecided or theirs:
        parts.append("<h2>What you decide</h2>")
    if names.undecided:
        rows = [(f"<b>{escape(QUESTIONS[name][0])}</b>", f"<code>{escape(str(getattr(names, name)))}</code>", tidy(QUESTIONS[name][1])) for name in names.undecided]
        parts.append(f"<p>Each is a line in <code>{SETTINGS}</code>, and nothing else has to change. Take a name out of "
                     "<code>undecided</code> there once it is settled. <code>./dev release</code> makes no real release before that list is empty.</p>"
                     + table(["", "Now it says", "What to know"], rows))
    if theirs:
        shown = "".join(f"<li><a href='{escape(address)}'>{escape(address)}</a></li>" for address in theirs)
        parts.append("<p>The book leads to these repositories in your own account, and the tool carries the book. Each has to be public on "
                     f"the day. If one is to move, move it before: a version that is out names the old place for ever.</p><ul>{shown}</ul>")
    lines = []
    for sentence, step in commands(release):
        lines.append(f"<li>{tidy(sentence)}<pre>{escape(chr(10).join(step))}</pre></li>")
    parts.append(("<h2>What you run on the day</h2>" if release.trial else "<h2>What you run</h2>") + f"<ol>{''.join(lines)}</ol>")
    parts.append(f"<p>A version that turns out bad is hidden from new games with <code>cargo yank --version {version} {names.engine}</code>. Games that have it keep "
                 "working. Then make the next one: nothing can be sent twice under one number.</p>")
    if tried:
        parts.append("<h2>What was tried</h2><p>From an empty account on this Mac, with these files. The registry, the downloads and Rust came over the "
                     "loopback, so the times are without the network's.</p>" + table(["", "What came of it", "Time", "Load"], [
                         (tidy(row["what"]), tidy(row["came"]), f"{row['seconds']:.1f} s" if row.get("seconds") is not None else "", row["load"]) for row in tried], (2, 3)) + drawn(release.out))
    else:
        parts.append("<h2>What was tried</h2><p>Nothing: this trial was made with <code>--untried</code>.</p>")
    old = before(release)
    rows = []
    for name, size in release.sizes.items():
        kind = name.removeprefix(f"thrum-{version}-").split(".tar")[0]
        last = megabytes(old[kind]) if kind in old else ""
        rows.append((f"<code>{escape(name)}</code>", megabytes(size["bytes"]), megabytes(size["raw"]), last))
    parts.append("<h2>The files</h2>" + table(["", "Packed", "Unpacked", f"In {release.last}" if old else ""], rows, (1, 2, 3)))
    held = max(release.notices.values(), default=0)
    parts.append("<h2>What was looked for in them</h2><ul>"
                 + "".join(f"<li>{tidy(line)}</li>" for line in [
                     f"Every one of {len(release.frozen):,} source files is as it was frozen, in the crate and in the public repository, and there is no other.",
                     "No file names a person's home folder or a private mail address, or is one that only the owner may use.",
                     f"Everybody whose work is in it has a notice: {held} packages in the program that holds most. None asks for a game's source.",
                     "No advisory speaks against a crate in it" + (", as far as this Mac knows." if release.trial else "."),
                     "No page of it leads to something that is not there, or speaks of our own plans.",
                 ]) + "</ul>")
    parts.append("<h2>How long it took</h2>" + table(["", "Time", "Load"], [(escape(step["name"]), f"{step['seconds']:.0f} s", step["load"]) for step in release.record.steps], (1, 2)))
    page = f"<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content='width=device-width'><title>Thrum {escape(version)}</title><style>{STYLE}</style><main>{''.join(parts)}</main></html>\n"
    (release.out / "index.html").write_text(page)
    said = [f"Thrum {version} is {'tried' if tried else 'packed'}. Open {release.out / 'index.html'}"]
    if not release.trial:
        said.append("Nothing has left this Mac. These lines send it:")
        said += [f"    {line}" for _, step in commands(release) for line in step]
    return "\n".join(said)
