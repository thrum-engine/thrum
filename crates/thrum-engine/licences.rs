//! The licence texts that have to go with a program, collected from the packages it was compiled from.
//!
//! A compiled engine holds the work of some two hundred people. Almost all of them ask that their text go
//! with it, so each set of compiled crates has one file of them, and an export puts it in the game.

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
};

use super::release::setting;

/// The file, in a compiled engine and in an exported game.
pub(crate) const FILE: &str = "licences.txt";

/// Texts for packages that name a licence and come without its text, the one to choose first.
const KNOWN: [(&str, &str); 3] = [
    ("MIT", include_str!("licences/MIT.txt")),
    ("Apache-2.0", include_str!("licences/Apache-2.0.txt")),
    ("Unlicense", include_str!("licences/Unlicense.txt")),
];

/// What a line of the file begins with for a package that says nothing of its terms. `./dev release` stops
/// at one.
const NONE: &str = "NO LICENCE";

/// What somebody else made, and on what terms it may go on.
pub(crate) struct Notice {
    /// Its name and version.
    pub(crate) name: String,
    /// The licence it names, and who made it.
    about: String,
    texts: Vec<String>,
}

impl Notice {
    /// The notice of a package that lies in a folder. `changed` says so of one that is not as its
    /// makers released it.
    pub(crate) fn of(folder: &Path, changed: Option<&str>) -> io::Result<Self> {
        let manifest = fs::read_to_string(folder.join("Cargo.toml"))?;
        let says = |key| setting(&manifest, "package", key);
        let (name, version) = (says("name"), says("version"));
        let name = format!(
            "{} {}",
            name.unwrap_or_default(),
            version.unwrap_or_default()
        );
        let licence = says("license").unwrap_or_default();
        let people = authors(&manifest);
        let people = if people.is_empty() {
            let home = says("repository").or_else(|| says("homepage"));
            home.map_or_else(String::new, |home| format!("the contributors to {home}"))
        } else {
            people.join(", ")
        };
        let mut texts = texts(folder, &licence)?;
        if texts.is_empty()
            && let Some((known, text)) = KNOWN.iter().find(|(known, _)| names(&licence, known))
        {
            let who = if people.is_empty() {
                "its authors"
            } else {
                &people
            };
            texts.push(format!(
                "It comes without the text of a licence, and names {known}. Copyright (c) {who}\n\n{text}"
            ));
        }
        let mut about = if licence.is_empty() {
            says("license-file").unwrap_or_default()
        } else {
            licence
        };
        for part in [people, changed.unwrap_or_default().to_owned()] {
            if !part.is_empty() {
                about = format!("{about}, {part}");
            }
        }
        Ok(Self { name, about, texts })
    }

    /// Thrum's own, with the texts of what is in the folders of its crates, such as a typeface.
    fn of_thrum(version: &str, root: &Path, crates: &[PathBuf]) -> io::Result<Self> {
        let manifest = fs::read_to_string(root.join("Cargo.toml"))?;
        let licence = setting(&manifest, "workspace.package", "license");
        let mut texts = Vec::new();
        let mut files: Vec<_> = fs::read_dir(root)?
            .flatten()
            .map(|file| file.path())
            .collect();
        files.sort();
        for file in files {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            if name.starts_with("LICENSE") {
                texts.push(fs::read_to_string(&file)?);
            }
        }
        for folder in crates {
            texts.extend(self::texts(folder, "")?);
        }
        Ok(Self {
            name: format!("Thrum {version}"),
            about: licence.unwrap_or_default(),
            texts,
        })
    }

    /// Rust's own library, which is in every program that it compiles.
    fn of_rust(version: &str) -> Self {
        let (_, mit) = KNOWN[0];
        Self {
            name: format!("Rust's standard library {version}"),
            about: "MIT OR Apache-2.0, the Rust Project developers".to_owned(),
            texts: vec![format!(
                "Copyright (c) the Rust Project developers, https://thanks.rust-lang.org. It holds work of others on the same terms, whom share/doc/rust/COPYRIGHT-library.html in that Rust names.\n\n{mit}"
            )],
        }
    }

    /// What the licence asks for is there.
    fn is_whole(&self) -> bool {
        !self.texts.is_empty()
    }
}

