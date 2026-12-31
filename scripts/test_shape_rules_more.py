"""Second half of shape-rule adversarial fixtures."""
"""Violating and corrected fixtures for every shape rule."""
import contextlib
from functools import cached_property, lru_cache
import io
import json
import os
from pathlib import Path
import tempfile
import subprocess
import unittest
from unittest.mock import patch

from shape_fixtures import FixtureHistory, fixtures
import shape_matchers
import shape_rules as shapes

def setUpModule():
    unittest.enterModuleContext(fixtures())


from shape_rules_test_base import ShapeFixtureCase, SnippetSources, snippet_cache, source_bytes


class FixtureMore(ShapeFixtureCase):
    def test_a_failed_glob_lookup_and_an_indirect_live_reader_invalidate_local_reuse(self):
        base = "crates/thrum-game/src/"
        self.snippets(warm=True)
        provider, caller = base + "data.rs", base + "presentation.rs"
        self.write(base + "lib.rs", "mod data; mod presentation; mod run;")
        self.write(base + "run.rs", "pub struct TestGame; pub struct View;")
        self.write(caller, "use crate::data::*; fn draw(_: &X) {}")
        for draw, declaration in [
                ("X", ""), ("Wrapper", "pub struct Wrapper(X);"),
                ("Alias", "pub type Alias = X;")]:
            self.write(caller, "use crate::data::*; fn draw(_: &" + draw + ") {}")
            for name in (None, "TestGame", "View", "TestGame", None):
                use = f"use crate::run::{name} as X;" if name else ""
                self.write(provider, declaration + use)
                for only in ([provider], None):
                    sites = self.inventory(only)[1]
                    self.assertEqual(sites["live-authority"], [(caller, 1)] if name == "TestGame" else [])

    def test_body_bindings_do_not_rebuild_the_providers_or_hide_a_new_reference(self):
        base = "crates/thrum-game/src/"
        self.snippets(warm=True)
        changed = base + "definition.rs"
        self.write(base + "lib.rs", "mod data; mod definition; mod host;")
        self.write(base + "data.rs", "pub struct View;")
        self.write(base + "host.rs", "pub struct View;")
        self.write(changed, "fn read() {}")
        self.assertFalse(self.sites("module-direction"))  # Prime the unrelated fixture crate too.
        self.assertFalse(self.found("module-direction", changed))
        with patch.object(shapes.rust_imports.Crate, "facts", side_effect=AssertionError("full rebuild")):
            for body, refused in (("let value = 2;", False), ("let value = crate::host::View;", True), ("", False)):
                self.write(changed, "fn read() {" + body + "}")
                self.assertEqual(bool(self.found("module-direction", changed)), refused)
                self.assertEqual(bool(self.sites("module-direction")), refused)

        # Equal edge counts do not prove equal destinations. Even with the same
        # destination a prior refusal needs a new line number.
        for target, line in (("data", 2), ("host", 2), ("host", 3)):
            self.write(changed, "fn read() {" + "\n" * (line - 1) + f"let _ = crate::{target}::View; }}")
            for only in ([changed], None):
                self.assertEqual(self.inventory(only)[1]["module-direction"], [] if target == "data" else [(changed, line)])

        # A local crate alias can look like an external dependency. Only
        # successive unbound paths can reuse the same leaf's bindings.
        def read(name):
            self.write(changed, f"extern crate self as local;\nfn read() {{ let _ = {name}::host::View; }}")
            return self.inventory([changed])[1]["module-direction"]

        self.assertEqual(read("outside"), [])
        self.assertEqual(read("another"), [])
        with patch.object(shapes.rust_imports.Crate, "bindings", side_effect=AssertionError("unchanged bindings")):
            self.assertEqual(read("elsewhere"), [])
        self.assertEqual(read("local"), [(changed, 2)])
        self.assertEqual(self.sites("module-direction"), [(changed, 2)])

        # A reader with a refusal must report its current line on every edit.
        reader = base + "presentation.rs"
        for line in (1, 2, 3):
            self.write(reader, "fn show(_: &" + "\n" * (line - 1) + "TestGame) {}")
            self.assertEqual(self.inventory([reader])[1]["live-authority"], [(reader, line)])

    def test_a_local_declaration_stays_local_until_its_name_is_observed(self):
        base = "crates/thrum-game/src/"
        self.snippets(warm=True)
        provider, caller = base + "data.rs", base + "presentation.rs"
        self.write(base + "lib.rs", "mod data; mod presentation;")
        self.write(provider, "")
        self.write(caller, "fn draw() {}")
        self.assertFalse(self.found("live-authority", provider))
        with patch.object(shapes.rust_imports.Crate, "facts", side_effect=AssertionError("full rebuild")):
            self.write(provider, "pub struct Candidate;")
            self.assertFalse(self.found("live-authority", provider))
            self.write(caller, "fn draw(_: &crate::data::Candidate) {}")
            self.assertFalse(self.found("live-authority", caller))
        for code, live in (("", True), ("pub struct Candidate;", False)):
            self.write(provider, code)
            for only in ([provider], None):
                sites = self.inventory(only)[1]
                self.assertEqual(sites["live-authority"], [(caller, 1)] if live else [])

        # The child can be read explicitly or through a type alias declared in
        # the edited file. On removal the unchanged reader must release its loan.
        for declaration, ty in [("", "detail::Loan"), ("pub type Lens = detail::Loan;", "Lens")]:
            self.write(caller, f"fn draw(_: &crate::data::{ty}) {{}}")
            for child in ("", "pub mod detail { pub type Loan = crate::run::TestGame; }", ""):
                self.write(provider, declaration + child)
                for only in ([provider], None):
                    sites = self.inventory(only)[1]
                    self.assertEqual(sites["live-authority"], [(caller, 1)] if child else [])

    def test_a_renamed_store_updates_the_unchanged_process_cell(self):
        base = "crates/thrum-game/src/"
        self.snippets(warm=True)
        provider, setter = base + "run.rs", base + "host.rs"
        self.write(base + "lib.rs", "mod run; mod host;")
        self.write(provider, "pub static DATA: OnceLock<String> = OnceLock::new();")
        for slot in ("OTHER", "DATA", "OTHER"):
            self.write(setter, f"use crate::run::{slot} as KEY; fn save(key:String) {{ KEY.set(key); }}")
            for only in ([setter], None):
                sites = self.inventory(only)[1]
                self.assertEqual(sites["runtime-registry"], [(provider, 1)] if slot == "DATA" else [])

    def test_new_stores_invalidate_unchanged_process_cells_in_the_warm_graph(self):
        base = "crates/thrum-game/src/"
        self.snippets(warm=True)
        self.write(base + "lib.rs", "mod run; mod host;")
        self.write(base + "run.rs", "pub static DATA: OnceLock<String> = OnceLock::new();")
        setter = base + "host.rs"
        for code, expected in (("", False), ("let _=crate::run::DATA.set(key);", True), ("", False)):
            self.write(setter, "fn keep(key:String) {" + code + "}")
            self.assertEqual(bool(self.found("runtime-registry", setter)), expected)
            self.assertEqual(bool(self.sites("runtime-registry")), expected)

    def test_an_untracked_child_and_a_deleted_edge_change_the_warm_graph(self):
        base = "crates/thrum-game/src/run"
        parent, child = base + ".rs", base + "/item.rs"
        self.write(parent, "mod item; pub const ID: i32 = 0; fn read() -> i32 { item::part() }")
        self.write(".gitignore", "/target/\n")
        (self.root / "target").mkdir()
        subprocess.run(["git", "init", "--template=", "-q", str(self.root)], check=True)
        self.assertFalse(self.found("module-cycle", parent))

        def compare(changed, count):
            # One fresh Git listing for both decisions on the same tree.
            names = shapes.files_in(self.root)
            errors = shapes.check_files(self.root, [changed], known=names)
            self.assertEqual(sum(": module-cycle:" in line for line in errors), count)
            self.assertEqual(len(self.inventory(known=names)[1]["module-cycle"]), count)

        self.write(child, "pub fn part() -> i32 { super::ID }")
        compare(parent, 2)
        subprocess.run(["git", "-C", str(self.root), "add", child], check=True)
        (self.root / child).unlink()
        compare(child, 0)

    def test_a_file_level_test_gate_applies_even_when_the_parent_sorts_after_the_child(self):
        self.runtime_case("game", {"lib.rs": "mod definition; mod host;",
                                   "definition.rs": "#![cfg(test)] mod child;",
                                   "definition/child.rs": "use crate::host::H;",
                                   "host.rs": "pub struct H;"}, set())

    def test_game_children_choose_a_layer_and_only_their_descendants_inherit_it(self):
        modules = "mod adapters; mod session; mod screen; #[cfg(test)] mod checks {}"
        read = "mod nested { const _: Option<crate::game::adapters::MakeModels> = None; }"
        base = {
            "lib.rs": "mod game;",
            "game.rs": modules,
            "game/adapters.rs": "pub(super) struct MakeModels;",
            "game/screen.rs": read,
            "game/session.rs": "",
        }
        reject = {"module-direction"}
        self.runtime_case("game", base, set())
        self.runtime_case("game", {**base, "game/session.rs": read}, reject, "game/adapters.rs")
        for name in ("scoreboard", "frame"):
            self.runtime_case("game", {**base, "game.rs": modules + f" mod {name} {{}}"}, reject, "game.rs")
        self.runtime_case("game", {
            **base, "game.rs": modules + " mod scoreboard;", "game/scoreboard.rs": "pub(super) struct Panel;",
        }, reject, "game.rs")

    def test_ast_follows_inline_modules_declared_children_and_facade_exports(self):
        for crate, low, high in (("game", "definition", "host"), ("render", "graph", "runtime")):
            root = f"pub mod {low}; pub mod {high};"
            high_file, low_file = f"{high}.rs", f"{low}.rs"
            base = {"lib.rs": root, high_file: "pub struct H;"}
            use = f"pub fn read() -> crate::{high}::H {{ crate::{high}::H }}"
            for export, rules in [
                    (f"pub use {high}::H;", {"module-direction"}),
                    (f"pub use {high}::{{H as Alias}}; pub use Alias as H;", {"module-direction"}),
                    (f"pub use {high}::*;", {"module-direction", "module-reexport"}),
                    (f"pub(crate) use {high}::{{*}};", {"module-direction", "module-reexport"})]:
                self.runtime_case(crate, {**base, "lib.rs": root + export,
                                         low_file: "fn value() -> crate::H { crate::H }"}, rules, "lib.rs")
            self.runtime_case(crate, {**base, low_file: f"use crate::{{{high}::{{self as api}}}}; "
                        "fn draw() -> api::H { api::H }"}, {"module-direction"})
            self.runtime_case(crate, {**base, "lib.rs": f"pub mod {high}; pub mod {low} {{ {use} }}"}, {"module-direction"})
            self.runtime_case(crate, {**base, "lib.rs": root.replace(low, "helper"), "helper.rs": use}, {"module-direction"})
            self.runtime_case(crate, {**base, "lib.rs": root.replace(low, "helper"), "helper.rs": ""}, {"module-direction"})
            self.runtime_case(crate, {**base, "lib.rs": root + f"pub use {high}::*;", low_file: ""}, {"module-reexport"})
            self.runtime_case(crate, {**base, "lib.rs": root + f"pub use {high}::H;", low_file: ""}, set())
            for body, rules in [("super::N", {"module-cycle"}), ("1", set())]:
                parent = "mod child; pub const N:u32 = 1; pub fn token() -> u32 { child::code() }"
                child = f"pub fn code() -> u32 {{ {body} }}"
                self.runtime_case(crate, {**base, low_file: parent, f"{low}/child.rs": child}, rules, low_file)
                inline = parent.replace("mod child;", "mod child { " + child + " }")
                self.runtime_case(crate, {**base, low_file: inline}, rules)

    def test_timing_reads_attribution_values_in_one_direction(self):
        files = {"lib.rs": "mod attribution; mod timing;", "attribution.rs": "pub struct Kind;",
                 "timing.rs": "use crate::attribution::Kind;"}
        self.runtime_case("render", files, set())
        files.update({"attribution.rs": "use crate::timing::Pass;", "timing.rs": "pub struct Pass;"})
        self.runtime_case("render", files, {"module-direction"})

    def test_macro_array_lengths_consume_the_named_provider(self):
        files = {"lib.rs": "mod records; mod synthetic; mod shader_constants;",
                 "records.rs": "records! { list: [Entry; crate::synthetic::COUNT] }",
                 "synthetic.rs": "pub const COUNT: usize = 1;",
                 "shader_constants.rs": "pub const COUNT: usize = 1;"}
        self.runtime_case("render", files, {"module-direction"}, "records.rs")
        # A low provider does not make the reader's explicit upward reference disappear.
        files["synthetic.rs"] = "pub use crate::shader_constants::COUNT;"
        self.runtime_case("render", files, {"module-direction"}, "synthetic.rs")
        files["records.rs"] = "records! { list: [Entry; crate::shader_constants::COUNT] }"
        self.runtime_case("render", files, set(), "records.rs")
        files["lib.rs"] += " mod abi;"
        files["abi.rs"] = "pub const COUNT: usize = 1;"
        files["shader_constants.rs"] = "pub use crate::abi::COUNT;"
        self.runtime_case("render", files, set(), "shader_constants.rs")
        files["synthetic.rs"] = "pub const COUNT: usize = 1;"
        files["shader_constants.rs"] = "pub use crate::synthetic::COUNT;"
        self.runtime_case("render", files, {"module-direction"}, "shader_constants.rs")

    def test_every_production_configuration_reaches_the_import_guard(self):
        for crate, low, high in (("game", "definition", "host"), ("render", "graph", "runtime")):
            parent = f"{low}.rs"
            files = {"lib.rs": f"mod {low}; mod {high};", f"{high}.rs": "pub struct H;",
                     f"{low}/draw_tests.rs": f"use crate::{high}::H;"}
            for attr, production in (
                    ("", True),
                    ("#[cfg(test)]", False),
                    ('#[cfg(all(feature="play", test))]', False),
                    ("#[cfg(not(not(test)))]", False),
                    ('#[cfg(any(test, feature="play"))]', True),
                    ("#[cfg(not(test))]", True),
                    ("#[cfg_attr(not(test), cfg(test))]", False),
                    ("#[cfg(test)] mod draw_tests; #[cfg(not(test))]", True)):
                self.runtime_case(crate, {**files, parent: attr + " mod draw_tests;"},
                                  {"module-direction"} if production else set())
            for attr, expected in (("#[cfg(test)]", set()), ("#[cfg(not(test))]", {"module-direction"})):
                self.runtime_case(crate, {"lib.rs": f"mod {low}; mod {high};", f"{high}.rs": "pub struct H;",
                    parent: f"{attr} fn use_it() {{ let _ = crate::{high}::H; }}"}, expected)

    def test_live_authority_follows_aliases_and_impls_in_presenters_and_bot_turns(self):
        for owner in ("presentation", "presentation/paint", "game/screen/presentation", "host/extract",
                      "playtest/bot", "game/session/playtest/turn"):
            for snippet in ("impl crate::TestGame { fn paint(&mut self) {} }",
                            "use crate::{TestGame as Client}; fn paint(_: &mut Client) {}",
                            "use crate::TestGame as Client; type Runner = Client; impl Runner {}",
                            "type Reader<'a> = &'a crate::TestGame; fn paint(_: Reader<'_>) {}",
                            "fn paint(_: &crate::RunSession) {}",
                            "fn paint(_: &crate::WorldRun) {}"):
                self.runtime_case("game", {f"{owner}.rs": snippet}, {"live-authority"})
            self.runtime_case("game", {f"{owner}.rs": "fn paint(_: &PublishedView, _: &mut FrameDriver) {}"}, set())
        base = {"lib.rs": "mod game; mod presentation; pub use game::{TestGame as Alias};",
                "game.rs": "pub struct TestGame;", "presentation.rs": "impl crate::Alias {}"}
        self.runtime_case("game", base, {"live-authority"}, "lib.rs")
        self.runtime_case("game", {"lib.rs": "mod presentation { impl crate::TestGame {} }"}, {"live-authority"})
        self.runtime_case("game", {"playtest.rs": "fn bot(_: impl FnMut(&mut TestGame)) {} "
                           "fn turn(_: impl FnMut(BotTurn<'_>)) {}"}, set())

    def test_figure_callbacks_cannot_obtain_all_viewers(self):
        for handle in ("presentation::driver::FrameDriver", "presentation::Presentation", "frame::ViewerScreen"):
            for snippet in ("impl crate::" + handle + " {}",
                            "use crate::" + handle + " as All; fn draw(_: &mut All) {}"):
                self.runtime_case("game", {"game/figures/driver.rs": snippet}, {"live-authority"})
        self.runtime_case("game", {"game/figures.rs": "pub struct FigureFrame;",
                                   "game/figures/driver.rs": "impl super::FigureFrame {}"}, set())
        self.runtime_case("game", {"game/figures.rs": "struct Data; fn draw(_: &Data) {}",
                                   "game/host/screen.rs": "fn start(_: &crate::presentation::Presentation) {}"}, set())
        # A local declaration is distinct from the identically named screen owner.
        self.runtime_case("game", {"game/figures.rs": "struct Presentation; fn show(_: &Presentation) {}"}, set())

    def test_only_the_session_can_give_the_run_its_commit_policy(self):
        records = "pub struct CommitPolicy { pub checkpoints: bool } pub struct TripOutputs;"
        for owner in ("game/host/screen", "game/play", "game/host/matches"):
            for snippet in ("fn bad() { let _ = crate::runtime::CommitPolicy { checkpoints: true }; }",
                            "use crate::runtime::{CommitPolicy as Policy}; fn pick(_: Policy) {}",
                            "fn forged() { let _ = crate::runtime::TripOutputs::default(); }"):
                self.runtime_case("game", {"runtime.rs": records, owner + ".rs": snippet}, {"tick-authority"})
        for owner in ("game/session", "game/session/advance", "run"):
            self.runtime_case("game", {"runtime.rs": records, owner + ".rs": "fn ok(_: crate::runtime::CommitPolicy) {}"}, set())
        self.runtime_case("game", {"game/host.rs": "struct CommitPolicy; fn ok(_: CommitPolicy) {}"}, set())
        # Moving the alias in the producer must recheck the existing reader.
        for value, expected in (("Event", set()), ("CommitPolicy", {"tick-authority"})):
            self.runtime_case("game", {"runtime.rs": records + f"pub struct Event; pub type Data = {value};",
                                       "game/host.rs": "fn show(_: &crate::runtime::Data) {}"}, expected, "runtime.rs")

    def test_authority_follows_provider_edits_without_forbidding_unrelated_names(self):
        for kind, expected in (("PublicationStamp", set()), ("TripOutputs", {"tick-authority"})):
            record = f"#[derive(Default)] pub struct {kind};"
            for provider in (f"pub use self::{kind} as Selected;", f"pub type Selected = {kind};"):
                for body in ("fn use_it(_: crate::runtime::Selected) {}",
                             "fn use_it() { let _ = crate::runtime::Selected::default(); }"):
                    self.runtime_case("game", {"runtime.rs": record + provider, "game/host.rs": body},
                                      expected, "runtime.rs")
        for field, expected in (("Pose", set()), ("ViewerScreen", {"live-authority"})):
            self.runtime_case("game", {"frame.rs": f"pub struct {field}; pub struct Data(Box<{field}>);",
                                       "game/figures/pose.rs": "fn use_it(_: crate::frame::Data) {}"},
                              expected, "frame.rs")
        self.runtime_case("game", {"game/figures.rs": "fn see(_: &crate::game::multiplayer::prediction::Presentation) {}"},
                          set())
        self.runtime_case("game", {"runtime.rs": "pub struct TripOutputs;",
                                   "game/host.rs": "fn go(){use crate::runtime::TripOutputs as T;let _ = T::default();}"},
                          {"tick-authority"})

    def test_changed_policy_alias_rechecks_the_existing_constructor(self):
        self.snippets(warm=True)
        reader = "crates/thrum-game/src/game/host.rs"
        provider = "crates/thrum-game/src/runtime.rs"
        self.write(reader, "fn read() { let _ = crate::runtime::Selected::default(); }")
        for kind in ("Page", "TripOutputs", "Page"):
            self.write(provider, "#[derive(Default)] pub struct Page; #[derive(Default)] pub struct TripOutputs; "
                       f"pub type Selected = {kind};")
            sites = self.inventory([provider])[1]["tick-authority"]
            self.assertEqual(sites, [(reader, 1)] if kind == "TripOutputs" else [])

    def test_every_frame_consumer_takes_a_publication(self):
        for module in ("frame", "frame/labels", "game/screen", "game/figures/driver", "game/adapters", "sketch", "sound"):
            with self.subTest(module=module):
                self.runtime_case("game", {module + ".rs": "impl crate::game::TestGame {}"},
                                  {"live-authority"})
                self.runtime_case("game", {module + ".rs": "type S = crate::game::session::RunSession; fn show(_: &S) {}"},
                                  {"live-authority"})
                for kind, expected in (("PublicationPage", set()), ("WorldRun", {"live-authority"})):
                    files = {"run.rs": f"pub struct {kind}; pub struct Scene(pub {kind});",
                             module + ".rs": "fn show(_: &crate::run::Scene) {}"}
                    self.runtime_case("game", files, expected, "run.rs")
        # Host adapters can drive a frame. A cutscene called frame is still game policy.
        for module in ("game/host/screen", "game/host/frame"):
            self.runtime_case("game", {module + ".rs": "impl crate::game::TestGame {}"}, set())

    def test_readers_can_receive_rules_but_cannot_recover_the_live_game(self):
        for module in ("presentation", "playtest/turn"):
            for stored, expected in [
                    ("pub struct Part(pub TestGame); pub struct Loan(pub Part);", True),
                    ("pub enum Loan { InUse(Box<Loan>), Live(TestGame) }", True),
                    ("pub struct Loan(pub fn() -> TestGame);", True),
                    ("type Get = dyn Fn() -> TestGame; pub struct Loan(pub Box<Get>);", True),
                    ("type Rule = dyn Fn(&mut TestGame); pub struct Loan(pub Box<Rule>);", False),
                    ("pub struct Loan(pub fn(&mut TestGame));", False),
                    ("pub struct Candidate(pub u32); pub struct Loan(pub Candidate);", False),
                    ("pub struct Loan { pub page: u32, #[cfg(test)] pub trial: TestGame }", False)]:
                files = {"game.rs": "pub struct TestGame; " + stored,
                         module + ".rs": "fn read(_: crate::game::Loan) {}"}
                self.runtime_case("game", files, {"live-authority"} if expected else set(), "game.rs")

    def test_reader_rechecks_a_provider_edit_even_when_the_signature_does_not_change(self):
        base = "crates/thrum-game/src/"
        self.snippets(warm=True)
        reader = base + "presentation.rs"
        provider = base + "game.rs"
        self.write(reader, "fn read(_: crate::game::Loan) {}")
        for field in ("Page", "TestGame", "Page"):
            self.write(provider, f"pub struct TestGame; pub struct Page; pub struct Loan(pub {field});")
            sites = self.inventory([provider])[1]["live-authority"]
            self.assertEqual({p for p, _ in sites}, {reader} if field == "TestGame" else set())

    def test_registry_aliases_and_immutable_or_lock_only_statics(self):
        for decl in ("static S: Mutex<Vec<u8>> = Mutex::new(Vec::new());",
                     "static S: LazyLock<RwLock<Run>> = LazyLock::new(make);",
                     "use std::sync::{Mutex as L}; type Book = L<Vec<u32>>; static S: Book = make();",
                     "use std::{sync::{LazyLock as Once, RwLock as Lock}}; static S: Once<Lock<Map>> = make();",
                     "use std::cell::Cell as Slot; static S: Slot<bool> = make();",
                     "use std::{thread_local as slot}; slot! { static T: u8 = 0; }",
                     "static mut S: u8 = 0;"):
            self.runtime_case("audio", {"draw_tests.rs": decl}, {"runtime-registry"})
        files = {"lib.rs": "mod live; use std::sync::Mutex as Gate;",
                 "live.rs": "static S: super::Gate<Vec<()>> = make();"}
        self.runtime_case("audio", files, {"runtime-registry"}, "lib.rs")
        for decl in ("static S: OnceLock<&str> = OnceLock::new();",
                     "static S: LazyLock<Vec<u32>> = LazyLock::new(make);",
                     "static S: Mutex<()> = Mutex::new(());",
                     "use std::sync::Mutex as Gate; static S: Gate<()> = Gate::new(());",
                     "#[cfg(test)] fn probe() { static S: Mutex<u8> = make(); }"):
            self.runtime_case("audio", {"live.rs": decl}, set())


    def test_no_session_input_can_initialize_a_process_cell(self):
        static = "static CELL: std::sync::OnceLock<String> = std::sync::OnceLock::new(); "
        for decl in (
                "static FOLDER: OnceLock<PathBuf> = OnceLock::new(); "
                "fn keep_in(folder:&Path) { let _ = FOLDER.set(folder.to_owned()); }",
                static + "fn init(s: &str) { CELL.get_or_init(|| s.to_owned()); }",
                static + "fn init(s: String) { assert!(CELL.set(s).is_ok()); }",
                static + "fn init(s: String) { let a = &CELL; debug_assert!(OnceLock::set(a,s).is_ok()); }",
                static + "fn init(s:&str){let v=s;let dest=&CELL;let _=dest.set(v.to_owned());}",
                static + "impl Run { fn publish(&self) { let _=CELL.set(self.name.clone()); } }",
                static + 'fn save(s:String){CELL.get_or_init(move || format!("{s}"));}',
                "use std::sync::{OnceLock as Store}; type Entry=Store<String>; static A:Entry=Store::new();"
                "fn save(s:String) { let _=Store::set(&A,s); }",
                "fn store(s:String) {" + static + "let _=CELL.try_insert(s);}",
                "fn store(s:String) { static CELL: once_cell::sync::OnceCell<String> = make();"
                "let _=CELL.get_or_try_init(|| Ok(s)); }"):
            self.runtime_case("audio", {"lib.rs": decl}, {"runtime-registry"})
        files = {"lib.rs": "mod values; use values::DATA as HERE; fn save(s:String){let _=HERE.set(s);}",
                 "values.rs": "pub static DATA: std::sync::OnceLock<String> = std::sync::OnceLock::new();"}
        for changed in files:
            self.runtime_case("audio", files, {"runtime-registry"}, changed)
        for decl in (
                static + 'fn load() { CELL.get_or_init(|| "always".to_owned()); }',
                static + "fn load(s:String) { let _=CELL.get(); log(s); }",
                static + "#[cfg(test)] fn check(v:String) { CELL.set(v).unwrap(); }",
                static + "fn put(local:&Run,s:String) { local.slot.set(s).unwrap(); }",
                "struct Run { slot: OnceLock<String> } impl Run { fn start(&self,path:String) {"
                "self.slot.set(path).unwrap();} }",
                "static START: OnceLock<fn()->X> = OnceLock::new(); fn install(f:fn()->X){let _=START.set(f);}",
                "static SHELL: OnceLock<Proxy> = OnceLock::new(); fn run(game:Game){"
                "let event_loop=create(); SHELL.set(event_loop.proxy()).unwrap(); start(game); }"):
            self.runtime_case("audio", {"lib.rs": decl}, set())

    def test_a_selector_cannot_store_a_session_inside_an_enum(self):
        for variants, expected in (("Direct, Parallel", set()), ("Direct, Run(PathBuf)", {"runtime-registry"}),
                                   ("Direct, Value { name: String }", {"runtime-registry"}),
                                   ('Direct, #[cfg(feature="a")] Hold(u32)', {"runtime-registry"})):
            files = {"modes.rs": "pub enum Mode {" + variants + "}",
                     "lib.rs": "mod modes; use modes::Mode as Arm; "
                     "static SETTING: OnceLock<Option<Arm>> = OnceLock::new();"
                     "fn install(arm:Arm) { SETTING.get_or_init(|| Some(arm)); }"}
            self.runtime_case("audio", files, expected, "modes.rs")
        # A collection of fieldless choices is arbitrary data.
        self.runtime_case("audio", {"lib.rs": "enum Mode { Direct, Parallel }"
            "static TABLE:OnceLock<Vec<Mode>>=make();fn save(data:Vec<Mode>){let _=TABLE.set(data);}"},
            {"runtime-registry"})

    def test_a_bounded_scheduler_cannot_hide_a_dynamic_registry(self):
        for state, rules in (("[Option<Task>;2]", set()), ("Book<u64, Task>", {"runtime-registry"}),
                             ("std::collections::BTreeMap<Key,Task>", {"runtime-registry"}),
                             ("std::collections::HashSet<Task>", {"runtime-registry"})):
            files = {"lib.rs": "mod slots; use slots::Jobs; struct Pool { calls: Jobs, ready: Condvar } "
                     "static POOL:Pool=Pool::new();",
                     "slots.rs": "use std::collections::{HashMap as Book}; "
                     "type Slots = " + state + "; pub struct Jobs(std::sync::Mutex<Slots>);"}
            self.runtime_case("audio", files, rules, "slots.rs")

    def test_a_closed_initializer_computes_its_own_values(self):
        head = "static TABLE:OnceLock<Vec<usize>>=make();fn table(count:usize){TABLE.get_or_init(||"
        for body,expected in (("{let count=1; vec![count]}", set()), ("(0..3).map(|count|count).collect()", set()),
                              ("{let count=count+1; vec![count]}", {"runtime-registry"}),
                              ("{let _=format!(\"count\");vec![]}", set())):
            self.runtime_case("audio", {"lib.rs": head + body + ");}"}, expected)

    def test_persistent_storage_follows_the_fields_inside_a_static(self):
        for lock, rules in (("Lock<Vec<()>>", {"runtime-registry"}), ("Lock<()>", set()), ("Vec<u8>", set())):
            files = {"lib.rs": "mod fields; use fields::Record as Entry; static DATA: LazyLock<Entry>=make();",
                     "fields.rs": "use std::sync::Mutex as Lock; pub struct Record(Inner); "
                     "struct Inner { table: " + lock + ", #[cfg(test)] capture: Lock<String> }"}
            self.runtime_case("audio", files, rules, "fields.rs")
        self.runtime_case("audio", {"lib.rs": "struct Record(OnceLock<Mutex<Map>>); "
                          "static TABLE:OnceLock<Record>=make();"}, {"runtime-registry"})

    def test_aliases_and_private_globs_reach_the_named_provider(self):
        for crate, low, high in (("game", "definition", "host"), ("render", "graph", "runtime")):
            root = f"mod {low}; mod {high};"
            files = {f"{low}.rs": "use sdk::H;", f"{high}.rs": "pub struct H;"}
            for dst, expected in ((high, {"module-direction"}), (low, set())):
                self.runtime_case(crate, {**files,
                    "lib.rs": f"extern crate self as sdk; {root} pub use {dst}::H;",
                    low + ".rs": "pub struct H; fn read() -> sdk::H { sdk::H }"}, expected, "lib.rs")
            self.runtime_case(crate, {**files, "lib.rs": root, low + ".rs":
                f"extern crate self as sdk; fn read() -> sdk::{high}::H {{ sdk::{high}::H }}"},
                {"module-direction"})
            bridge = "play" if crate == "game" else "present"
            self.runtime_case(crate, {**files,
                "lib.rs": f"{root} mod {bridge} {{ pub use crate::{high}::*; }} use {bridge}::*;",
                low + ".rs": "use crate::H;"}, {"module-direction", "module-reexport"})
            # The private globs also need to terminate when following an unknown name.
            self.runtime_case(crate, {"lib.rs": f"mod {low};", low + ".rs":
                "mod a { use super::b::*; type A = Unknown; } mod b { use super::a::*; }"},
                {"module-cycle"})

    def test_inline_and_file_variants_cannot_hide_or_revive_each_other(self):
        files = {"host.rs": "pub struct H;", "definition.rs": "#![cfg(test)]"}
        self.runtime_case("game", {**files, "lib.rs":
            "mod host; #[cfg(unix)] mod definition; #[cfg(not(unix))] mod definition { use crate::host::H; }"},
            {"module-direction"})
        self.runtime_case("game", {"lib.rs":
            "mod host; #[cfg(test)] mod definition; #[cfg(not(test))] mod definition {}",
            "host.rs": "pub struct H;", "definition.rs": "use crate::host::H;"}, set())
        for cfg, expected in (("test", set()), ("not(test)", {"module-direction"})):
            attr = f"#[cfg({cfg})]"
            for body in ("enum E { ATTR Item(crate::host::H), Other }",
                         "fn f(ATTR _: crate::host::H) {}",
                         "fn f() { match true { ATTR true => { let _ = crate::host::H; }, _ => () } }",
                         "fn f() { let _ = Row { ATTR h: crate::host::H }; }"):
                self.runtime_case("game", {"lib.rs":"mod definition; mod host;", "host.rs":"pub struct H;",
                    "definition.rs":body.replace("ATTR", attr)}, expected)
        self.runtime_case("game", {"lib.rs": '#[cfg_attr(unix, path = "host.rs")] mod definition;',
                                   "host.rs": "pub struct H;"}, {"path-attribute"})

    def test_a_bot_turn_only_borrows_a_published_view_in_a_mixed_module(self):
        legacy = "fn bot(_: impl FnMut(&mut TestGame)) {} "
        for snippet in ("fn turn(_: impl FnMut(&mut Client)) {}",
                        "impl Playtest { fn turn(&self, _: &mut Client) {} }",
                        "enum Bot { Legacy(fn(&mut TestGame)), Turn(fn(&mut Client)) }",
                        "struct BotTurn<'a> { live: &'a Client }",
                        "use crate::BotTurn as Observe; impl Observe { fn get(&self, _: &Client) {} }"):
            self.runtime_case("game", {"playtest.rs": "use crate::TestGame as Client; " + legacy + snippet},
                              {"live-authority"})
            self.runtime_case("game", {"playtest.rs": "use crate::PublishedView as Client; " + legacy + snippet},
                              set())
        self.runtime_case("game", {"presentation.rs":
            "use crate::runtime::{Candidate as InFlight}; fn draw(_: &InFlight) {}"}, {"live-authority"})

    def test_a_schema_is_independent_of_module_paths_within_macro_arguments(self):
        for source in ('concat!(module_path!(), "::Score")', 'std::any::type_name::<Score>()', 'full::<Score>()'):
            self.runtime_case("game", {"data.rs": "use std::any::type_name as full; "
                "impl Data for Score { const SCHEMA: &str = " + source + "; }"}, {"engine-schema"})
        self.runtime_case("game", {"data.rs": 'impl Data for Score { const SCHEMA: &str = "module_path!()"; }'},
                          set())

    def test_a_static_cannot_claim_the_precompile_collection_by_name(self):
        for declaration in ("static REGISTRY: Mutex<Session> = make();",
                            "static mut REGISTRY: LazyLock<Mutex<Registry>> = make();",
                            "thread_local! { static REGISTRY: Cell<u8> = make(); }"):
            self.runtime_case("game", {"library.rs": declaration}, {"runtime-registry"})
        self.runtime_case("game", {"library.rs": "static REGISTRY: LazyLock<Mutex<Registry>> = make();"}, set())
        self.runtime_case("audio", {"lib.rs": "mod turns; use std::thread_local as slot;",
            "turns.rs": "use super::slot as own; wrapper!(own! { static DATA: u32 = 0; });"},
            {"runtime-registry"}, "lib.rs")

    def test_production_shader_checks_follow_cfg_across_test_looking_paths(self):
        code = ('const WGSL: &str = "struct ViewRecord { x: f32 }"; '
                'fn draw() { let _ = shader.contains("fn light"); let _ = shader.replace("x","y"); }')
        for alternative, rules in (("", set()), ("#[cfg(not(test))] mod draw_tests;",
                {"shader-sniff", "shader-text-edit", "shader-record"})):
            self.runtime_case("render", {"lib.rs":"mod graph;",
                "graph.rs":"#[cfg(test)] mod draw_tests; " + alternative, "graph/draw_tests.rs":code}, rules)

    def test_unchanged_local_matches_use_the_source_digest_and_one_root_per_package(self):
        (self.root / "target").mkdir()
        clean = "crates/engine/build.rs"
        self.write(clean, "// clean\r\n")
        for stem in ("one", "two"):
            self.write(f"crates/engine/src/{stem}.rs", f'const A: &str = include_str!("{stem}");')
        self.assertEqual(self.sites("package-reach"), [])
        sources = shapes.rust_imports.Sources(self.root)
        resolved, resolve, text = [], Path.resolve, sources.text

        def resolving(path):
            resolved.append(path)
            return resolve(path)

        def reading(path, **options):
            self.assertNotEqual(clean, path)
            return text(path, **options)

        with patch.object(sources, "text", reading), patch.object(Path, "resolve", resolving):
            self.assertEqual(shapes.inventory(self.root, sources=sources)[1]["package-reach"], [])
        self.assertEqual(resolved.count(self.root / "crates/engine"), 1)
        for stem in ("one", "two"):
            self.assertIn(self.root / f"crates/engine/src/{stem}", resolved)
        self.write(clean, "// clean\r\n#[allow(x)]")
        self.assertEqual(self.sites("lint-suppression"), [(clean, 2)])

    def test_cached_matches_recheck_role_child_tests_and_include_destinations(self):
        (self.root / "target").mkdir()
        base = "crates/engine/src/"
        self.write(base + "lib.rs", "#[cfg(windows)] mod os;")
        self.write(base + "os.rs", "fn check() {}")
        nested = base + "nested/lib.rs"
        self.write(nested, 'const TEXT: &str = include_str!("../note");')
        self.write(base + "note", "in")
        self.write("crates/thrum-render/src/graph.rs", "#[cfg(test)] mod inspect;")
        source = "crates/thrum-render/src/graph/inspect.rs"
        self.write(source, 'fn draw() { shader.contains("fn light"); }')
        self.assertFalse(self.sites("shader-sniff"))
        with patch.object(shape_matchers, "local_sites", side_effect=AssertionError):
            self.assertFalse(self.sites("whole-file-gpu-gate"))
            self.assertFalse(self.sites("package-reach"))
        self.write(base + "os.rs", "#[test] fn check() {}")
        self.write("crates/thrum-render/src/graph.rs", "mod inspect;")
        # A new owner changes the allowed reach of an untouched include.
        self.write(base + "nested/Cargo.toml", '[package]\nname = "nested"\n')
        for rule, expected in (("shader-sniff", source), ("whole-file-gpu-gate", base + "lib.rs"),
                               ("package-reach", nested)):
            self.assertEqual(self.counted(rule), [expected])
        self.write("target/source-shapes.json", "interrupted")
        self.assertEqual(self.counted("shader-sniff"), [source])

    def test_a_warm_shader_read_uses_its_bytes_and_brackets_every_nested_expression(self):
        (self.root / "target").mkdir()
        path = "crates/thrum-render/src/paint.wgsl"
        bad = "let a = call(0, v[mask & n + 3], (x << 1 + y));"
        good = "let a = call(0, v[mask&(n + 3)], (x <<(1+y))); "
        self.write(path, bad)
        old = (self.root / path).stat()
        self.assertEqual(self.sites("shader-brackets"), [(path, 1), (path, 1)])
        self.write(path, good.ljust(len(bad)))
        os.utime(self.root / path, ns=(old.st_atime_ns, old.st_mtime_ns))
        self.assertFalse(self.sites("shader-brackets"))
        self.write(path, bad)
        self.assertTrue(self.found("shader-brackets", path))

    def test_table_cannot_inherit_a_new_default_hook_on_either_side_of_a_quick_edit(self):
        self.snippets()
        api = "crates/thrum-render/src/contribution.rs"
        table = "crates/thrum-render/src/contribution/list.rs"
        self.write(api, "pub trait FeatureDraw { fn draw(&self) {} fn pick(&self) {} }")
        self.write(table, "impl FeatureDraw for FeatureTable { fn draw(&self) {} /* fn pick(&self) {} */ }"
                          "impl FeatureDraw for Probe { fn pick(&self) {} }")
        for changed in (api, table):
            self.assertTrue(self.found("feature-forwarding", changed))
        self.write(table, "impl crate::contribution::FeatureDraw for FeatureTable { fn draw(&self) {} fn pick(&self) {} }")
        self.assertEqual(self.found("feature-forwarding", table), [])

    def test_forwarding_follows_a_protocol_out_of_its_reexport(self):
        self.snippets()
        src = "crates/thrum-render/src/"
        facade, api, table = [src + f for f in ("contribution.rs", "features/entry.rs", "contribution/list.rs")]
        self.write(facade, "pub use crate::features::entry::FeatureDraw;")
        self.write(api, "pub trait FeatureDraw { fn draw(&self) {} fn pick(&self) {} }")
        self.write(table, "impl FeatureDraw for FeatureTable { fn draw(&self) { fn pick() {} } }")
        for changed in (api, table, facade):
            self.assertIn(f"{api}:1: feature-forwarding:", " ".join(self.found("feature-forwarding", changed)))
        self.assertEqual(self.inventory()[1]["feature-forwarding"], [(api, 1)])
        self.write(table, "impl crate::FeatureDraw for FeatureTable { fn draw(&self) {} fn pick(&self) {} }")
        self.assertFalse(self.found("feature-forwarding", table))
        self.write(api, "pub use crate::passes::FeatureDraw;")
        self.assertTrue(self.found("feature-forwarding", api), "a missing protocol cannot disable this wall")
        moved = src + "passes.rs"
        self.write(moved, "pub trait FeatureDraw { fn draw(&self) {} fn pick(&self) {} }")
        self.assertFalse(self.found("feature-forwarding", moved))
        self.write(moved, "pub trait FeatureDraw { fn draw(&self) {} fn pick(&self) {} fn trace(&self) {} }")
        self.assertTrue(self.found("feature-forwarding", moved))


    def test_feature_forwarding_uses_the_declaring_modules_test_condition(self):
        self.snippets()
        src = "crates/thrum-render/src/"
        root, owner, api, helper = [src + f for f in (
            "lib.rs", "features.rs", "features/draw_tests.rs", "features/helper.rs")]
        self.write(root, "mod features;")
        self.write(owner, '#[cfg(any(test, feature = "draw"))] mod draw_tests; #[cfg(test)] mod helper;')
        self.write(helper, "trait FeatureHelper { fn helper(&self) {} }")
        hooks = "trait FeatureDraw { fn draw(&self) {} fn pick(&self) {} }\nstruct FeatureTable;\n"
        table = "impl FeatureDraw for FeatureTable { fn draw(&self) {}"
        self.write(api, hooks + table + " }")
        self.check_forwarding(api, api, owner)
        self.write(api, hooks + table + " fn pick(&self) {} }")
        self.check_forwarding(None, helper)
        self.write(owner, '#[cfg(test)] mod draw_tests; mod helper;')
        self.check_forwarding(helper, owner)

    def test_the_forwarder_becoming_test_only_still_checks_the_live_protocol(self):
        self.snippets()
        src = "crates/thrum-render/src/"
        root, api, table = [src + f for f in ("lib.rs", "features.rs", "features/forward_tests.rs")]
        self.write(root, "mod features;")
        self.write(api, "trait FeatureDraw { fn draw(&self) {} } struct FeatureTable; mod forward_tests;")
        body = "impl super::FeatureDraw for super::FeatureTable { fn draw(&self) {} }"
        self.write(table, body)
        self.check_forwarding(None, table)
        self.write(table, "#![cfg(test)]\n" + body)
        self.check_forwarding(api, table)

    def test_view_state_and_blanket_can_move_independently_of_the_table(self):
        self.snippets()
        src = "crates/thrum-render/src/"
        view, erased, table = [src + f for f in ("features/view_state.rs", "features/erased.rs", "contribution/list.rs")]
        self.write(view, "trait RenderFeature { fn create_view(&self) {} } "
                         "trait FeatureViews { fn camera_storage(&self) {} }")
        self.write(erased, "impl<F: RenderFeature> FeatureViews for F { fn camera_storage(&self) {} }")
        self.write(table, "impl RenderFeature for FeatureTable { fn create_view(&self) {} }")
        self.assertFalse(self.found("feature-forwarding", view))
        self.write(erased, "impl<F: RenderFeature> FeatureViews for F {}")
        for changed in (view, erased, table):
            self.assertIn(f"{view}:1: feature-forwarding:", " ".join(self.found("feature-forwarding", changed)))

    def test_production_and_erased_view_hooks_both_need_forwarding(self):
        self.snippets()
        api = "crates/thrum-render/src/contribution.rs"
        table = "crates/thrum-render/src/contribution/list.rs"
        traits = ("trait RenderFeature { fn create_view(&self) {} }"
                  "trait FeatureViews { fn camera_storage(&self) {} }")
        blanket = "impl<F: RenderFeature> FeatureViews for F { fn camera_storage(&self) {} }"
        self.write(api, traits + blanket)
        self.write(table, "impl RenderFeature for FeatureTable {}")
        self.assertTrue(self.found("feature-forwarding", table))
        self.write(table, "impl RenderFeature for FeatureTable { fn create_view(&self) {} }")
        self.assertEqual(self.found("feature-forwarding", api), [])
        self.write(api, traits + blanket.replace("camera_storage", "another_name"))
        self.assertTrue(self.found("feature-forwarding", api))

    def test_engine_schemas_survive_module_moves_and_have_a_single_owner(self):
        self.snippets()
        root = "crates/thrum-game/src/"
        file = root + "profile.rs"
        name = '#[thrum_schema("thrum::Seat", "players")]'
        item = "#[derive(crate::Component, Copy)] pub struct Seat(pub u8);"
        stable = item.replace(" pub struct", f" {name} pub struct")
        self.pair("engine-schema", item, stable, file)
        self.pair("engine-schema", item + " // " + name, stable, file)
        self.pair("engine-schema", stable.replace("thrum::Seat", "thrum::src::Seat"), stable, file)
        self.pair("engine-schema", stable.replace("pub struct", "pub(crate) struct"),
                  stable.replace("pub struct", "pub(crate) struct").replace("thrum::Seat", "thrum::__internal::player::Seat"), file)
        self.pair("engine-schema", "impl Data for Seat { const SCHEMA: &str = module_path!(); }",
                  'impl Data for Seat { const SCHEMA: &str = "thrum::Seat"; }', file)
        self.write(file, stable)
        self.write(root + "lib.rs", "#[cfg(test)] mod witness;")
        self.write(root + "witness.rs", item)
        self.assertEqual(self.found("engine-schema", file), [])
        self.write(root + "second.rs", stable)
        self.assertTrue(self.found("engine-schema", file))
        self.write(root + "second.rs", "")
        self.write(root + "lib.rs", "mod witness;")
        self.assertTrue(self.found("engine-schema", file))

    def test_parser_reports_every_required_field_decision(self):
        # A new owner or method can otherwise fall between the Rust visitor and Python policy.
        self.snippets()
        path = "crates/thrum-game/src/game/session/controls.rs"
        methods = [f"impl {owner} {{ fn {job}(&mut self) {{}} }}"
                   for owner, jobs in shapes.rust_imports.CODECS.items() for job in sorted(jobs)]
        self.write(path, "\n".join(methods))
        reported = set(self.sites("exhaustive-owner"))
        missing = [method for line, method in enumerate(methods, 1) if (path, line) not in reported]
        self.assertEqual(missing, [])

    def test_branch_reset_keeps_one_exhaustive_binding(self):
        self.snippets()
        path = "crates/thrum-game/src/game/session/controls.rs"
        start = "impl InputQueue { fn discard_staged(&mut self) { "
        good = start + "let Self { inputs, sampler: _ } = self; inputs.clear(); } }"
        self.pair("exhaustive-owner", start + "self.inputs.clear(); } }", good, path)
        self.pair("exhaustive-owner", start + "let Self { inputs, .. } = self; } }", good, path)

    def test_state_codec_must_keep_its_field_check(self):
        self.snippets()
        path = "crates/thrum-game/src/runtime/image.rs"
        for owner, method in (("RandomStreams", "encode_digest"), ("RosterState", "write_image"),
                              ("OfferBook", "encode_entries"), ("AuthorityState", "encode_with_resources"),
                              ("NavAuthorityState", "write"), ("EntryCounts", "restore")):
            with self.subTest(owner=owner):
                start = f"impl super::{owner} {{ fn {method}(&self) {{ "
                self.pair("exhaustive-owner", start + "write(self.a); /* let Self { a } = self; */ } }",
                          start + "let Self { a, b: _ } = self; write(a); } }", path)
        self.pair("exhaustive-owner", "impl Clone for super::ScenePhaseState { fn clone_from(&mut self, x: &Self) { self.a = x.a; } }",
                  "impl Clone for super::ScenePhaseState { fn clone_from(&mut self, x: &Self) { let Self { a } = x; self.a = *a; } }", path)
        self.pair("exhaustive-owner", "impl TransformHierarchy { fn read_image() -> Self { Self::default() } }",
                  "impl TransformHierarchy { fn read_image() -> Self { Self { tree, cuts } } }", path)
        self.pair("exhaustive-owner", "impl EntryCounts { fn write_image(self) { let Self { stays, .. } = self; } }",
                  "impl EntryCounts { fn write_image(self) { let Self { stays, piece } = self; } }", path)
        self.pair("exhaustive-owner", "impl Input { fn capture(tick: &TickInputs) { write(tick.frames); } }",
                  "impl Input { fn capture(tick: &TickInputs) { let TickInputs { frames } = tick; write(frames); } }",
                  "crates/thrum-game/src/game/recording.rs")
        self.pair("exhaustive-owner", "impl WorldShape { fn compare(&self) { let Self { scenes, .. } = self; } }",
                  "impl WorldShape { fn compare(&self) { let Self { scenes, maps: _ } = self; } }", path)

    def test_state_codec_check_ignores_neighbors_and_test_helpers(self):
        self.snippets()
        path = "crates/thrum-game/src/run/future_codec.rs"
        self.write(path, "impl RandomStreams { fn advance(&self) { run(self.seed) } } "
                   "impl Score { fn write_image(&self, x: &RandomStreams) { write(x.seed); } } "
                   "#[cfg(test)] mod tests { impl Player { fn read_image() -> Self { todo!() } } }")
        self.assertEqual(self.found("exhaustive-owner", path), [])

    def test_exhaustive_state_and_device_contracts(self):
        self.snippets()
        path = "crates/thrum-game/src/run/codec.rs"
        self.pair("exhaustive-owner", "impl AuthorityState { fn write_image(&self) { let Self { a, .. } = self; } }",
                  "impl AuthorityState { fn write_image(&self) { let Self { a, b } = self; use_bytes(&a[..]); } }", path)
        self.pair("exhaustive-owner", "let RosterState { seats, .. } = roster;",
                  "let RosterState { seats, time } = roster;", path)
        self.pair("exhaustive-owner", "FeatureCapabilities { rain: true, ..Default::default() }",
                  "FeatureCapabilities { rain: true, sound: false }", "crates/thrum-render/src/features.rs")
        self.pair("exhaustive-owner", "let TickInputs { frames, .. } = input;",
                  "let TickInputs { frames, events } = input;", "crates/thrum-game/src/game/recording.rs")
        self.pair("exhaustive-owner", "impl Clone for TickInputs { fn clone_from(&mut self, input: &Self) { let Self { frames, .. } = input; } }",
                  "impl Clone for TickInputs { fn clone_from(&mut self, input: &Self) { let Self { frames, events } = input; } }",
                  "crates/thrum-game/src/run/input.rs")
        self.pair("exhaustive-owner", "crate::run::input::TickInputs { frames, ..Default::default() }",
                  "TickInputs::from_frames(frames)", "crates/thrum-game/src/game/multiplayer.rs")
        self.pair("exhaustive-owner", "HostApp { ..old }", "HostApp { view, game }",
                  "crates/thrum-app/src/lib.rs")

    def test_no_live_authority_in_a_presenter_or_a_bot_turn(self):
        self.snippets()
        for module in ("presentation", "host/extract", "game/play/hosted/solids/extract", "playtest/bot"):
            self.pair("live-authority", "fn turn(game: &'a mut crate::TestGame) {}",
                      "fn turn(view: &PublishedWorld) {}", f"crates/thrum-game/src/{module}.rs")
        self.pair("live-authority", "fn show(g: &TestGame) {}", "fn show(g: &Snapshot) {}",
                  "crates/thrum-game/src/presentation/screen.rs")

    def test_only_a_positive_test_ancestor_exempts_a_fixture_registry(self):
        self.snippets()
        base = "crates/thrum-render/src/"
        self.write(base + "lib.rs", "#[cfg(test)] mod permit;\nmod runtime;")
        self.write(base + "runtime.rs", "#[cfg(all(test, unix))] mod mock;\n#[cfg(any(test, unix))] mod live;")
        self.write(base + "runtime/mock.rs", "mod support;")
        path = base + "runtime/live.rs"
        for child in ("permit.rs", "runtime/mock/support.rs", "runtime/live.rs"):
            self.write(base + child, "std::thread_local! { static FLAG: Cell<bool> = Cell::new(false); }")
        self.assertEqual(self.sites("runtime-registry"), [(path, 1)])
        self.assertEqual(self.inventory([path])[1]["runtime-registry"], [(path, 1)])
        self.assertFalse(self.inventory([base + "runtime/mock/support.rs"])[1]["runtime-registry"])

    def test_a_registry_cannot_enter_production_by_changing_only_its_parent(self):
        self.snippets()
        for crate in ("render", "game", "audio"):
            root = f"crates/thrum-{crate}/src/"
            child = root + "room/watch/id.rs"
            self.write(root + "lib.rs", "mod room;")
            self.write(root + "room.rs", "#[cfg(test)] mod watch;")
            self.write(root + "room/watch/mod.rs", "mod id;")
            self.write(child, "thread_local! { static FLAG: Cell<bool> = Cell::new(false); }")
            def found(*names):
                return self.inventory([root + name for name in names])[1]["runtime-registry"]

            self.assertFalse(found("room.rs"))
            self.write(root + "room.rs", "mod watch;")
            for changed in [("room.rs",), ("lib.rs",), ("room/watch/mod.rs", child)]:
                self.assertEqual(found(*changed), [(child, 1)])
            self.assertFalse(found("other.rs"))

    def test_runtime_registries_and_shader_sniffing(self):
        self.snippets()
        for snippet in ("thread_local! { static S: Cell<u32> = 0; }",
                        "static S: std::sync::OnceLock<Mutex<Map>> = OnceLock::new();",
                        "static S: LazyLock<RwLock<Index>> = LazyLock::new(make);",
                        "static mut S: u32 = 0;"):
            self.pair("runtime-registry", snippet, 'static S: OnceLock<&str> = OnceLock::new();',
                      "crates/thrum-game/src/run.rs")
        self.pair("shader-sniff", 'let lit = shader_source.contains("fn light(");',
                  'let lit = config.light; // shader_source.contains("fn a")',
                  "crates/thrum-render/src/synthetic.rs")

    def test_layering_counts_scoped_use_trees_and_paths(self):
        self.snippets()
        source = """use crate::{
    synthetic::{First, Second},
    atmosphere as sky,
    unrelated as synthetic,
};
fn frame() { super::synthetic::draw(); crate::atmosphere::prepare(); }
// crate::synthetic::comment
const LABEL: &str = "crate::synthetic::literal";
"""
        render = "crates/thrum-render/src/"
        expected = []
        for relative, lines in (
            ("graph.rs", [2, 3, 6, 6]),
            ("present/surface.rs", [2, 6]),
            ("runtime/frame.rs", [2, 6]),
            ("timing/query.rs", [2, 3, 6, 6]),
            ("contribution/graph.rs", []),
            ("runtime_helpers.rs", []),
            ("runtime/example_tests.rs", [2, 6]),
            ("runtime/tests/helper.rs", [2, 6]),
        ):
            self.write(render + relative, source)
            expected.extend((render + relative, line) for line in lines)
        self.assertCountEqual(self.sites("layering"), expected)

    def test_layering_ignores_test_only_modules_and_files(self):
        self.snippets()
        render = "crates/thrum-render/src/"
        self.write(render + "runtime.rs", """#[cfg(all(target_os = "macos", test))]
mod fixtures;
mod sandbox;
#[cfg(test)]
pub(crate) mod local {
    #[cfg(test)]
    mod sandbox;
    use crate::synthetic::Fixture;
}
#[cfg(any(test, feature = "drawing"))]
mod drawing { use crate::synthetic::Draw; }
""")
        reference = "use crate::synthetic::Fixture;"
        self.write(render + "runtime/fixtures.rs", reference)
        self.write(render + "runtime/fixtures/data.rs", reference)
        self.write(render + "runtime/sandbox.rs", reference)
        self.write(render + "runtime/standalone.rs", "#![cfg(test)]\n" + reference)
        self.assertCountEqual(self.sites("layering"), [
            (render + "runtime.rs", 11),
            (render + "runtime/sandbox.rs", 1),
        ])




    def test_test_readback(self):
        self.snippets()
        good = 'fn read() -> Vec<u8> { thrum_test_support::readback::buffer(&device, &queue, &source, ..) }'
        self.pair("test-readback", self.READBACK, good, "crates/engine/tests/gpu.rs")
        self.pair("test-readback", 'fn read() { encoder.map_buffer_on_submit(\n        &staging,\n        MapMode::Read,\n        ..,\n        |_| {},\n    );\n}',
                  'fn read() { let bytes = readback.wait(&device, queue.submit([encoder.finish()])); }',
                  "crates/engine/src/visibility/tests.rs")
        # Writing, comments and strings are not a readback.
        self.write("crates/engine/tests/gpu.rs", 'fn write(b: &wgpu::Buffer) { b.map_async(wgpu::MapMode::Write, .., |_| {}); }\n'
                   '// b.map_async(wgpu::MapMode::Read, .., |_| {});\nconst S: &str = "x.map_async(MapMode::Read, ..)";')
        self.assertEqual(self.sites("test-readback"), [])
        # The same code outside a test file, and in the kit itself, is not counted.
        self.write("crates/engine/tests/gpu.rs", "")
        self.write(".config/architecture.toml", self.KIT)
        for path in ("crates/engine/src/readback.rs", "crates/support/src/readback.rs",
                     "crates/support/src/readback/tests.rs", "crates/support/tests/readback.rs"):
            self.write(path, self.READBACK)
        self.assertEqual(self.sites("test-readback"), [])
        self.write("crates/support/src/readback.rs", "")
        self.write(".config/architecture.toml", "")
        self.assertEqual(len(self.sites("test-readback")), 2)

    def test_browser_retirement_cannot_map_around_the_shared_readback(self):
        self.snippets()
        path = "tests/mirror/tests/pool_gpu/retire.rs"
        header = '#[cfg(target_arch = "wasm32")]\nasync fn copy_buffer() {\n'
        for call in ("buffer.map_async(wgpu::MapMode::Read, .., |_| {});",
                     "encoder.map_buffer_on_submit(&buffer, wgpu::MapMode::Read, .., |_| {});"):
            self.write(path, header + "    " + call + "\n}\n")
            with self.subTest(call=call, scan="full"):
                self.assertEqual(len(self.sites("test-readback")), 1)
            with self.subTest(call=call, scan="changed"):
                self.assertIn(f"{path}:3: test-readback:", "\n".join(self.found("test-readback", path)))
        self.write(path, header +
                   "    let copy = thrum_test_support::readback::Readback::buffer(device, &mut encoder, source, ..);\n"
                   "    queue.submit([encoder.finish()]);\n"
                   "    copy.wait_async(device, timeout, Instant::now, pause).await;\n}\n")
        self.assertEqual(self.sites("test-readback"), [])
        self.assertEqual(self.found("test-readback", path), [])

    def test_test_readback_is_frozen(self):
        self.frozen("test-readback", self.READBACK,
                    'fn again(b: &wgpu::Buffer) { b.map_async(wgpu::MapMode::Read, .., |_| {}); }',
                    "crates/engine/tests/gpu.rs")


    def test_test_deadline(self):
        self.snippets()
        good = 'fn settle() { thrum_test_support::wait::until("settled", LIMIT, || done().then_some(())); }'
        self.pair("test-deadline", self.DEADLINE, good, "crates/engine/tests/clock.rs")
        self.pair("test-deadline", 'fn settle() { assert!(\n        std::time::Instant::now() <= deadline\n    );\n}', good,
                  "crates/engine/src/sim/tests.rs")
        # A timing bound on elapsed time, a comment and a string are not a hand-written deadline wait.
        self.write("crates/engine/tests/clock.rs", 'fn bound() { assert!(start.elapsed() < LIMIT); }\n'
                   '// assert!(Instant::now() < deadline);\nconst S: &str = "assert!(Instant::now() < deadline)";')
        self.assertEqual(self.sites("test-deadline"), [])
        self.write("crates/engine/tests/clock.rs", "")
        self.write(".config/architecture.toml", self.KIT)
        for path in ("crates/engine/src/clock.rs", "crates/support/src/wait.rs", "crates/support/src/tests.rs"):
            self.write(path, self.DEADLINE)
        self.assertEqual(self.sites("test-deadline"), [])

    def test_test_deadline_is_frozen(self):
        self.frozen("test-deadline", self.DEADLINE,
                    'fn again() { assert!(Instant::now() < deadline); }', "crates/engine/tests/clock.rs")


    # The counts that keep tests quick.





    def test_controls_limits_and_manifest_lines_use_one_source_snapshot(self):
        manifest = "crates/engine/Cargo.toml"
        controls = "examples/example-game/src/controls.rs"
        nextest = ".config/nextest.toml"
        engine = "crates/engine/src/lib.rs"
        self.write(".config/architecture.toml", '[boundaries]\ngame_manifest="examples/example-game/Cargo.toml"')
        self.write("examples/example-game/Cargo.toml", '[package]\nname="example-game"')
        self.write(controls, 'model.text("garden.label", "Label", "");')
        self.write(engine, 'const KEY: &str = "garden.label";')
        self.write(nextest, self.NEXTEST)
        package = '[package]\nname="engine"\n[lib]\ntest=false\ndoctest=false\n'
        separate = '[[test]]\nname="named"\n'
        self.write(manifest, package + '# Apart: the page loads this binary alone\n' + separate)
        source = shapes.rust_imports.Sources(self.root)
        for path in (manifest, controls, nextest):
            source.get(path)
        self.write(manifest, package + separate)
        self.write(controls, "")
        self.write(nextest, "")
        frozen = shapes.inventory(self.root, sources=source)[1]
        self.assertEqual(frozen["game-names"], [(engine, 1)])
        self.assertEqual(frozen["limit-exempt"], [(nextest, 10), (nextest, 11)])
        self.assertEqual(frozen["test-binary"], [])
        fresh = shapes.inventory(self.root)[1]
        self.assertEqual(fresh["game-names"], [])
        self.assertTrue(any(rule == "limit-exempt" for _, _, rule, _ in fresh["refused"]))
        self.assertEqual(fresh["test-binary"], [(manifest, 7)])

    def test_limit_exempt_counts_names_and_only_falls(self):
        self.write(".config/nextest.toml", self.NEXTEST)
        self.assertEqual(self.sites("limit-exempt"), [(".config/nextest.toml", 10), (".config/nextest.toml", 11)])
        self.committed()
        self.passes("limit-exempt")
        # A name added fails, with the remedy and the pattern entry that names the rule.
        self.write(".config/nextest.toml", self.NEXTEST.replace(
            "test(=module::drifts))\n", "test(=module::drifts))\n  | (binary_id(=engine::scene) & test(=slow))\n"))
        errors = self.refused("limit-exempt")
        self.assertIn(".config/nextest.toml:12: limit-exempt: ", errors)
        self.assertIn("make the test fast", errors)
        self.assertIn("patterns.md#the-smallest-world", errors)
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertTrue(shapes.check(self.root, tighten=True), "tighten cannot grant the new name")
        # A name removed is recorded, after which the count stands lower.
        self.write(".config/nextest.toml", self.NEXTEST.replace("  | (binary_id(=engine::scene) & test(=module::drifts))\n", ""))
        self.committed()
        self.write(".config/nextest.toml", self.NEXTEST)
        self.assertIn("exceeds historical low 1", self.refused("limit-exempt"))

    def test_limit_exempt_refuses_a_wide_override_and_a_later_default(self):
        self.write(".config/nextest.toml", self.NEXTEST)
        self.committed()
        for wide in ("binary_id(=engine::scene)", "package(engine)",
                     "(binary_id(=engine::scene) & test(settles))",
                     "(binary_id(=engine::scene) & test(=settles)) | binary(=gpu)"):
            self.write(".config/nextest.toml", self.NEXTEST + f"\n[[profile.default.overrides]]\nfilter = '{wide}'\n"
                       "slow-timeout = { period = \"10s\" }\n")
            errors = self.refused("limit-exempt")
            self.assertIn(".config/nextest.toml:15: limit-exempt: an override that changes the limit", errors)
            self.assertIn("patterns.md#the-smallest-world", errors)
        # An override that changes no limit is not counted, whatever it names.
        self.write(".config/nextest.toml", self.NEXTEST + "\n[[profile.default.overrides]]\nfilter = 'package(x)'\n"
                   "threads-required = 4\n")
        self.passes("limit-exempt")
        for default in ('{ period = "10s", terminate-after = 4 }', '{ period = "31s", terminate-after = 1 }',
                        '{ period = "10s", terminate-after = 6 }', '{ period = "10s" }', '"10s"',
                        '{ period = "2m", terminate-after = 1 }'):
            self.write(".config/nextest.toml", self.NEXTEST.replace(
                'slow-timeout = { period = "10s", terminate-after = 1 }', f"slow-timeout = {default}"))
            errors = self.refused("limit-exempt")
            self.assertIn(".config/nextest.toml:2: limit-exempt: the default limit on one test is missing, later", errors)
        self.write(".config/nextest.toml", self.NEXTEST.replace('"10s", terminate-after = 1', '"15s", terminate-after = 2'))
        self.passes("limit-exempt")
        # A deleted default is cargo-nextest's own, which stops no test.
        self.write(".config/nextest.toml", self.NEXTEST.replace(
            'slow-timeout = { period = "10s", terminate-after = 1 }\n', ""))
        self.assertIn(".config/nextest.toml:1: limit-exempt: the default limit on one test is missing",
                      self.refused("limit-exempt"))
        # A default written as a sub-table is read, and refused at its own header.
        table = '[profile.default.slow-timeout]\nperiod = "15s"\nterminate-after = {after}\n'
        config = self.NEXTEST.replace('slow-timeout = { period = "10s", terminate-after = 1 }\n', "")
        self.write(".config/nextest.toml", config + "\n" + table.format(after=4))
        self.assertIn(".config/nextest.toml:14: limit-exempt: the default limit", self.refused("limit-exempt"))
        self.write(".config/nextest.toml", config + "\n" + table.format(after=2))
        self.passes("limit-exempt")

    def test_game_startup_declarations_do_not_escape_an_individual_test(self):
        self.snippets()
        rule = "shared-test-declaration"
        shared = "crates/thrum-game/tests/save_compat.rs"
        declare = 'prefabs! { const PACK: Prefab = "pack"; }'
        self.pair(rule, declare, 'let source = r#"' + declare + '"#;', shared)
        self.pair(rule, 'fn one() { thrum::prefabs /* link */ ! (pub(crate) const P: Prefab = "p";); }',
                  'fn one() { thrum::__library_load_scope(|| PACK.__register()); }', shared)
        self.pair(rule, 'use thrum::ids as names; names! [#[doc = "unit"] pub const A: Id<Unit> = "a";]',
                  '// ids! { const A: Id<Unit> = "a"; }', "crates/thrum-game/src/game/tests/ids.rs")
        self.pair(rule, '#[cfg(test)] mod example { ' + declare + ' }',
                  'prefabs!(A Ia 0, B Ib 1);', "crates/thrum-game/src/save/kept.rs")
        for path in ("crates/thrum-game/src/bin/fixture.rs", "crates/thrum-game/test-fixtures/one.rs",
                     "examples/game/src/lib.rs"):
            self.write(path, declare)
            self.assertEqual(self.found(rule, path), [])
        self.write(shared, "\n" + declare)
        self.assertEqual(self.sites(rule), [(shared, 2)])

    def test_test_binary_refuses_a_second_target_without_a_reason(self):
        self.write("crates/engine/tests/it.rs", "mod scene_more;\n")
        self.write("crates/engine/tests/scene.rs", "#[test]\nfn settles() {}\n")
        self.write("crates/engine/tests/flow/main.rs", "mod helper;\n")
        self.write("crates/engine/tests/flow/helper.rs", "")
        self.write("crates/engine/tests/support/mod.rs", "")
        self.write("crates/listed/Cargo.toml", '[package]\nname = "listed"\nautotests = false\n\n'
                   '# Apart: too short a reason\n[[test]]\nname = "kept"\npath = "tests/support/kept.rs"\n\n'
                   '[[test]]\nname = "probe"\nrequired-features = ["probe"]\n\n'
                   '# Apart: a wasm32 program the browser runner loads whole,\n# as a page.\n'
                   '[[test]]\npath = "tests/page.rs"\nname = "page"\n')
        self.write("crates/listed/tests/support/kept.rs", "")
        self.write("crates/listed/tests/ignored.rs", "")
        # A helper module, `it`, a file under autotests = false and a target with its reason are not counted.
        self.assertEqual(sorted(self.sites("test-binary")),
                         [("crates/engine/tests/flow/main.rs", 1), ("crates/engine/tests/scene.rs", 1),
                          ("crates/listed/Cargo.toml", 7), ("crates/listed/Cargo.toml", 11)])
        self.committed()
        self.passes("test-binary")
        self.write("crates/engine/tests/drift.rs", "#[test]\nfn drifts() {}\n")
        errors = self.refused("test-binary")
        self.assertIn("crates/engine/tests/drift.rs:1: test-binary: 1 above historical file count 0", errors)
        self.assertIn("`mod <file>;` in tests/it.rs", errors)
        self.assertIn("`# Apart: ", errors)
        self.assertIn("patterns.md#an-existing-test-binary", errors)

    def test_quick_checks_a_new_unit_test_against_its_unchanged_target_flags(self):
        manifest = "crates/engine/Cargo.toml"
        parent = "crates/engine/src/lib.rs"
        child = "crates/engine/src/lower.rs"
        self.write(parent, "mod lower;\n")
        self.write(child, "#[test]\nfn distance() {}\n")
        self.assertIn("test = false", "\n".join(self.found("test-flags", child)))
        self.write(manifest, '[package]\nname = "engine"\n[lib]\ndoctest = false\n')
        self.assertEqual(self.found("test-flags", child), [])
        self.write(manifest, '[package]\nname = "engine"\n[lib]\ntest = false\ndoctest = false\n')
        self.assertIn("test = false", "\n".join(self.found("test-flags", manifest)))
        self.write(child, "")
        self.assertEqual(self.found("test-flags", parent), [])
        self.write(manifest, '[package]\nname = "engine"\n[lib]\ndoctest = false\n')
        (self.root / child).unlink()
        self.assertIn("holds no unit test", "\n".join(self.found("test-flags", child)))

    def test_unit_and_doc_flags_use_the_same_source_as_the_parser(self):
        folder = Path("crates/engine")
        path = (folder / "src/lib.rs").as_posix()
        self.write(path, "/// ```\r\n/// let _ = 1;\r\n/// ```\r\n#[test]\r\nfn checked() {}")
        owners = {folder: {"package": {"name": "engine"}, "lib": {"test": False, "doctest": False}}}
        source = shapes.rust_imports.Sources(self.root)
        source.get(path)
        # Replacing the file between consumers cannot produce two versions within one inventory.
        self.write(path, "")
        self.assertEqual(len(shape_matchers.test_flags([path], owners, source)), 2)
        self.assertEqual(shape_matchers.test_flags([path], owners, shapes.rust_imports.Sources(self.root)), [])

    def test_the_test_flags_say_what_a_target_holds(self):
        def manifest(lib, bin):
            self.write("crates/sums/Cargo.toml", f'[package]\nname = "sums"\n[lib]\n{lib}\n'
                       f'[[bin]]\nname = "sum"\npath = "src/main.rs"\n{bin}')
        off, no_doc = "test = false\n", "doctest = false\n"
        self.write("crates/sums/src/lib.rs", "// #[test] in a comment\n/// ```text\n/// 1 + 1\n/// ```\nmod add;\n")
        self.write("crates/sums/src/main.rs", "fn main() {}\n")
        self.write("crates/sums/src/add.rs", "")
        manifest(off + no_doc, off)
        self.committed()
        self.passes("test-flags")
        manifest("", "")
        errors = self.refused("test-flags")
        self.assertIn("crates/sums/src/lib.rs holds no unit test", errors)
        self.assertIn("crates/sums/src/lib.rs holds no doc example", errors)
        self.assertIn("crates/sums/src/main.rs holds no unit test", errors)
        # What a module of the library holds is the library's, and does not run while the flag is off.
        self.write("crates/sums/src/add.rs", "/// ```\n/// sums::add();\n/// ```\npub fn add() {}\n#[test]\nfn adds() {}\n")
        manifest("", off)
        self.passes("test-flags")
        manifest(off + no_doc, off)
        errors = self.refused("test-flags")
        self.assertIn("`test = false` keeps from running", errors)
        self.assertIn("`doctest = false` keeps from running", errors)

    def test_an_example_that_names_its_own_crate_is_compiled_alone(self):
        def example(fence, line):
            self.write("tools/sums/src/rules.rs", f"/// ```{fence}\n/// {line}\n/// ```\npub fn rules() {{}}\n")
        example("", "let module = declared(\"crate::rules\");")
        self.committed()
        self.passes("doc-example")
        example("standalone_crate", "add(rules_module!(crate::rules));")
        self.passes("doc-example")
        example("text", "add(rules_module!(crate::rules));")
        self.passes("doc-example")
        example("no_run", "add(rules_module!(crate::rules));")
        errors = self.refused("doc-example")
        self.assertIn("tools/sums/src/rules.rs:2: doc-example: ", errors)
        self.assertIn("patterns.md#a-doc-example", errors)

    def test_a_refusal_does_not_hide_another_rules_errors(self):
        self.write(".config/nextest.toml", self.NEXTEST)
        self.committed()
        self.write(".config/nextest.toml", self.NEXTEST.replace("terminate-after = 1", "terminate-after = 9"))
        self.write("crates/engine/src/lib.rs", "pub fn load() -> Result<(), String> { todo!() }")
        with contextlib.redirect_stdout(io.StringIO()):
            errors = "\n".join(shapes.check(self.root))
        self.assertIn("limit-exempt: the default limit", errors)
        self.assertIn("string-errors", errors)

    def test_the_pattern_entries_exist_and_name_their_rules(self):
        sections, name = {}, None
        for line in (Path(shapes.ROOT) / shapes.PATTERNS).read_text().splitlines():
            if line.startswith("## "):
                name = line[3:].lower().replace(" ", "-")
            elif line.startswith("<a id="):
                name = line.split('"')[1]
            sections[name] = sections.get(name, "") + line
        for rule, (_, section, _) in shapes.RULES.items():
            self.assertIn(f"`{rule}`", sections.get(section, ""), rule)



    def test_tools_and_site_games_packages_forbid_module_cycles(self):
        self.snippets()
        for prefix in ("tools/helper", "site/games/demo"):
            self.write(f"{prefix}/Cargo.toml", '[package]\nname = "demo"\nversion = "0.1.0"\n')
            self.write(f"{prefix}/src/main.rs", "mod alpha; mod beta; fn main() {}")
            self.write(f"{prefix}/src/alpha.rs", "pub fn a() { crate::beta::b(); }")
            self.write(f"{prefix}/src/beta.rs", "pub fn b() { crate::alpha::a(); }")
            errors = self.found("module-cycle", f"{prefix}/src/alpha.rs")
            self.assertTrue(errors, f"{prefix} cycle was not caught")
            self.write(f"{prefix}/src/beta.rs", "pub fn b() {}")
            self.assertEqual(self.found("module-cycle", f"{prefix}/src/alpha.rs"), [])
