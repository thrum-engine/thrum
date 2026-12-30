//! What rustc actually read, including paths chosen by macro expansion.
//! Cargo may reuse an artifact. Its dependency file still belongs to that
//! precise artifact, including when Cargo keeps intermediates outside target.

use super::{Answer, Cargo, Kept, Result, Value, fs, resolution, run};
use crate::metadata::has_kind;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::SystemTime,
};

#[derive(Clone)]
pub(crate) struct Reported {
    began: SystemTime,
    complete: bool,
    game: Arc<[PathBuf]>,
    dependencies: Arc<BTreeMap<PathBuf, bool>>,
}

impl Reported {
    /// Take this observation before running the compiler. A newly discovered
    /// input saved after this point must still get its own turn.
    pub(crate) fn start() -> Self {
        Self {
            began: SystemTime::now(),
            complete: true,
            game: Arc::default(),
            dependencies: Arc::default(),
        }
    }

    pub(crate) fn complete(&self) -> bool {
        self.complete
    }

    pub(crate) fn began(&self) -> SystemTime {
        self.began
    }

    pub(crate) fn cargo(mut self, cargo: &Cargo<'_>, artifacts: &[Value]) -> Result<Self> {
        let local: BTreeMap<_, _> = resolution::packages(cargo, true)?
            .into_iter()
            .filter_map(|(package, _)| {
                Some((
                    package["id"].as_str()?,
                    Path::new(package["manifest_path"].as_str()?).parent()?,
                ))
            })
            .collect();
        let workspace = cargo.metadata["workspace_root"]
            .as_str()
            .map_or(cargo.directory, Path::new);
        let target = cargo.metadata["target_directory"].as_str().map(Path::new);
        let (mut game, mut dependencies) = (Vec::new(), BTreeMap::new());
        let mut add = |file: &Path, own: bool, fresh: bool| {
            // A browser build can compile through a mirror inside target.
            // Rebase that workspace, but never enroll build products.
            let inside = file.strip_prefix(workspace).ok();
            if target.is_some_and(|target| {
                file.starts_with(target) && !(workspace.starts_with(target) && inside.is_some())
            }) {
                return;
            }
            let file = inside.unwrap_or(file).to_owned();
            if own {
                game.push(file);
            } else {
                *dependencies.entry(file).or_insert(false) |= fresh;
            }
        };

        let mut missing = BTreeMap::new();
        let mut summaries = BTreeSet::new();
        for row in artifacts
            .iter()
            .filter(|row| row["reason"] == "compiler-artifact")
        {
            let Some(&folder) = row["package_id"].as_str().and_then(|id| local.get(id)) else {
                continue;
            };
            let own = row["package_id"] == cargo.game["id"];
            let fresh = row["fresh"] == true;
            let (exact, summary) = reports(row);
            if own && let Some(file) = summary {
                summaries.insert(file);
            }
            if let Some(file) = exact
                && let Some(paths) = read(&file)?
            {
                for path in paths {
                    add(&workspace.join(path), own, fresh);
                }
            } else if !has_kind(&row["target"], "custom-build") {
                missing.insert(folder, (own, fresh));
            }
        }
        // A fresh Cargo artifact can outlive rustc's intermediate .d. Cargo
        // rewrites its final summary even on a cache hit. Use only missing
        // local packages and ignore directories named by build scripts.
        self.complete = missing.is_empty();
        if !self.complete {
            for summary in summaries {
                let Some(paths) = read(&summary)? else {
                    continue;
                };
                self.complete = true;
                for path in paths {
                    let file = workspace.join(path);
                    if let Some(&(own, fresh)) = file.ancestors().find_map(|dir| missing.get(dir))
                        && file.is_file()
                    {
                        add(&file, own, fresh);
                    }
                }
            }
        }
        self.game = game.into();
        self.dependencies = dependencies.into();
        Ok(self)
    }

    /// The compiler rebuilt just the game. Keep the reports from the
    /// libraries that it linked and replace the old game's entire report.
    pub(crate) fn recompile(
        &self,
        compiler: &Kept,
        command: &mut Command,
        mut written: impl FnMut(&Path) -> io::Result<()>,
    ) -> io::Result<(Answer, Option<Self>)> {
        let mut next = Self::start();
        let mut dep_info = None;
        let answer = run(command.arg("--emit=dep-info"), |output| {
            if output.extension().is_some_and(|ext| ext == "d") {
                dep_info = Some(output.to_owned());
                Ok(())
            } else {
                written(output)
            }
        })?;
        // Never reuse an earlier report for new code. A missing dependency
        // file sends a direct save back through Cargo.
        let Some(paths) = dep_info.and_then(|file| read(&file).ok().flatten()) else {
            return Ok((answer, None));
        };
        next.game = paths.into_iter().map(|p| compiler.folder.join(p)).collect();
        next.dependencies = Arc::clone(&self.dependencies);
        Ok((answer, Some(next)))
    }

