//! A released engine, and what a computer has of it.
//!
//! The crate that a registry holds has `release.txt`, which names every download by its SHA-256, and the
//! engine's source. Cargo checks the crate against its checksum, so nothing else has to be trusted.
//!
//! What a computer has of a version is in one folder, `~/.thrum/0.2.0`:
//!
//! - `release.txt`, and `crate.txt`, which says where Cargo got the crate and where it is;
//! - `tool`, the tool of this version;
//! - `parts`, the compiled engines that were downloaded, and `built`, the ones compiled here;
//! - `source`, the engine's source;
//! - `incoming`, what is on its way. Only what is whole leaves it.
//!
//! The build script beside this file reads it, and so do the tool and `thrum-cli`, which a person installs
//! once and which starts the tool of any version. So what is here changes only in ways an older one can
//! read. It uses nothing but Rust's own library.

use std::{
    ffi::OsString,
    fmt, fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

pub(crate) type Result<T> = std::result::Result<T, String>;

pub(crate) fn say(what: fmt::Arguments<'_>) {
    let _written = writeln!(io::stderr().lock(), "{what}");
}

/// Where everything is kept: `THRUM_HOME`, or `.thrum` in the person's folder.
pub(crate) fn home(variable: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf> {
    let named = |name: &str| variable(name).filter(|value| !value.is_empty());
    let home = match named("THRUM_HOME") {
        Some(home) => PathBuf::from(home),
        None => named("HOME")
            .or_else(|| named("USERPROFILE"))
            .map(|home| Path::new(&home).join(".thrum"))
            .ok_or("no home folder to keep the compiled engine in. Set THRUM_HOME to one")?,
    };
    if home.is_absolute() {
        Ok(home)
    } else {
        let home = home.display();
        Err(format!("THRUM_HOME is {home}, which is not a full path"))
    }
}

/// The crate that a game names. A registry may know it by another name than the code it is used in, which
/// says `thrum` always.
pub(crate) const ENGINE: &str = "thrum-engine";

/// What a release says of itself, a line for each thing: a word and its value.
pub(crate) const RELEASE: &str = "release.txt";

/// One version of the engine.
#[derive(Clone)]
pub(crate) struct Release {
    /// What this computer has of it.
    pub(crate) folder: PathBuf,
    pub(crate) says: String,
}

impl Release {
    /// The release that a package of the crate which games name belongs to. A checkout's belongs to none.
    pub(crate) fn of(package: &Path, home: &Path) -> Option<Self> {
        let says = fs::read_to_string(package.join(RELEASE)).ok()?;
        let version = lines(&says, "engine").next()?;
        Some(Self {
            folder: home.join(version),
            says,
        })
    }

    pub(crate) fn line(&self, word: &'static str) -> &str {
        lines(&self.says, word).next().unwrap_or_default()
    }

    pub(crate) fn version(&self) -> &str {
        self.line("engine")
    }

    /// Make a folder apart and move it into `place` once it is whole. Somebody else may be making the
    /// same one, so this waits for them.
    pub(crate) fn bring(
        &self,
        name: &str,
        place: &Path,
        make: impl FnOnce(&Path) -> Result<PathBuf>,
    ) -> Result<()> {
        if place.is_dir() {
            return Ok(());
        }
        let unwritten = |why: io::Error| self.unwritten(&why);
        let incoming = self.folder.join("incoming");
        fs::create_dir_all(&incoming).map_err(unwritten)?;
        let lock = fs::File::create(incoming.join(format!("{name}.lock"))).map_err(unwritten)?;
        lock.lock().map_err(unwritten)?;
        if place.is_dir() {
            return Ok(());
        }
        let incoming = incoming.join(name);
        // One that was stopped.
        let _left_over = fs::remove_dir_all(&incoming);
        fs::create_dir(&incoming).map_err(unwritten)?;
        let brought = make(&incoming).and_then(|whole| {
            fs::create_dir_all(place.parent().unwrap_or(place)).map_err(unwritten)?;
            fs::rename(whole, place).map_err(unwritten)
        });
        let _deleted = fs::remove_dir_all(incoming);
        brought
    }

    pub(crate) fn unwritten(&self, why: &io::Error) -> String {
        let folder = self.folder.display();
        format!("could not write in {folder}: {why}")
    }
}

/// The lines that begin with a word, without it.
pub(crate) fn lines<'a>(says: &'a str, word: &'a str) -> impl Iterator<Item = &'a str> {
    let lines = says.lines().filter_map(|line| line.split_once(' '));
    lines
        .filter(move |(first, _)| *first == word)
        .map(|(_, rest)| rest)
}

/// A setting in a TOML file: `key` of `table`, each on a line of its own as people write them, or
/// in a table on one line. Its value is a string, a number or yes or no. Anything unusual reads as
/// absent.
pub(crate) fn setting(text: &str, table: &str, key: &str) -> Option<String> {
    fn read(line: &str, table: &str, wanted: &str) -> Option<String> {
        let (name, value) = line.split_once('=')?;
        let (name, value) = (format!("{table}{}", name.trim()), value.trim());
        if let Some(inside) = value.strip_prefix('{') {
            let mut parts = inside.trim_end_matches('}').split(',');
            return parts.find_map(|part| read(part, &format!("{name}."), wanted));
        }
        let value = match value.chars().next()? {
            quote @ ('"' | '\'') => value[1..].split(quote).next().unwrap_or_default(),
            bare if bare.is_ascii_alphanumeric() => value.split([' ', '#']).next()?,
            _ => return None,
        };
        (name == wanted).then(|| value.to_owned())
    }
    let (wanted, mut table) = (format!("{table}.{key}"), String::new());
    text.lines().map(str::trim).find_map(|line| {
        let Some(name) = line.strip_prefix('[') else {
            return read(line, &table, &wanted);
        };
        let name = name.split(']').next().unwrap_or_default();
        table = format!("{}.", name.trim());
        None
    })
}
