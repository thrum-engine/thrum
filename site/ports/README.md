# @TITLE@

@LINE@

It is a game made with [Thrum](https://thrum-game.github.io), a game engine in Rust, and this is all of it: the rules, the
picture, the art, the sound, the scripts that made both, and tests in which a bot plays it from the title to the end.

| Key | What it does |
|---|---|
@KEYS@

## Run it

You need a Mac with Apple silicon, its command line tools (`xcode-select --install`) and Rust from
[rustup](https://rustup.rs). In this folder:

```sh
cargo install --locked --git @REPOSITORY@ --rev @REVISION@ thrum-cli
thrum run
```

The first run compiles the engine, which takes some minutes. `thrum run --web` opens the game in Chrome, `cargo test` plays
it without a window, and `thrum docs` prints the book that says how to change it. Save a file while the game runs, and you
see it there.

## Its art and its sound

@MADE@ @SCRIPTS@

## What to know

An AI agent wrote it in December 2026 as somebody from outside would, with the tool and its book, and it was brought to
this version since. Its code works round things that Thrum lacked then and may have now. Where a comment names `ENGINE-FEEDBACK` or a
file in `docs/`, it means its maker's own notes, which are not here.

## Licence

MIT or Apache 2.0, as you choose: [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).