    /// Cargo calls an artifact fresh when it did not compile it this time.
    pub(crate) fn reused(&self, workspace: &Path, file: &Path) -> bool {
        self.dependencies
            .get(file.strip_prefix(workspace).unwrap_or(file))
            .copied()
            .unwrap_or(false)
    }

    pub(crate) fn paths<'a>(&'a self, workspace: &'a Path) -> impl Iterator<Item = PathBuf> + 'a {
        self.game
            .iter()
            .chain(self.dependencies.keys())
            .map(|p| workspace.join(p))
    }
}

/// A promoted .rlib can be beside a Cargo summary. Prefer rustc's own
/// dependency file beside the disambiguated metadata for this target.
fn reports(row: &Value) -> (Option<PathBuf>, Option<PathBuf>) {
    let (mut exact, mut summary) = (None, None);
    for name in row["filenames"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let file = Path::new(name);
        let Some(stem) = file.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if !has_kind(&row["target"], "bin") && stem.contains('-') {
            let name = stem.strip_prefix("lib").unwrap_or(stem);
            exact = Some(file.with_file_name(format!("{name}.d")));
        } else {
            summary = Some(file.with_extension("d"));
        }
    }
    (exact, summary)
}

// The first Make rule lists the inputs. Subsequent lines can repeat it,
// declare phony targets or record environment variables. Only a space
// preceded by a backslash belongs to a name.
fn read(file: &Path) -> Result<Option<Vec<PathBuf>>> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(why) if why.kind() == ErrorKind::NotFound => return Ok(None),
        Err(why) => return Err(why.into()),
    };
    let Some((_, inputs)) = text.lines().next().and_then(|line| line.split_once(": ")) else {
        return Ok(None);
    };
    let mut paths = Vec::new();
    let mut name = String::new();
    for piece in inputs.split(' ') {
        if let Some(part) = piece.strip_suffix('\\') {
            name.push_str(part);
            name.push(' ');
        } else {
            name.push_str(piece);
            if !name.is_empty() {
                paths.push(PathBuf::from(std::mem::take(&mut name)));
            }
        }
    }
    Ok((!paths.is_empty() && name.is_empty()).then_some(paths))
}

#[cfg(test)]
mod tests {
    use super::{Kept, Reported, fs};
    use std::collections::BTreeSet;

    #[test]
    fn a_direct_build_replaces_only_the_game_inputs() {
        let home = thrum_test_support::Scratch::new("direct-includes");
        let output = home.join("next");
        fs::create_dir_all(&output).unwrap();
        let input = home.join("new chart");
        fs::write(&input, "data").unwrap();
        fs::write(
            home.join("lib.rs"),
            r#"
            macro_rules! chart { ($name:literal) => {include_str!($name)} }
            pub const DATA: &str = chart!("new chart");
        "#,
        )
        .unwrap();
        let command = Kept {
            name: "game-01".to_owned(),
            folder: home.path().to_owned(),
            environment: Vec::new(),
            arguments: [
                "rustc",
                "--crate-type=lib",
                "--crate-name=game",
                "lib.rs",
                "--edition=2024",
                "--error-format=json",
                "--json=artifacts",
                "--emit=dep-info,metadata",
                "--out-dir",
                "previous",
            ]
            .into_iter()
            .map(Into::into)
            .collect(),
        };
        let mut build = command.command(&output, &[]);
        let prior = Reported {
            game: ["old chart".into()].into(),
            dependencies: std::collections::BTreeMap::from([("tides/bank.rs".into(), false)])
                .into(),
            ..Reported::start()
        };
        let (answer, files) = prior.recompile(&command, &mut build, |_| Ok(())).unwrap();
        assert!(answer.success, "{}", answer.rendered());
        let files = files.unwrap();
        assert_eq!(
            files.paths(home.path()).collect::<BTreeSet<_>>(),
            BTreeSet::from([home.join("lib.rs"), input, home.join("tides/bank.rs")])
        );
    }
}
