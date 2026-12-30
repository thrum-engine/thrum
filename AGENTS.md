# Thrum — contributor instructions

Thrum is an AI-first, native-first Rust 2D and 3D game engine, built in public.

## Pick up here

Read the vision and the roadmap before choosing work. Follow the links for the area you change.

1. **[The vision](docs/plans/VISION.md)** holds the goal. Only the owner changes it, and every decision is held against it.
2. **[The roadmap](docs/plans/ROADMAP.md)** holds the state: [where it stands](docs/plans/ROADMAP.md#where-it-stands),
   [what is in hand](docs/plans/ROADMAP.md#in-hand) and on which branch, [what comes now](docs/plans/ROADMAP.md#now) and how it is
   proved, and [what waits for the owner](docs/plans/ROADMAP.md#waiting-for-the-owner).
3. **[Known faults](docs/plans/FAULTS.md)** and **[pieces ready to build](docs/plans/next/ready.md)** hold what somebody found out
   and nobody has done yet. Look there before you search the code or design anything.
4. [Where things live](docs/plans/ARCHITECTURE.md) maps each job to its crates and its design. [The SDK book](book/README.md)
   teaches making a game. Start there if you are making one.

**Asked to carry on,** finish what is in hand, then mend what a player would notice (*Known faults*), then take the highest
roadmap item. **Before you stop,** make these pages true again: what you finished goes under *Where it stands*, what you did not under *In hand* with its branch, its numbers and what
is left, and a fault you leave goes to *Known faults*.

## How work runs

- **Take one piece at a time,** what is in hand before what is new, and from the top. It has one outcome and one proof.
  Commit no plan, log or status record: commit messages and the roadmap are the record, and what your own tools keep goes
  in `tmp/`. What a visitor of the website would notice gets [an entry in its log](site/README.md#the-log).
- **Read what you touch, not the library.** [thrum-engineering](.agents/skills/thrum-engineering/SKILL.md) holds the shapes
  the code has adopted, and [CONTRIBUTING](CONTRIBUTING.md) the commands and tests. A design explains why; correct it in
  place when your change makes it untrue. Use the words in [the glossary](docs/plans/GLOSSARY.md).
- **`./dev quick` while you work.** It formats, lints and tests what your edit changed and says what it left out. Run
  `./dev check` once before you push, or `./dev check-docs` when you changed only documents. After a rendering change also
  run `./dev gpu-tests --changed`; `./dev slow` runs every slower tier
  ([the three commands](CONTRIBUTING.md#the-three-commands)).
- **Run Cargo as `./dev cargo`.** It has the compiler the checks use and builds incrementally. A plain `cargo` may be another
  compiler, and then everything is built twice.
- **Commit working steps.** A maintainer, or a session that works for one, pushes a checkpoint to `main` once `./dev check`
  passes, and [joins a branch](CONTRIBUTING.md#join-a-branch) after more than that. Everybody else opens a pull request
  ([how](CONTRIBUTING.md#send-a-change)). Publish or deploy nothing that the owner has not agreed to. They agreed to
  [the website](site/README.md#put-it-online), so keeping it true needs no new yes.
- **Keep building.** Ask the person you work for only about the vision, spending, publishing, licensing, deploying or
  something that can't be undone, and carry on with other work meanwhile.
- **Look at the picture.** Judge visual work in motion, in the running scene, and have somebody who didn't build it look too
  ([visual review](docs/design/AI-DEVELOPMENT.md#visual-review-and-human-steering)). When asked to walk the test battery,
  follow [the visual battery](docs/CAPTURE.md#visual-battery).
- **Open no window that nobody asked for.** Somebody is working at that screen. A run that does not test its window runs
  off-screen: `thrum shot`, `thrum mcp`'s `offscreen` target or engine capture. A run that does needs
  `python3 scripts/background_launch.py -- <command>`, built beforehand. Never wake the display or hold it awake yourself
  ([windows and display sleep](docs/CAPTURE.md#unattended-appkit-windows)).
- **When you delegate,** name the model and effort, the outcome, the files that agent owns and the proof. Check the combined
  result yourself.

## Trace a change

[The engineering skill](.agents/skills/thrum-engineering/SKILL.md) links to the Rust declarations.
Find the decision before adding a layer. Trace an input to its owner and try to make two consumers
disagree. Add a case that checks the expected value as well as their agreement.

- Compile declarations once into an `Arc<GameDefinition>`. Give each run its own `WorldRun` and
  `RunSession`. The session admits input, owns the recording and decides when an output is final.
- Let `Presentation` read a published world and advance each viewer. A bot reads through `BotTurn`.
  Code that draws a picture must still work while the rules worker holds the world.
- `LiveHost` connects the game to `thrum-app`. `DeviceContext` owns the device generation, `RenderWorld`
  shares scene resources and `RenderView` keeps camera history. A failed submission cannot advance it.
- Protect the dependency order in [the architecture map](docs/plans/ARCHITECTURE.md#dependency-order).
  Keep owner fields private and source imports acyclic in every engine crate. Classify new game
  and renderer modules in [the import check](scripts/rust_imports.py).
  Use `python3 scripts/shape_rules.py tighten` to record a reduction. Keep production, test and build
  edges separate in [the crate policy](.config/architecture.toml).

## Engine rules

- [CONTRACTS](docs/design/CONTRACTS.md) owns the rules shared between crates. Change one with its producers and consumers
  together. Each kind of state has one owner.
- [The maturity ledger](docs/design/maturity.json) says what each capability has proved. A landing edits a row in place only
  when what the row says changes ([the five rules](docs/design/MATURITY.md#what-a-landing-writes)).
- Make full use of each device's hardware, with a portable fallback, and promote a faster path only by a measured win
  ([the hardware-native decision](docs/design/decisions/HARDWARE-NATIVE-ENGINE.md)).
- Work out what is expensive or repeated often before choosing a representation
  ([the performance policy](docs/design/AI-PERFORMANCE.md#performance-investment-from-the-first-design)).
- For a Cargo or build-set change run the [profile checks](CONTRIBUTING.md#check-a-boundary).
  Verify each isolated test ran by its full name. A workspace build can turn on the feature under test.
- The engine builds, tests and ships on its own, and engine crates hold no game types. `tests/v1-game` is the engine's
  proving ground. The V1 game itself is in a repository of its own that is not public, and
  `scripts/game_gate.py` checks it where it is to be had.

## Repository hygiene

- Work only in this repository and preserve unrelated changes. [The website](site/README.md) reads three games from folders
  beside it and changes nothing there.
- Experiments go in `tmp/<task>/`, and records and captures in `.evidence/<MODULE>/`. Git holds neither. Data a
  check reads goes in `tests/fixtures/<module>/` or beside the crate's tests, and where something was copied from in
  `docs/provenance/<MODULE>.md`. Clean up what you made, including outside the repository
  ([the storage rules](docs/ASSET-LIFECYCLE.md)).
- Use no GPL or share-alike code or data.