/// The file of an engine that was compiled from the packages in `folders`: its own crates, which lie in
/// `root`, other people's that it changed, which lie there too, and theirs as they are.
pub(crate) fn of_an_engine<'a>(
    version: &str,
    rust: &str,
    root: &Path,
    folders: impl IntoIterator<Item = &'a PathBuf>,
) -> io::Result<String> {
    // Cargo names a folder by where it is, and a person's path to it may lead through links.
    let root = fs::canonicalize(root)?;
    let (mut own, mut others) = (Vec::new(), Vec::new());
    for folder in folders {
        let folder = fs::canonicalize(folder)?;
        if folder.starts_with(root.join("vendor")) {
            others.push(Notice::of(&folder, Some("changed by Thrum"))?);
        } else if folder.starts_with(&root) {
            own.push(folder);
        } else {
            others.push(Notice::of(&folder, None)?);
        }
    }
    others.sort_by(|one, other| one.name.cmp(&other.name));
    let mut notices = vec![Notice::of_thrum(version, &root, &own)?];
    notices.extend(others);
    notices.push(Notice::of_rust(rust));
    Ok(file(&format!("Thrum {version}"), &notices))
}

/// The whole file: who made what, and then each text once, under the names of all it goes with.
pub(crate) fn file(of: &str, notices: &[Notice]) -> String {
    let mut said = format!(
        "{of} is made of the work below. These are the notices that its makers ask to have with every copy.\n\n"
    );
    for notice in notices {
        let none = if notice.is_whole() {
            String::new()
        } else {
            format!("{NONE}: ")
        };
        let _written = writeln!(said, "{none}{}: {}", notice.name, notice.about);
    }
    let mut texts: Vec<(&str, Vec<&str>)> = Vec::new();
    let mut known = BTreeMap::new();
    for notice in notices {
        for text in &notice.texts {
            // Copies of one text differ in how their lines are broken.
            let words: Vec<_> = text.split_whitespace().collect();
            let at = *known.entry(words).or_insert(texts.len());
            if at == texts.len() {
                texts.push((text, Vec::new()));
            }
            if !texts[at].1.contains(&&*notice.name) {
                texts[at].1.push(&notice.name);
            }
        }
    }
    for (text, of) in texts {
        let line = "-".repeat(80);
        let _written = write!(said, "\n{line}\n{}\n\n{}\n", of.join(", "), text.trim_end());
    }
    said
}

/// Whether an expression offers a licence by itself.
fn names(expression: &str, licence: &str) -> bool {
    !expression.contains(" AND ")
        && expression
            .split([' ', '/', '(', ')'])
            .any(|word| word == licence)
        && !expression.contains(&format!("{licence} WITH"))
}

/// The people a manifest names, without their addresses.
fn authors(manifest: &str) -> Vec<String> {
    let Some((_, list)) = manifest.split_once("\nauthors = [") else {
        return Vec::new();
    };
    let list = list.split(']').next().unwrap_or_default();
    let people = list.split('"').skip(1).step_by(2);
    people
        .map(|person| person.split(" <").next().unwrap_or(person).to_owned())
        .collect()
}

/// The licence texts in a package's folder, those of what lies deeper in it too.
fn texts(folder: &Path, licence: &str) -> io::Result<Vec<String>> {
    let mut files = Vec::new();
    find(folder, &mut files)?;
    files.sort();
    let word = |file: &Path, word: &str| {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        name.to_lowercase().contains(word)
    };
    let own = |file: &Path| file.parent() == Some(folder);
    // Of a package that leaves the choice, one text is enough.
    if names(licence, "MIT") && files.iter().any(|file| own(file) && word(file, "mit")) {
        let others = ["apache", "zlib", "unlicense", "bsd", "a2", "cc0", "boost"];
        files.retain(|file| !own(file) || !others.iter().any(|other| word(file, other)));
    }
    let mut texts = Vec::new();
    for file in &files {
        // A few files are in an older encoding.
        let text = String::from_utf8_lossy(&fs::read(file)?).replace('\r', "");
        // What comes on two licences to choose from is taken on the other one.
        let gnu =
            text.trim_start().starts_with("GNU ") || text.contains("GNU GENERAL PUBLIC LICENSE\n");
        if !gnu && !text.trim().is_empty() {
            texts.push(text);
        }
    }
    Ok(texts)
}

fn find(folder: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let (path, name) = (entry.path(), entry.file_name());
        let name = name.to_string_lossy().to_lowercase();
        if entry.file_type()?.is_dir() {
            // Another package inside this one has a notice of its own.
            let apart = ["target", "tests", "examples", "benches"].contains(&&*name)
                || name.starts_with('.')
                || path.join("Cargo.toml").is_file();
            if !apart {
                find(&path, files)?;
            }
        } else if entry.file_type()?.is_file() {
            let (bare, kind) = name.split_once('.').unwrap_or((&name, ""));
            let text = !["rs", "html"].contains(&kind);
            let begins = [
                "license",
                "licence",
                "copying",
                "unlicense",
                "notice",
                "copyright",
            ];
            let ends = ["-license", "_license"];
            if text
                && (begins.iter().any(|word| bare.starts_with(word))
                    || ends.iter().any(|word| bare.ends_with(word)))
            {
                files.push(path);
            }
        }
    }
    Ok(())
}
