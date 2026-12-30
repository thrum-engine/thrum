//! Where the maker's own source says a value that somebody tuned, and how to write another there.
//!
//! The source is read as Rust, so that what is written lands on that one number, whatever the line
//! looks like, and nothing else in the file moves. A value that no single number of the source gives
//! is refused with the place where it comes from.

mod names;
mod replacement;
mod settings;
mod style;
use style::Form;
#[cfg(test)]
mod tests;
mod value;

use std::{
    io::Read as _,
    ops::Range,
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde_json::Value;
use syn::{Expr, spanned::Spanned as _, visit::Visit};

use crate::{Result, catalog, fs};

/// A game's own Rust files.
pub(crate) struct Sources {
    root: PathBuf,
    files: Vec<File>,
    /// How often each name is read in all of them. It is counted once, since a list of changes is asked
    /// for several times a second.
    names: names::Names,
    /// A file that is no Rust just now, such as one in the middle of an edit.
    pub(crate) broken: Option<PathBuf>,
}

struct File {
    /// Relative to the game.
    path: PathBuf,
    text: String,
    rust: syn::File,
    version: Version,
}

#[derive(PartialEq, Eq)]
struct Version {
    #[cfg(unix)]
    inode: (u64, u64),
    modified: SystemTime,
    hash: blake3::Hash,
}

fn read_version(path: &Path) -> Result<(String, Version)> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt as _;
    let mut file = fs::open(path)?;
    let mut all = String::new();
    file.read_to_string(&mut all)?;
    let info = file.metadata()?;
    let version = Version {
        #[cfg(unix)]
        inode: (info.dev(), info.ino()),
        modified: info.modified()?,
        hash: blake3::hash(all.as_bytes()),
    };
    Ok((all, version))
}

/// The mark that some editors put before a text, and the text, which is all that a place in it counts.
fn marked(text: &str) -> (&str, &str) {
    text.split_at(if text.starts_with('\u{feff}') { 3 } else { 0 })
}

/// The place in a source that says a value.
#[derive(Clone, Debug)]
pub(crate) struct Spot {
    /// The file, relative to the game.
    pub(crate) file: PathBuf,
    pub(crate) line: usize,
    range: Range<usize>,
    /// What is written there. Nothing, where the value is the usual one and nobody wrote it.
    pub(crate) says: String,
    form: Form,
    /// What a call needs round it that is not written yet.
    around: [String; 2],
    /// What else changes with it, or why it may not be what somebody means.
    pub(crate) also: Option<String>,
}

/// What is known of the entity whose component was changed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Thing {
    /// The line that made it.
    pub(crate) made: Option<(String, usize)>,
    /// How many things that line made.
    pub(crate) of_line: u64,
    pub(crate) prefab: Option<String>,
    pub(crate) of_prefab: u64,
}

impl Spot {
    /// `src/rules.rs:33`.
    pub(crate) fn at(&self) -> String {
        format!("{}:{}", self.file.display(), self.line)
    }

    /// What it says for the value to be `to`.
    pub(crate) fn write(&self, to: &Value) -> std::result::Result<String, String> {
        let old = if self.says.is_empty() {
            "1.0"
        } else {
            &self.says
        };
        let new = style::written(&self.form, old, to)?;
        Ok(format!("{}{new}{}", self.around[0], self.around[1]))
    }
}

/// Whether two numbers are one: a game's fixed-point number is not quite what was written.
pub(crate) fn near(one: f64, other: f64) -> bool {
    (one - other).abs() <= 1e-4 + 1e-6 * one.abs()
}

impl Sources {
    pub(crate) fn read(game: &Path) -> Result<Self> {
        let (mut files, mut broken) = (Vec::new(), None);
        let mut names = names::Names::default();
        for path in catalog::files(&game.join("src"))? {
            if path.extension().is_none_or(|kind| kind != "rs") || path.ends_with("src/art.rs") {
                continue;
            }
            let (whole, version) = read_version(&path)?;
            let text = marked(&whole).1.to_owned();
            let path = path.strip_prefix(game).unwrap_or(&path).to_owned();
            match syn::parse_file(&text) {
                Ok(rust) => {
                    names.visit_file(&rust);
                    files.push(File {
                        path,
                        text,
                        rust,
                        version,
                    });
                }
                Err(_) => broken = Some(path),
            }
        }
        Ok(Self {
            root: game.to_owned(),
            files,
            names,
            broken,
        })
    }

    /// The text of every file, by its name.
    pub(crate) fn texts(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.files.iter().map(|file| (&*file.path, &*file.text))
    }

    fn at(&self, file: usize, span: proc_macro2::Span, form: Form) -> Spot {
        let range = span.byte_range();
        Spot {
            file: self.files[file].path.clone(),
            line: span.start().line,
            says: self.files[file].text[range.clone()].to_owned(),
            range,
            form,
            around: Default::default(),
            also: None,
        }
    }

    fn spot(&self, file: usize, said: &Expr, form: Form) -> Spot {
        self.at(file, said.span(), form)
    }
}
