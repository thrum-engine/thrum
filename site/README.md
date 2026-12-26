# Thrum's website

The pages at https://thrum-engine.github.io: a first page, games to play, why we build Thrum, how far it is, a log of
what changed, the book, and what it can't do yet. It is plain files, made by Python's own library, and it loads nothing from
another site.

```sh
python3 site/games.py     # export the games that are missing. The first one builds the engine
python3 site/build.py     # write the whole site into target/site and follow every link in it
python3 site/serve.py     # serve that folder at http://localhost:8000 as GitHub Pages would
```

`site/build.py --some` leaves out games that are not exported, for work on the pages.

| To change | Edit |
|---|---|
| The sentence, the licence, the site's address and the repository's | [facts.toml](facts.toml), and nothing else |
| How far each ambition is, what is true and what is missing | The table in the repository's [README.md](../README.md#where-it-stands), with its day |
| What comes next, and in what order | [The roadmap](../docs/plans/ROADMAP.md#now) |
| What a visitor reads beside either | [progress.toml](progress.toml). It is refused when a name there has changed |
| What changed | [log/](log), as [below](#the-log) |
| The commands under *Start* | The repository's [README.md](../README.md#make-a-game) |
| Which games there are, and what is said of them | [games.toml](games.toml) |
| The first page, the reasons, the limits, the credits | [pages/](pages). Their pictures and films are in [looks/](looks) |
| How it looks | [style.css](style.css) |
| What the README in a game's `source.zip` says | [ports/README.md](ports/README.md), and its row in games.toml |
| The book | [book](../book/README.md). The site shows the same Markdown |

## The log

When something lands that a visitor would notice, or that taught us something, write an entry. It is one Markdown file
named by its day, its place in that day and its address, such as `log/2026-12-26-3-one-sky.md`. In it stand:

- a title that says what changed, and a first paragraph that says it to somebody who has never heard of Thrum. Both are
  shown in the list.
- a picture, a film or a chart on a line of its own, as below. A film has its first picture beside it, as a WebP of the
  same name. It waits for somebody to start it, so it needs no sound and few megabytes: 1280 pixels wide at most, as
  H.264.
- the number that proves it, with the machine and the day, and what went wrong on the way or what we learned.

```markdown
![What somebody who can't see it should know](one-sky.mp4 "What stands under it.")
```

Links to the repository's own files work here and on the site. [The feed](https://thrum-engine.github.io/log/feed.xml)
and the first page take the entry by themselves.

## Pictures

**A picture and a film** of a game come from one command, which plays [its script](shots) without a window:

```sh
python3 site/pictures.py shoot rollaway site/games/marble
```

The coast is a scene of the engine's and not a game, so its film is taken from its page: `node site/look.mjs play tmp/coast
coast --at 4 --film --seconds 200 --patience 290 --width 1600 --height 1100`. `pictures.py moments` then joins the calm, the red
sky, the rain and the night, which begin at `0 36 48 72 100 195`.
Its picture is one with `--at 5 --seconds 0 --width 2560 --height 1700`, and `pictures.py picture`.

The three games that have repositories of their own are looked for beside this one, in `../thrum-projects/thrum-demos`, or
where `python3 site/games.py --demos` says.

**The picture that a link shows** is the game's or the entry's own, and for every other page `card.jpg`. After the first
page's picture or sentence has changed, make it anew with `node site/look.mjs card site`.

`node site/look.mjs play tmp/site rollaway` presses Play as a visitor does, plays for some seconds and says how much
came over the line and how long a picture took. `node site/look.mjs pages tmp/site/show` takes every page at four
widths, light and dark. Both fail on an error in a page and on any request that leaves the site, and both draw, so ask
for a turn first: `python3 scripts/device_lock.py gpu chrome -- node site/look.mjs …`.

## Put it online

The site has been online since 26 December 2026, at https://thrum-engine.github.io. An organisation's own address belongs to a
repository of that name, so it goes out from `thrum-engine/thrum-engine.github.io`, which holds nothing but
[pages.yml](pages.yml) as its workflow and the variable `PUBLISH`. The workflow builds what is on the engine's `main`:

```sh
gh workflow run pages.yml -R thrum-engine/thrum-engine.github.io    # after a change to words or pictures alone
```

The games are too large for Git and need a Mac to build, so they lie in a release of the engine's repository called
`site-games`. When a game or the engine under it changed, make them again and play each before you send it. Push `main` first,
because each game's `source.zip` names the newest commit that everybody can get:

```sh
gh release download site-games -p games.tar -D tmp/before -R thrum-engine/thrum    # keep it: it puts the old games back
git fetch origin                        # name every game: one that is not named stays as it lies in target/site-games
python3 site/games.py coast long-corridor rollaway evenfall waterbearer emberline gull-point island
python3 site/build.py
python3 scripts/device_lock.py gpu chrome -- node site/look.mjs play tmp/site evenfall        # and so each of them
python3 site/games.py --pack target/games.tar
gh release upload site-games target/games.tar --clobber -R thrum-engine/thrum
gh workflow run pages.yml -R thrum-engine/thrum-engine.github.io
```

Waterbearer, Emberline and Gull Point have repositories that are not public. A Mac without them takes the three as they are
online, `mkdir -p target/site-games && tar -xf tmp/before/games.tar -C target/site-games`, and names the other five.

Then open the site as a visitor does, and play a game from it. The first minutes after a run can still show the old pages.

The workflow hands the folder over as an artifact, which adds nothing to any history. GitHub takes a site of 1 GB, no file
of 100 MB, and 100 GB of traffic a month before it writes a polite letter. The build stops at the first two.
