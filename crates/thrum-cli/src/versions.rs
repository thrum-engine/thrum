//! The released versions of the engine that this computer has, and a game that goes from one to another.
//!
//! A game's one line names its version, and `thrum-cli` starts that version's tool, which is this one. It
//! says so when the game named another before. Then the Rust that the game names has to follow, or a plain
//! `cargo` and an editor would build with the last version's.

use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{
    Result, book,
    engine_kit::release::{Release, lines, say},
    fs::{self, Run as _},
    refusal::Refusal,
    source::{self, COMPILER, VERSION},
};

/// One version, and what is here of it.
pub(crate) struct Version {
    pub(crate) name: String,
    pub(crate) bytes: u64,
    /// What a person asks for it by, and whether all of that is here.
    pub(crate) parts: Vec<(&'static str, bool)>,
}

/// What a person asks for, and how the names of its compiled engines begin.
pub(crate) const PARTS: [(&str, &str); 3] = [
    ("Mac", "aarch64-apple-darwin-"),
    ("web", "wasm32-"),
    ("ios", "aarch64-apple-ios"),
];

/// Every released version that is on this computer, the oldest first.
pub(crate) fn here(home: &Path) -> Vec<Version> {
    let folders = fs::read_dir(home).into_iter().flatten().flatten();
    let releases = folders.filter_map(|folder| Release::at(&folder.path()));
    let mut found: Vec<_> = releases.map(|release| about(&release)).collect();
    found.sort_by_key(|version| numbers(&version.name));
    found
}

fn about(release: &Release) -> Version {
    let names = lines(&release.says, "part").filter_map(|part| part.split(' ').next());
    let names: Vec<_> = names.filter(|name| !name.ends_with("-macros")).collect();
    let is_here = |name: &&&str| release.folder.join("parts").join(name).is_dir();
    let parts = PARTS.iter().filter_map(|(word, begins)| {
        let mut of = names
            .iter()
            .filter(|name| name.starts_with(begins))
            .peekable();
        of.peek()?;
        Some((*word, of.all(|name| is_here(&name))))
    });
    Version {
        name: release.version().to_owned(),
        bytes: size(&release.folder),
        parts: parts.collect(),
    }
}

/// The bytes a folder takes on the disk, where one file can have several names.
fn size(folder: &Path) -> u64 {
    let mut used = Command::new("du");
    let said = used.arg("-sk").arg(folder).run_and_read();
    let said = said.map(|said| String::from_utf8_lossy(&said.stdout).into_owned());
    let blocks = said
        .ok()
        .and_then(|said| said.split_whitespace().next()?.parse::<u64>().ok());
    blocks.unwrap_or_default() * 1024
}

/// The numbers of a version, to put versions in order.
pub(crate) fn numbers(version: &str) -> Vec<u32> {
    version
        .split(['.', '-'])
        .map_while(|part| part.parse().ok())
        .collect()
}

/// What is here, in words.
pub(crate) fn listed(versions: &[Version]) -> String {
    let mut text = String::new();
    for version in versions {
        let have = |wanted| {
            let words = version
                .parts
                .iter()
                .filter(move |(_, here)| *here == wanted);
            words.map(|(word, _)| *word).collect::<Vec<_>>()
        };
        let (have, lack) = (have(true), have(false));
        #[expect(clippy::cast_precision_loss, reason = "a size to read")]
        let size = version.bytes as f64 / 1e9;
        let _written = write!(text, "{}: {size:.1} GB", version.name);
        if !have.is_empty() {
            let _written = write!(text, ", with what {} needs", have.join(" and "));
        }
        if !lack.is_empty() {
            let _written = write!(text, ". Not all is here for {}", lack.join(" and "));
        }
        text.push('\n');
    }
    text
}

/// Delete one version. A game that names it brings it again.
pub(crate) fn remove(home: &Path, version: &str) -> Result<PathBuf> {
    let folder = home.join(version);
    let known = !numbers(version).is_empty() && !version.contains(['/', '\\']);
    if !known || Release::at(&folder).is_none() {
        let have: Vec<_> = here(home).into_iter().map(|version| version.name).collect();
        let have = if have.is_empty() {
            "There is none".to_owned()
        } else {
            format!("There are {}", have.join(", "))
        };
        return Err(Refusal::new(
            "unknown-name",
            format!("{} has no version {version}. {have}", home.display()),
        )
        .into());
    }
    fs::remove_dir_all(&folder)?;
    Ok(folder)
}

/// Name this version's Rust in a game that still names another version's. A Rust that no version here
/// came with is the maker's own choice.
pub(crate) fn name_the_compiler(game: &Path) -> Result<()> {
    let Some(release) = source::released() else {
        return Ok(());
    };
    let Some(home) = release.folder.parent() else {
        return Ok(());
    };
    follow(game, home, COMPILER)
}

fn follow(game: &Path, home: &Path, compiler: &str) -> Result<()> {
    let mut files = game
        .ancestors()
        .map(|folder| folder.join("rust-toolchain.toml"));
    let Some(file) = files.find(|file| file.is_file()) else {
        return Ok(());
    };
    let text = fs::read_to_string(&file)?;
    let named = crate::engine_kit::release::setting(&text, "toolchain", "channel");
    let Some(named) = named.filter(|named| named != compiler) else {
        return Ok(());
    };
    let folders = fs::read_dir(home).into_iter().flatten().flatten();
    let mut releases = folders.filter_map(|folder| Release::at(&folder.path()));
    if !releases.any(|release| release.line("rust") == named) {
        return Ok(());
    }
    let [old, new] = [&*named, compiler].map(|rust| format!("{rust:?}"));
    fs::write(&file, text.replacen(&old, &new, 1))?;
    let file = file.display();
    say(format_args!(
        "thrum: {file} names Rust {compiler} now, which {VERSION} was compiled with, where it named {named}"
    ));
    Ok(())
}

/// Say what changed for a game that named another version until now.
pub(crate) fn tell_of_the_move(from: &str) {
    if from != VERSION {
        say(format_args!(
            "thrum: {}",
            moved(from, VERSION, book::CHANGES)
        ));
    }
}

fn moved(from: &str, to: &str, changes: &'static str) -> String {
    let (old, new) = (numbers(from), numbers(to));
    if new < old {
        return format!(
            "this game goes back from {from} to {to}. What {from} brought is gone from it, and a save that {from} wrote may not load"
        );
    }
    let mut text = format!("this game goes from {from} to {to}.");
    let mut sections = book::sections(changes, 2);
    sections.retain(|section| {
        let version = section.title.split(' ').next().unwrap_or_default();
        let version = numbers(version);
        !version.is_empty() && version > old && version <= new
    });
    sections.reverse();
    for section in &sections {
        // What comes before the first of its points says what matters most.
        let opening = section.text.lines().skip(1);
        let opening = opening.take_while(|line| !line.starts_with(['-', '*', '#']));
        let opening: Vec<_> = opening.filter(|line| !line.trim().is_empty()).collect();
        let _written = write!(text, "\n{}: {}", section.title, opening.join(" "));
    }
    let _written = write!(text, "\nEvery change is in: thrum docs changes#{to}");
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANGES: &str = "# Changes\n\n## 0.3.0\n\nSaves of 0.2 load.\n\n- `a` is `b`.\n\n## 0.2.1\n\nA fix.\n\n## 0.2.0\n\nOld.\n";

    #[test]
    fn a_game_that_moves_hears_of_every_version_between() {
        let said = moved("0.2.0", "0.3.0", CHANGES);
        assert_eq!(
            said,
            "this game goes from 0.2.0 to 0.3.0.\n0.2.1: A fix.\n0.3.0: Saves of 0.2 load.\nEvery change is in: thrum docs changes#0.3.0"
        );
        let back = moved("0.3.0", "0.2.1", CHANGES);
        assert!(
            back.starts_with("this game goes back from 0.3.0 to 0.2.1"),
            "{back}"
        );
    }

    #[test]
    fn a_game_names_the_rust_of_its_version_unless_its_maker_chose_one() {
        let root = std::env::temp_dir().join(format!("thrum-versions-{}", std::process::id()));
        let _old = fs::remove_dir_all(&root);
        for (version, rust) in [("0.2.0", "1.100.0"), ("0.3.0", "1.102.0")] {
            let folder = root.join("home").join(version);
            fs::create_dir_all(folder.join("parts/wasm32-dev")).unwrap();
            let says = format!(
                "engine {version}\nrust {rust}\npart wasm32-dev-macros 1 0 a\npart wasm32-dev 1 0 b\npart wasm32-ship 1 0 c\n"
            );
            fs::write(folder.join("release.txt"), says).unwrap();
        }
        let (home, game) = (root.join("home"), root.join("game"));
        fs::create_dir_all(game.join("rules")).unwrap();
        let file = game.join("rust-toolchain.toml");
        let named = |rust: &str| format!("# Ours.\n[toolchain]\nchannel = \"{rust}\"\n");
        for (was, is) in [
            ("1.100.0", "1.102.0"),
            ("1.102.0", "1.102.0"),
            ("nightly", "nightly"),
        ] {
            fs::write(&file, named(was)).unwrap();
            follow(&game.join("rules"), &home, "1.102.0").unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), named(is));
        }

        let versions = here(&home);
        let names: Vec<_> = versions.iter().map(|version| &*version.name).collect();
        assert_eq!(names, ["0.2.0", "0.3.0"]);
        assert_eq!(versions[0].parts, [("web", false)]);
        for wrong in ["../game", "0.4.0", ""] {
            let why = remove(&home, wrong).unwrap_err().to_string();
            assert!(why.contains("There are 0.2.0, 0.3.0"), "{why}");
        }
        remove(&home, "0.2.0").unwrap();
        assert_eq!(here(&home).len(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}
