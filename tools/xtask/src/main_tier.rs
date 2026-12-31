//! `.config/long-tests.txt`: the ignored long tests and the feature-line test builds.

use std::{collections::BTreeSet, error::Error, path::Path};

use crate::selection::graph::TestTarget;

pub(crate) const LIST: &str = ".config/long-tests.txt";

/// One test binary of the list, or one module of it: `<package> <test binary>[::<module>] release|debug`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LongTestBinary {
    pub(crate) package: String,
    pub(crate) binary: String,
    pub(crate) release: bool,
}

impl LongTestBinary {
    pub(crate) fn label(&self) -> String {
        format!("{} {}", self.package, self.binary)
    }

    /// The test binary, and the module of it this line runs. No module means the whole binary.
    pub(crate) fn target(&self) -> (&str, Option<&str>) {
        self.binary
            .split_once("::")
            .map_or((&self.binary, None), |(binary, module)| {
                (binary, Some(module))
            })
    }

    /// The cargo-nextest filter of the line's tests.
    pub(crate) fn filter(&self) -> String {
        let (binary, module) = self.target();
        let binary = format!("binary_id(={}::{binary})", self.package);
        module.map_or(binary.clone(), |module| {
            format!("({binary} & test(/^{module}::/))")
        })
    }

    /// Whether the test `name`, as cargo-nextest names it, is one of the line's.
    pub(crate) fn holds(&self, name: &str) -> bool {
        let (binary, module) = self.target();
        name.strip_prefix(&format!("{}::{binary} ", self.package))
            .is_some_and(|test| {
                module.is_none_or(|module| test.starts_with(&format!("{module}::")))
            })
    }
}

/// One feature line of the list: `<package> features=<feature>[,...] [cpu-later] [<test binary>...]`.
/// With no binary named it covers every test binary of the package; `lib` names the library's tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FeatureTests {
    pub(crate) package: String,
    pub(crate) features: Vec<String>,
    pub(crate) binaries: Vec<String>,
    /// `./dev check` does not build this line, which has no CPU case of its own today.
    /// `./dev check-all` does, and runs any that appear.
    pub(crate) cpu_later: bool,
}

impl FeatureTests {
    /// Its configuration in the device-test list.
    pub(crate) fn variant(&self) -> String {
        format!("feature:{}:{}", self.package, self.features.join(","))
    }

    pub(crate) fn covers(&self, target: &TestTarget) -> bool {
        self.binaries.is_empty()
            || self
                .binaries
                .iter()
                .any(|binary| match target.kind.as_str() {
                    "lib" => binary == "lib",
                    "test" => *binary == target.name,
                    _ => false,
                })
    }
}

pub(crate) struct MainTierList {
    pub(crate) long: Vec<LongTestBinary>,
    pub(crate) features: Vec<FeatureTests>,
}

impl MainTierList {
    pub(crate) fn read(root: &Path) -> Result<Self, Box<dyn Error>> {
        Ok(Self::parse(&std::fs::read_to_string(root.join(LIST))?)?)
    }

    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let mut list = Self {
            long: Vec::new(),
            features: Vec::new(),
        };
        for (index, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or_default();
            let fields: Vec<&str> = line.split_whitespace().collect();
            match fields.as_slice() {
                [] => {}
                [package, features, rest @ ..] if features.starts_with("features=") => {
                    list.features.push(FeatureTests {
                        package: (*package).into(),
                        features: features["features=".len()..]
                            .split(',')
                            .map(Into::into)
                            .collect(),
                        binaries: rest
                            .iter()
                            .filter(|word| **word != "cpu-later")
                            .map(|&binary| binary.into())
                            .collect(),
                        cpu_later: rest.contains(&"cpu-later"),
                    });
                }
                [package, binary, build @ ("release" | "debug")] => {
                    list.long.push(LongTestBinary {
                        package: (*package).into(),
                        binary: (*binary).into(),
                        release: *build == "release",
                    });
                }
                _ => {
                    return Err(format!(
                        "{LIST}:{}: expected `<package> <test binary>[::<module>] release|debug` or \
                         `<package> features=<feature>[,...] [cpu-later] [<test binary>...]`",
                        index + 1
                    ));
                }
            }
        }
        Ok(list)
    }

    /// The packages of the list among `changed`, or all of them where it is not known what changed.
    pub(crate) fn packages(&self, changed: Option<&BTreeSet<String>>) -> BTreeSet<&str> {
        let long = self.long.iter().map(|entry| &entry.package);
        let packages = long.chain(self.features.iter().map(|entry| &entry.package));
        let kept = packages.filter(|name| changed.is_none_or(|changed| changed.contains(*name)));
        kept.map(String::as_str).collect()
    }

    /// The lines of these packages, or why there is one with none.
    pub(crate) fn lines_of(&self, packages: &[String]) -> Result<Vec<String>, String> {
        let known = self.packages(None);
        if let Some(name) = packages.iter().find(|name| !known.contains(name.as_str())) {
            let known: Vec<&str> = known.into_iter().collect();
            return Err(format!(
                "{name} has no line in {LIST}; those that have are {}",
                known.join(", ")
            ));
        }
        let long = self
            .long
            .iter()
            .filter(|entry| packages.contains(&entry.package));
        let features = self
            .features
            .iter()
            .filter(|entry| packages.contains(&entry.package));
        Ok(long
            .map(LongTestBinary::label)
            .chain(features.map(FeatureTests::variant))
            .collect())
    }

    /// Keeps the entries `only` names, as an earlier run names those it did not pass. A name the
    /// list no longer has keeps every entry, for nothing says where its tests went.
    pub(crate) fn narrow(&mut self, only: &[String]) {
        let named = |name: &String| {
            self.long.iter().any(|entry| entry.label() == *name)
                || self.features.iter().any(|entry| entry.variant() == *name)
        };
        if !only.is_empty() && only.iter().all(named) {
            self.long.retain(|entry| only.contains(&entry.label()));
            self.features
                .retain(|entry| only.contains(&entry.variant()));
        }
    }
}
