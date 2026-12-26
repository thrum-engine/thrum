"""The website: what it tells of Thrum, its builder, and the server that stands in for GitHub Pages.

`python3 scripts/test_site.py StoryTests` holds the words to the repository's own pages and builds nothing. The other tests
build the site with stand-ins for the exported games.
"""
from contextlib import redirect_stdout
import gzip
import html
import http.client
from importlib import import_module
import io
import json
from pathlib import Path
import re
import shutil
import sys
import tempfile
import threading
import tomllib
import unittest
from xml.etree import ElementTree

SITE = Path(__file__).resolve().parents[1] / "site"
sys.path.insert(0, str(SITE))
build, serve, story = import_module("build"), import_module("serve"), import_module("story")
ROOT = SITE.parent


def stand_ins(folder):
    for game in tomllib.loads((SITE / "games.toml").read_text())["game"]:
        here = folder / game["slug"]
        here.mkdir(parents=True)
        page = {"sizes": "sizes.json"}
        (here / "index.html").write_text(f'<script id="release" type="application/json">{json.dumps(page)}</script>')
        (here / "sizes.json").write_text(json.dumps({"start": {"game_bg.wasm": 4_000}}))
        if "demo" in game:
            (here / "source.zip").write_bytes(b"PK")
        (here / "game_bg.wasm").write_bytes(b"\0asm" * 1_000)


def built(folder):
    return {path.relative_to(folder).as_posix(): path.read_bytes() for path in folder.rglob("*") if path.is_file()}


class StoryTests(unittest.TestCase):
    """What the site says of Thrum is what the repository says, or it is refused."""

    def test_the_ambitions_are_those_of_the_readme(self):
        text = story.section("README.md", "Where it stands")
        day, ambitions, _ = story.progress()
        self.assertIn(f"on {day}", text)
        self.assertEqual(len(ambitions), 9)
        for each in ambitions:
            for cell in ("name", "state", "today", "missing"):
                self.assertIn(each[cell], text)
            self.assertIn(each["state"].split()[0].strip(","), ("Strong", "Under", "Begun", "Behind"))
        with self.assertRaisesRegex(SystemExit, "other .*ambition.* than README.md.*A change shows at once"):
            story.progress(text=text.replace("A change shows at once", "A change shows soon"))
        with self.assertRaisesRegex(SystemExit, "how far each ambition is"):
            story.progress(text=text.split("|", 1)[0])

    def test_what_comes_next_is_in_the_roadmaps_order(self):
        ahead = story.section("docs/plans/ROADMAP.md", "Now")
        first, second = re.findall(r"^### (\d+\. .+)$", ahead, re.M)[:2]
        with self.assertRaisesRegex(SystemExit, "ROADMAP.md. They differ in their order"):
            story.progress(ahead=ahead.replace(first, "0. -").replace(second, first).replace("0. -", second))
        with self.assertRaisesRegex(SystemExit, "Write what a visitor should read there"):
            story.progress(ahead=ahead + "\n### 99. Something new\n")

    def test_an_answer_that_the_first_page_quotes_still_stands_in_the_book(self):
        page = html.unescape((SITE / "pages/first.html").read_text())
        for asked, chapter in (("split screen", "not-built.md"), ("camera shake", "howto.md")):
            self.assertIn(f"thrum describe capabilities {asked}", page)
            row = next(line for line in (ROOT / "book" / chapter).read_text().splitlines() if line.startswith("| ") and asked in line)
            for name in re.findall(r"`([^`]+)`", row):
                self.assertIn(name, page)

    def test_the_address_is_one(self):
        """The site's address stands in facts.toml, and no file of the site or of a game on it names another."""
        host = story.FACTS["address"].removeprefix("https://")
        named = set()
        for path in SITE.rglob("*"):
            if path.is_file() and path.suffix in (".css", ".html", ".js", ".json", ".md", ".mjs", ".patch", ".py", ".rs", ".svg", ".toml", ".yml"):
                found = set(re.findall(r"[\w-]+\.github\.io", path.read_text()))
                self.assertLessEqual(found, {host}, path.relative_to(SITE))
                named |= {path.relative_to(SITE).as_posix()} if found else set()
        # Whoever publishes the site reads it in these two.
        self.assertLessEqual({"README.md", "pages.yml"}, named)

    def test_an_entry_without_a_day_or_a_picture_is_refused(self):
        with tempfile.TemporaryDirectory() as scratch:
            whole = "# A thing\n\nIt changed.\n\n![A thing](a-thing.mp4 \"Seen\")\n"
            (Path(scratch) / "2026-12-26-2-a-thing.md").write_text(whole)
            (Path(scratch) / "2026-12-26-10-later.md").write_text(whole.replace("A thing", "Later", 1))
            self.assertEqual([(entry["slug"], entry["still"]) for entry in story.log(Path(scratch))],
                             [("later", "a-thing.webp"), ("a-thing", "a-thing.webp")])
            for name, text, said in (("a-thing.md", whole, "is no entry"), ("2026-12-27-1-bare.md", "# Bare\n\nWords.\n", "is no entry"),
                                     ("2026-12-27-1-a-thing.md", whole, "one slug")):
                (Path(scratch) / name).write_text(text)
                with self.assertRaisesRegex(SystemExit, said):
                    story.log(Path(scratch))
                (Path(scratch) / name).unlink()


class SiteTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.scratch = tempfile.TemporaryDirectory()
        cls.work = Path(cls.scratch.name)
        stand_ins(cls.work / "games")
        cls.links = build.build(cls.work / "site", cls.work / "games")

    @classmethod
    def tearDownClass(cls):
        cls.scratch.cleanup()

    def test_the_same_input_gives_the_same_bytes(self):
        build.build(self.work / "again", self.work / "games")
        self.assertEqual(built(self.work / "site"), built(self.work / "again"))

    def test_only_an_empty_folder_or_an_earlier_site_is_written_over(self):
        with tempfile.TemporaryDirectory() as scratch:
            folder = Path(scratch) / "somebody's"
            kept = folder / "keep/file.txt"
            kept.parent.mkdir(parents=True)
            kept.write_text("mine")
            with self.assertRaisesRegex(SystemExit, "already holds something"):
                build.build(folder, self.work / "games")
            self.assertEqual(built(folder), {"keep/file.txt": b"mine"})
            shutil.rmtree(folder / "keep")
            build.build(folder, self.work / "games")
            (folder / "stale.html").write_text("from before")
            build.build(folder, self.work / "games")
            self.assertEqual(built(folder), built(self.work / "site"))
            # A site that somebody keeps in Git has a history beside it.
            (folder / ".git").mkdir()
            with self.assertRaisesRegex(SystemExit, "already holds something"):
                build.build(folder, self.work / "games")
            self.assertEqual([path.name for path in Path(scratch).iterdir()], [folder.name])

    def test_every_chapter_has_a_page_and_a_place_in_the_search(self):
        chapters = {file[:-3] + ".html" for file, _, _ in build.sdk_book.chapters()}
        self.assertLessEqual(chapters, {path.name for path in (self.work / "site/book").iterdir()})
        index = json.loads((self.work / "site/book/search.json").read_text())
        self.assertEqual(chapters, {section[0] for section in index})
        self.assertGreater(self.links, 1_000)

    def test_the_log_is_a_feed_too(self):
        entries = story.log()
        name = "{http://www.w3.org/2005/Atom}"
        feed = ElementTree.parse(self.work / "site/log/feed.xml").getroot()
        found = feed.findall(f"{name}entry")
        self.assertEqual([entry.findtext(f"{name}title") for entry in found], [entry["title"] for entry in entries])
        times = [entry.findtext(f"{name}updated") for entry in found]
        self.assertEqual(times, sorted(set(times), reverse=True))
        for entry in found:
            place = entry.findtext(f"{name}id").removeprefix(story.ADDRESS)
            self.assertTrue((self.work / "site" / place / "index.html").is_file())
            # A reader shows an entry away from the site, so every address in it is whole.
            self.assertNotRegex(entry.findtext(f"{name}content"), r'(?:src|href|poster)="(?!https?:)')

    def test_a_link_to_any_page_shows_a_picture(self):
        for page in (self.work / "site").rglob("*.html"):
            if "games" in page.relative_to(self.work / "site").parts:
                continue
            text = page.read_text()
            shown = re.search(r'<meta property="og:image" content="([^"]+)">', text)[1]
            self.assertTrue((self.work / "site" / shown.removeprefix(story.ADDRESS)).is_file(), page)
            for told in ("og:title", "og:description", "og:image:alt"):
                self.assertRegex(text, rf'<meta property="{told}" content="[^"]+">', page)
        card = (SITE / "card.jpg").read_bytes()
        size = re.search(rb"\xff[\xc0\xc2]..\x08(..)(..)", card, re.S)
        self.assertEqual([int.from_bytes(side) for side in size.groups()], [630, 1200])

    def test_the_first_page_is_light_and_answers_with_one_link(self):
        site = self.work / "site"
        text = (site / "index.html").read_text()
        words = sum(len(gzip.compress((site / name).read_bytes())) for name in ("index.html", "style.css", "play.js"))
        pictures = {*re.findall(r'<img src="([^"]+)"', text), *re.findall(r'poster="([^"]+)"', text)}
        fonts = (site / "fonts/source-serif-4-latin-wght-normal.woff2").stat().st_size
        self.assertLessEqual(words + fonts + sum((site / name).stat().st_size for name in pictures), 400_000)
        for page in ("why/", "progress/", "progress/#next", "log/", "play/", "limits/"):
            self.assertTrue(f'href="{page}"' in text, page)

    def test_what_cannot_be_played_is_not_called_a_game(self):
        """The coast is only watched, so no page counts it among the games."""
        games = sum(game["kind"] != "scene" for game in tomllib.loads((SITE / "games.toml").read_text())["game"])
        said = f"{build.count(games)} games"
        for page in ("index.html", "play/index.html"):
            self.assertIn(said, (self.work / "site" / page).read_text().lower())
        self.assertIn(said, story.FACTS["about"])
        self.assertIn("<span>Watch <small>", (self.work / "site/play/coast/index.html").read_text())

    def test_a_dead_link_and_a_file_of_another_site_stop_the_build(self):
        with tempfile.TemporaryDirectory() as scratch:
            page = Path(scratch) / "index.html"
            (Path(scratch) / "Here.html").write_text('<h2 id="there">')
            for text, said in [('<a href="here.html">', "no here.html"), ('<a href="Here.html#gone">', "no such place"),
                               ('<img src="https://example.com/a.png">', "from another site"),
                               ('<img src="Here.html" srcset="gone.webp 800w">', "no gone.webp")]:
                page.write_text(text)
                with self.assertRaisesRegex(SystemExit, said):
                    build.check(Path(scratch))
            page.write_text('<a href="Here.html#there"><a href="https://example.com/">')
            build.check(Path(scratch))

    def test_a_game_that_was_not_exported_is_named(self):
        with tempfile.TemporaryDirectory() as empty:
            with self.assertRaisesRegex(SystemExit, "site/games.py coast"):
                build.games(Path(empty))
            with redirect_stdout(io.StringIO()) as told:
                self.assertEqual(build.games(Path(empty), some=True), [])
            self.assertIn("coast", told.getvalue())

    def test_a_source_holds_what_it_takes_to_run_and_nothing_private(self):
        games = import_module("games")
        game = next(game for game in tomllib.loads((SITE / "games.toml").read_text())["game"] if "demo" in game)
        with tempfile.TemporaryDirectory() as scratch:
            folder, to = Path(scratch) / "game", Path(scratch) / "source.zip"
            for name, said in {"src/main.rs": "fn main() {}", "assets/a.wav": "", "tools/mcp.py": "", "NOTES.md": "mine",
                               "Cargo.toml": '[package]\nname = "a"\nversion = "0.1.0"\nedition = "2024"\n'}.items():
                (folder / name).parent.mkdir(parents=True, exist_ok=True)
                (folder / name).write_text(said)
            games.source_zip(game, folder, to, "a1b2c3")
            shutil.unpack_archive(to, Path(scratch) / "there")
            held = {name: data.decode() for name, data in built(Path(scratch) / "there" / game["slug"]).items()}
            self.assertEqual(set(held), {"src/main.rs", "assets/a.wav", "Cargo.toml", "README.md", "rust-toolchain.toml",
                                         "LICENSE-MIT", "LICENSE-APACHE", ".gitignore"})
            self.assertIn('rev = "a1b2c3"', held["Cargo.toml"])
            self.assertIn("--rev a1b2c3 thrum-cli", held["README.md"])
            self.assertIn(f"[Thrum]({story.FACTS['address']})", held["README.md"])
            self.assertNotRegex(held["README.md"], "@[A-Z]+@")
            (folder / "src/main.rs").write_text("// /Users/somebody/game")
            with self.assertRaisesRegex(SystemExit, "src/main.rs"):
                games.source_zip(game, folder, to, "a1b2c3")

    def test_the_server_answers_as_github_pages_does(self):
        server = serve.server(self.work / "site")
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)

        def ask(path, **headers):
            line = http.client.HTTPConnection(*server.server_address)
            line.request("GET", path, headers={name.replace("_", "-"): value for name, value in headers.items()})
            answer = line.getresponse()
            body = answer.read()
            line.close()
            return answer, body

        answer, body = ask("/games/rollaway/game_bg.wasm", accept_encoding="gzip, br")
        self.assertEqual((answer.status, answer.getheader("content-type")), (200, "application/wasm"))
        self.assertEqual(answer.getheader("content-encoding"), "gzip")
        self.assertLess(len(body), 1_000)
        self.assertEqual(ask("/play")[0].getheader("location"), "/play/")
        self.assertEqual(ask("/book/rules")[0].status, 200)
        self.assertEqual(ask("/style.css", if_none_match=ask("/style.css")[0].getheader("etag"))[0].status, 304)
        for missing in ("/Play/", "/book/Rules.html", "/../facts.toml", "/nothing/at/all"):
            answer, body = ask(missing)
            self.assertEqual(answer.status, 404, missing)
            self.assertIn(b"nothing at this address", body)
        self.assertFalse([name for name, _ in answer.getheaders() if name.lower().startswith("cross-origin")])


if __name__ == "__main__":
    unittest.main()
