//! Engine selection, build options and wrappers chosen by the author.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{
    Result,
    engine_kit::{release, set},
};

/// What a person's environment says about compiling.
#[derive(Clone, Default)]
pub(crate) struct Settings {
    /// Variables that change what Cargo compiles.
    flags: Vec<(OsString, OsString)>,
    /// The person's own compiler wrapper, such as sccache.
    wrapper: Option<OsString>,
    cargo_home: Option<PathBuf>,
    /// Where a compiler given by name alone is found.
    path: Option<OsString>,
    /// Variables that say where the compiled engine is kept, and whether it is compiled here.
    places: Vec<(OsString, OsString)>,
    /// The program that started this one, which starts the tool of whichever version a game names.
    launcher: Option<PathBuf>,
}

impl Settings {
    pub(crate) fn from_vars(vars: &[(OsString, OsString)], cargo_home: Option<&Path>) -> Self {
        let var = |name: &str| {
            let mut vars = vars.iter();
            let found = vars.find(|(key, value)| key == name && !value.is_empty());
            found.map(|(_, value)| value.clone())
        };
        let mut flags: Vec<_> = vars
            .iter()
            .filter(|(key, _)| {
                key.to_str().is_some_and(|key| {
                    key.ends_with("RUSTFLAGS")
                        || key.starts_with("CARGO_PROFILE_")
                        || key == "CARGO_INCREMENTAL"
                })
            })
            .cloned()
            .collect();
        flags.sort();
        Self {
            flags,
            wrapper: var("RUSTC_WRAPPER").or_else(|| var("CARGO_BUILD_RUSTC_WRAPPER")),
            cargo_home: cargo_home.map(Path::to_owned),
            path: var("PATH"),
            places: ["THRUM_HOME", "HOME", "USERPROFILE", set::BUILD]
                .into_iter()
                .filter_map(|name| Some((name.into(), var(name)?)))
                .collect(),
            launcher: var("THRUM_LAUNCHER").map(PathBuf::from),
        }
    }

    pub(super) fn path(&self) -> Option<&OsString> {
        self.path.as_ref()
    }

    /// The program to start for another run of this tool.
    pub(crate) fn started_as(&self) -> Result<PathBuf> {
        let launcher = self.launcher.clone().map(Ok);
        Ok(launcher.unwrap_or_else(std::env::current_exe)?)
    }

    /// The folder of everything that serves every game: `THRUM_HOME`, or `.thrum` in the person's.
    pub(crate) fn home(&self) -> Result<PathBuf> {
        Ok(release::home(|name| self.place(name).cloned())?)
    }

    /// Whether somebody asked for a released engine to be compiled on this computer.
    pub(crate) fn compiles_here(&self) -> bool {
        self.place(set::BUILD)
            .is_some_and(|asked| asked == "source")
    }

    fn place(&self, name: &str) -> Option<&OsString> {
        let mut places = self.places.iter();
        let place = places.find(|(place, _)| place == name);
        place.map(|(_, value)| value)
    }

    /// The folder of the tool's own programs, which macOS then scans once for all games.
    pub(crate) fn programs(&self) -> Result<PathBuf> {
        Ok(self.home()?.join("programs"))
    }

    /// What a person's variables and Cargo's configuration files say about compiling in
    /// `directory`.
    pub(crate) fn choices(&self, directory: &Path) -> Vec<u8> {
        let mut choices = Vec::new();
        let mut add = |bytes: &[u8]| {
            choices.extend(bytes.len().to_le_bytes());
            choices.extend(bytes);
        };
        for (_, configuration) in self.configurations(directory) {
            add(configuration.as_bytes());
        }
        for (name, value) in &self.flags {
            add(name.as_encoded_bytes());
            add(value.as_encoded_bytes());
        }
        choices
    }

    /// The wrapper Cargo would use for a game in `directory`, from the environment or, as Cargo
    /// reads them, the nearest configuration file that names one.
    pub(crate) fn wrapper(&self, directory: &Path) -> Option<OsString> {
        self.wrapper.clone().or_else(|| {
            self.configurations(directory).find_map(|(file, text)| {
                let name = release::setting(&text, "build", "rustc-wrapper")?;
                Some(if name.contains('/') && Path::new(&name).is_relative() {
                    // It starts from the folder that holds `.cargo`.
                    file.ancestors().nth(2)?.join(name).into()
                } else {
                    name.into()
                })
            })
        })
    }

    fn configurations(&self, directory: &Path) -> impl Iterator<Item = (PathBuf, String)> {
        set::configurations(directory, self.cargo_home.as_deref())
    }

    /// Whether a panic ends a game in `workspace` instead of unwinding.
    pub(super) fn aborts(&self, workspace: &Path, profile: &str) -> bool {
        let settings = set::settings(workspace, self.cargo_home.as_deref());
        set::aborts(&settings, profile, |name| self.flag(name))
    }

    fn flag(&self, name: &str) -> Option<OsString> {
        let mut flags = self.flags.iter();
        let (_, value) = flags.find(|(flag, _)| flag == name)?;
        Some(value.clone())
    }

    /// Have the release build of a page's program optimised as one, where the maker of the game in
    /// `workspace` has not chosen otherwise. Its engine is compiled ahead of it, in crates that are
    /// each optimised alone.
    pub(crate) fn as_one(&self, build: &mut Command, workspace: &Path) {
        let settings = set::settings(workspace, self.cargo_home.as_deref());
        for (key, value) in [("lto", "fat"), ("codegen-units", "1")] {
            if set::chosen(&settings, "release", key, |name| self.flag(name)).is_none() {
                build.env(set::profile_variable("release", key), value);
            }
        }
    }
}
