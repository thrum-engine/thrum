# What proves the engine

Each folder but `fixtures` is a package that a check, a capture or a cost script runs. A crate's own tests are in the crate.

- `*-run` drives a simulation without a window, on the Mac, in Chrome and on the iPhone simulator, and compares the results bit
  for bit. The folder without `-run` holds the rules it drives.
- `v1-game` is the proving ground: whole scenes whose content is kept from changing, so that a changed picture means a changed
  engine. `v1-game-ios` is its entry on the iPhone.
- `water`, `lighting`, `mirror`, `clearing`, `contact-grove` and `cooked-*` are scenes of one part of the renderer each.
- `match-proof` and `link-proof` run a match and its links between processes. `release-page` is a scene on the page it ships on.
- [`fixtures`](fixtures) is data that checks read, by module. `fixtures/pictures` holds
  [the reference pictures](../CONTRIBUTING.md#reference-pictures).

[Where to put a test](../CONTRIBUTING.md#tests-and-the-check) says which of these a new one belongs in. Most belong in the crate.
