"""`./dev release` stops at each of these faults and names it, and says nothing of files that are in order."""

import hashlib
import io
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock

import ported
import sdk_release
import sdk_release_inspect as inspect
import sdk_release_page as page
from sdk_release_source import (CALLED, Names, ROOT, Refused, SETTINGS, alone, dead, depends_on, follows, freeze, not_as_frozen,
                                package_manifest, section, sums, workspace_manifest)
import sdk_surface

HERS = "somebody@example.com"
CLOUD = b"a volume of cloud that only the owner may use"


def packed(folder, name, files):
    """A crate or a download with these files in it."""
    archive = folder / name
    data = io.BytesIO()
    with tarfile.open(fileobj=data, mode="w") as tar:
        for path, text in files.items():
            entry = tarfile.TarInfo(path)
            entry.size = len(text)
            tar.addfile(entry, io.BytesIO(text))
    program = {".crate": ["gzip", "-n"], ".xz": ["xz"], ".zst": ["zstd"]}[archive.suffix]
    archive.write_bytes(subprocess.run([*program, "-c"], input=data.getvalue(), capture_output=True, check=True).stdout)
    return archive


def listed(files):
    return {path: hashlib.sha256(text).hexdigest() for path, text in files.items()}


class Releases(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name).resolve()
        self.look = inspect.Look({HERS}, {hashlib.sha256(CLOUD).hexdigest(): "assets/clouds/one.vol"})

    def looked(self, files, wanted=None):
        """What is wrong with a compiled engine that has these files."""
        archive = packed(self.folder, "thrum-0.2.0-mac-dev.tar.crate", files)
        return inspect.the_archive(self.look, archive, listed(wanted or files))

    def test_files_in_order_go_out(self):
        self.assertEqual(self.looked({"dev/deps/libthrum.rlib": b"/private/tmp/thrum-release/engines", "dev/licences.txt": b"MIT"}), [])

    def test_a_cloud_volume_is_named(self):
        said, = self.looked({"source/crates/thrum-clouds/one.vol": CLOUD})
        self.assertIn("one.vol is assets/clouds/one.vol, which only the owner may use", said)
        said, = self.looked({"LICENSE": b"LicenseRef-Broadsides-Original\n"})
        self.assertIn("terms of its own", said)

    def test_a_home_folder_in_a_library_is_named(self):
        said, = self.looked({"dev/deps/libzstd.rlib": b"\0\x7fzstd\0/Users/someone/.cargo/registry/src/zstd.c\0more"})
        self.assertIn("libzstd.rlib names a person's home folder: /Users/someone/.cargo/registry/src/zstd.c", said)
        self.assertNotIn("more", said)
        # This Mac's own, also at the end of a word and as an address writes it.
        for own in (f'"{Path.home()}"', f"file://{Path.home()}%2Fx", str(Path.home()).replace("/", "%2F")):
            said, = self.looked({"dev/deps/liba.rlib": own.encode()})
            self.assertIn("names a person's home folder", said)
        self.assertEqual(self.looked({"dev/deps/liba.rlib": b"/%s/runner/x /home/me/game" % b"Users"}), [])

    def test_the_folder_of_the_release_in_a_players_game_is_named(self):
        archive = packed(self.folder, "thrum-0.2.0-web-ship.tar.crate", files := {"ship/deps/librtrb.rlib": b"/private/tmp/release/rtrb/lib.rs"})
        said, = inspect.the_archive(self.look, archive, listed(files), ["/private/tmp/release"])
        self.assertIn("librtrb.rlib names /private/tmp/release, and every game would", said)

    def test_a_mail_address_is_noticed_and_not_repeated(self):
        said, = self.looked({"source/lib.rs": b"// " + HERS.upper().encode()})
        self.assertIn("private mail address", said)
        self.assertNotIn(HERS, said.lower())

    def test_a_file_changed_after_the_freeze_is_named(self):
        frozen = listed({"crates/thrum-engine/Cargo.toml": b"[package]", "crates/thrum-engine/src/lib.rs": b"", "crates/thrum-game/src/lib.rs": b"one", "Cargo.toml": b"all",
                         "crates/thrum-game/Cargo.toml": b"[package]", "README.md": b"front"})
        crate = {"src/lib.rs": b"", "Cargo.toml": b"[package]", "source/crates/thrum-game/src/lib.rs": b"one", "source/Cargo.toml.in": b"some",
                 "source/crates/thrum-game/Cargo.toml.in": b"[package]", "release.txt": b"engine 0.2.0"}
        self.assertEqual(not_as_frozen(listed(crate), frozen), [])
        self.assertEqual(not_as_frozen(listed({**crate, "source/crates/thrum-game/src/lib.rs": b"two"}), frozen), ["source/crates/thrum-game/src/lib.rs"])
        by_cargo = {"Cargo.toml.orig": b"[package]", "Cargo.toml": b"written by Cargo", "Cargo.lock": b"and this"}
        def of(files):
            archive = packed(self.folder, "thrum-0.2.0.crate", {f"thrum-0.2.0/{name}": text for name, text in {**crate, **by_cargo, **files}.items()})
            return inspect.the_crate(self.look, archive, listed(crate))
        self.assertEqual(of({}), [])
        said, = of({"source/crates/thrum-game/src/lib.rs": b"two"})
        self.assertIn("source/crates/thrum-game/src/lib.rs as it was not when it was frozen", said)
        said, = of({"source/notes.txt": b"left there"})
        self.assertIn("source/notes.txt, which is not on the list", said)

    def test_a_package_with_no_notice_is_named(self):
        notices = "An engine. These are in it.\n\nserde 1.0.228: MIT OR Apache-2.0\nzstd 0.13.6: MIT\n\nThe texts\n"
        self.assertEqual(inspect.the_notices("mac", notices, {"serde 1.0.228", "zstd 0.13.6"}), [])
        said, = inspect.the_notices("mac", notices, {"serde 1.0.228", "nameless 1.0.0"})
        self.assertIn("no notice for nameless 1.0.0, which is in it", said)
        said, = inspect.the_notices("mac", notices.replace("zstd 0.13.6: MIT", "NO LICENCE: zstd 0.13.6"), {"zstd 0.13.6"})
        self.assertIn("no notice for zstd 0.13.6, whose package says nothing of its terms", said)
        said, = inspect.the_notices("mac", notices.replace(": MIT\n", ": GPL-3.0-only\n"), set())
        self.assertIn("ask for the game's source", said)
        self.assertEqual(inspect.the_notices("mac", notices.replace(": MIT\n", ": GPL-3.0-only OR MIT\n"), set()), [])

    def test_the_notice_of_work_inside_our_own_crates_is_wanted_too(self):
        works = ported.works(ROOT)
        self.assertEqual(ported.check(ROOT), [])
        recast = next(work for work in works if work["of"] == "Recast and Detour")
        text = "".join((ROOT / work["notice"]).read_text() for work in works)
        crates = {folder for work in works for folder in work["in"]}
        self.assertEqual(ported.lost(works, "mac", text, crates), [])
        said, = ported.lost(works, "mac", text.replace("Mikko", "Somebody"), crates)
        self.assertEqual(said, "mac has no notice for Recast and Detour, whose work is in crates/thrum-nav")
        self.assertEqual(ported.lost(works, "mac", "", {"crates/thrum-core"}), [])
        # Beside the code, in the copy that goes out.
        nav = self.folder / "crates/thrum-nav"
        nav.mkdir(parents=True)
        (nav / "Cargo.toml").write_text("")
        said, = ported.absent([recast], self.folder)
        self.assertIn("RECAST-LICENSE does not say", said)
        shutil.copy(ROOT / recast["notice"], nav)
        self.assertEqual(ported.absent([recast], self.folder), [])

    def test_a_file_with_two_names_is_packed_and_looked_at_once(self):
        first, second = self.folder / "deps.rlib", self.folder / "front.rlib"
        first.write_bytes(bytes(range(256)) * 4096)
        second.hardlink_to(first)
        archive = self.folder / "engine.tar.zst"
        files = {"dev/deps/a.rlib": first, "dev/front/a.rlib": second}
        sdk_release.pack(files, archive)
        wanted = {name: hashlib.sha256(file.read_bytes()).hexdigest() for name, file in files.items()}
        with inspect.opened(archive) as held:
            self.assertEqual([len(data) if isinstance(data, bytes) else data for _, data in held], [1 << 20, "dev/deps/a.rlib"])
        self.assertEqual(inspect.the_archive(self.look, archive, wanted), [])
        before = archive.read_bytes()
        sdk_release.pack(files, archive)
        self.assertEqual(archive.read_bytes(), before)

    def test_a_strange_file_in_an_engine_is_named(self):
        said, = inspect.the_parts("mac", {"dev/deps/libthrum.rlib": "", "dev/notes.psd": ""})
        self.assertIn("notes.psd", said)

    def test_a_changelog_that_a_merge_wrote_twice_is_named(self):
        self.assertEqual(sdk_release.headings_twice("## Unreleased\n\na\n\n## Unreleased\n\nb\n\n## 0.1.0\n"), ["## Unreleased"])

    def test_the_page_sends_a_tag_where_the_work_is_done_and_a_repository_where_it_is_not(self):
        names = SimpleNamespace(home="https://github.com/a/b", engine="one", starter="two")
        release = SimpleNamespace(names=names, version="0.2.0", trial=False, last=None, made_from="abc", options=SimpleNamespace(to=self.folder))
        with mock.patch.object(page, "works_in", return_value=False):
            self.assertIn("gh repo create a/b --public", str(page.commands(release)))
        with mock.patch.object(page, "works_in", return_value=True):
            said = str(page.commands(release))
        self.assertIn("git tag v0.2.0 abc", said)
        self.assertNotIn("repo create", said)
        self.assertNotIn("/public", said)
        for origin, there in [("git@" "github.com:a/b.git", True), ("https://github.com/A/B", True), ("https://github.com/a/bc", False), ("", False)]:
            with mock.patch.object(page.subprocess, "run", return_value=SimpleNamespace(stdout=origin + "\n")):
                self.assertEqual(page.works_in("a/b"), there, origin)

    def test_a_public_page_leads_somewhere_and_keeps_our_plans_out(self):
        (self.folder / "README.md").write_text("[a](there.md) [b](gone.md) and [c](https://example.org)\n\n```sh\n[d](code.md)\n```\n")
        (self.folder / "there.md").write_text("As docs/plans/next/deliver.md has it.\n")
        said = inspect.the_pages(self.folder, CALLED)
        self.assertEqual(said, ["README.md leads to gone.md, which is not there", "there.md:1 speaks of docs/plans/, which nobody outside can read"])
        self.assertTrue(dead("../outside.md", self.folder / "README.md", self.folder))
        for line, inside in [("as `docs/provenance/NAVIGATION.md` records", True), ("see `docs/PAIRED-TIMING.md`", True),
                             ("see the CLOUDS design", True), ("`book/art.md`, https://example.org/docs/new and a HUD design", False)]:
            self.assertEqual(any(what.search(line) for what in inspect.INSIDE), inside, line)

    def test_a_release_under_another_name_says_that_name_everywhere(self):
        names, tree = Names(), self.folder / "tree"
        names.engine = "another-name"
        freeze(tree, "0.2.0", names, trial=True)
        self.assertEqual(inspect.the_pages(tree, names.engine), [])
        for page, line in [("book/install.md", '="=0.2.0"'), ("book/manifest.md", '={git="'), ("book/llms-full.txt", '={git="'),
                           ("CONTRIBUTING.md", '={path="'), ("crates/thrum-engine/README.md", '={path="')]:
            self.assertIn("another-name" + line, (tree / page).read_text().replace(" ", ""), page)
        self.assertIn('ENGINE: &str = "another-name";', (tree / "crates/thrum-engine/release.rs").read_text())
        # A line that keeps the old name is found, wherever in a text it is.
        for left in (f'`{CALLED} = "=0.2.0"` names it', f'{CALLED} = {{ git = "https://example.org" }}', "[dependencies.thrum]",
                     "Run `cargo add thrum`.", "one crate `thrum`", "It names the `thrum` crate."):
            (self.folder / "left").mkdir(exist_ok=True)
            (self.folder / "left/CHANGELOG.md").write_text(f"# Changes\n\n{left}\n")
            said, = inspect.the_pages(self.folder / "left", names.engine)
            self.assertEqual(said, "CHANGELOG.md:3 tells a game to depend on `thrum`, and the crate is called `another-name`")
        # Nobody outside had what the time before the first release changed.
        self.assertNotIn("No release has the rest", (tree / "crates/thrum-game/CHANGELOG.md").read_text())
        self.assertIn("## 0.2.0", (tree / "crates/thrum-game/CHANGELOG.md").read_text())

    def test_what_a_patch_takes_away_is_named(self):
        book = ("## `thrum::Ship`\n\n```rust\npub struct Ship {\n    pub speed: Num,\n}\n```\n\nA ship.\n\nImplements `Clone`, `Copy`.\n\n"
                "### `Ship::steer`\n\n```rust\npub fn steer(self, by: Num) -> Self\n```\n\nTurn it.\n\n"
                "### `Ship::stop`\n\n```rust\npub fn stop(self) -> Self\n```\n\n")
        before = sdk_surface.surface(book)
        self.assertEqual(sdk_surface.lost(before, before), [])
        more = sdk_surface.surface(book + "## `thrum::Crew`\n\n```rust\npub struct Crew;\n```\n")
        self.assertEqual(sdk_surface.lost(before, more), [])
        def without(old, new=""):
            return sdk_surface.lost(before, sdk_surface.surface(book.replace(old, new)))
        self.assertEqual(without(book[book.index("### `Ship::stop`"):]), ["Ship::stop is gone"])
        self.assertEqual(without("by: Num", "by: f32"), ["Ship::steer no longer has `pub fn steer(self, by: Num) -> Self`"])
        self.assertEqual(without("    pub speed: Num,\n"), ["thrum::Ship no longer has `pub speed: Num,`"])
        self.assertEqual(without(", `Copy`"), ["thrum::Ship no longer implements Copy"])

    def test_the_public_repository_gains_one_commit_and_names_one_person(self):
        tree, public = self.folder / "tree", self.folder / "public"
        tree.mkdir()
        names = SimpleNamespace(author="Thrum <thrum@users.noreply.github.com>")
        (tree / "CHANGELOG.md").write_text("# Changes\n\n## 0.2.0\n\nShips sail.\n\n- One more.\n\n## 0.1.0\n\n- A first.\n")
        (tree / "old.txt").write_text("old")
        git = lambda *words: subprocess.run(["git", "-C", public, *words], text=True, capture_output=True, check=True).stdout.split("\n")[:-1]
        sdk_release.write_public(tree, public, "0.1.0", names)
        (tree / "old.txt").unlink()
        for text in ("a try", "the one"):
            (tree / "new.txt").write_text(text)
            sdk_release.write_public(tree, public, "0.2.0", names)
        self.assertEqual(git("log", "--format=%s"), ["Thrum 0.2.0", "Thrum 0.1.0"])
        self.assertEqual(git("log", "-1", "--format=%b")[0], "Ships sail.")
        self.assertEqual(git("tag"), ["v0.1.0", "v0.2.0"])
        self.assertEqual(sums(tree), sums(public))
        self.assertEqual(git("status", "--porcelain"), [])
        self.assertEqual(inspect.the_commits(public, self.look, names.author), [])
        with self.assertRaisesRegex(Refused, "v0.1.0 already, and a later release after it"):
            sdk_release.write_public(tree, public, "0.1.0", names)
        (tree / "new.txt").write_text("more")
        sdk_release.write_public(tree, public, "0.3.0", SimpleNamespace(author=f"Hers <{HERS}>"))
        said, = inspect.the_commits(public, self.look, names.author)
        self.assertIn(f"by Hers <{HERS}>", said)

    def test_the_settings_refuse_an_address_that_somebody_reads(self):
        names = Names()
        names.address()
        names.author = f"Hers <{HERS}>"
        with self.assertRaisesRegex(Refused, "every commit of the public repository"):
            names.address()

    def test_a_line_in_the_book_gets_the_name_and_the_number_of_the_release(self):
        names = Names()
        text = f'[dependencies]\n{names.engine_here} = "=0.1.0"\n'
        self.assertEqual(names.write(text, "0.2.0"), f'[dependencies]\n{names.engine} = "=0.2.0"\n')
        names.engine = "another"
        self.assertEqual(names.write(text, "0.2.0"), '[dependencies]\nanother = "=0.2.0"\n')
        # In a sentence the number is of the version that it tells of, and code keeps the name it has.
        self.assertEqual(names.write(f'`{names.engine_here} = "=0.1.0"` was one', "0.2.0"), '`another = "=0.1.0"` was one')
        self.assertIsNone(depends_on(CALLED).search('use thrum::prelude::*; let thrum = "x"; thrum = { package = "a" } cargo add thrum-cli'))

    def test_two_releases_do_not_share_a_folder(self):
        with alone(self.folder / "work"):
            with self.assertRaisesRegex(Refused, "another release is being made"):
                with alone(self.folder / "work"):
                    pass
        with alone(self.folder / "work"):
            pass

    def test_the_page_names_the_repositories_of_the_owner_that_the_book_leads_to(self):
        (self.folder / "docs").mkdir()
        (self.folder / "docs/art.md").write_text("[a](https://github.com/Hers/art), https://github.com/hers/tools.git and https://github.com/other/b")
        said = page.of_the_owner(self.folder, "Hers <12+hers@users.noreply.github.com>")
        self.assertEqual(said, ["https://github.com/Hers/art", "https://github.com/hers/tools"])

    def test_what_is_not_ready_is_said_at_once(self):
        names = Names()
        self.assertRegex(sdk_release.not_ready("0.2", names, True, self.folder)[0], "0.2 is no version")
        names.undecided = ["licence"]
        said = "\n".join(sdk_release.not_ready("9.9.9", names, False, self.folder))
        self.assertIn(f"{SETTINGS} says that nobody has decided licence yet", said)
        self.assertIn("has no section `## 9.9.9`", said)

    def test_versions_go_one_step_at_a_time(self):
        self.assertTrue(all(follows(version, (0, 2, 1)) for version in [(0, 2, 2), (0, 3, 0), (1, 0, 0)]))
        self.assertFalse(any(follows(version, (0, 2, 1)) for version in [(0, 2, 1), (0, 2, 3), (0, 3, 1), (0, 1, 9)]))
        changes = "# Changes\n\n## Unreleased\n\n- a\n\n## 0.2.0 (a day)\n\n- b\n\n## 0.1.0\n\n- c\n"
        self.assertEqual((section(changes, "0.2.0"), section(changes, "0.3.0")), ("- b", None))

    def test_manifests_lose_what_stays_behind(self):
        text = ("[package]\nname = \"a\"\n\n# For its tests.\n[[test]]\nname = \"t\"\npath = \"tests/t.rs\"\n\n[dependencies]\nb = \"1\"\n\n"
                "[dev-dependencies]\nc = \"1\"\n\n[target.'cfg(unix)'.dev-dependencies]\nd = \"1\"\n")
        self.assertEqual(package_manifest(text, self.folder), "[package]\nname = \"a\"\n\n[dependencies]\nb = \"1\"\n")
        text = "[workspace]\n# All.\nmembers = [\n    # one\n    \"crates/one\",\n    \"examples/two\",\n]\nresolver = \"3\"\n\n[profile.dev]\ndebug = 0\n"
        self.assertEqual(workspace_manifest(text, ["crates/one"]), "[workspace]\n# All.\nmembers = [\n    \"crates/one\",\n]\nresolver = \"3\"\n")


if __name__ == "__main__":
    unittest.main()
