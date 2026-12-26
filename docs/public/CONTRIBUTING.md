# How this repository works

Each release is one commit here, with everything that release was made from: the engine under `crates`, the `thrum`
command under `tools`, the book under `book`, and the four crates of other people that Thrum changes under
[vendor](../../vendor/README.md). The work itself goes on elsewhere, so there are no commits between two releases, and the
tests are not here either.

- **A fault or a wish** goes to [the issues](https://github.com/thrum-engine/thrum/issues/new/choose). A short game that shows
  the fault is worth more than any description.
- **A change** is welcome as a pull request, to be read and talked about. It is then made where the work goes on, with
  your name in its message, and arrives here with the next release.

## Try a change

A game uses a copy of this repository when its `Cargo.toml` names one. The engine is then compiled on your computer,
which takes a few minutes once, and only what you changed after that:

```toml
[dependencies]
thrum-engine = { path = "../thrum/crates/thrum-engine" }
```

Use the tool of the same copy: `cargo install --locked --path crates/thrum-cli`.
