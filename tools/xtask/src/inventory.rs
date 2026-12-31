//! Device-test inventory (`.config/device-tests.tsv`) parser and Nextest filter helpers.

use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    path::Path,
};

/// One line for each test that needs a GPU: its cargo-nextest binary ID, its name, and the builds
/// it exists in, separated by tabs. Every other test is a CPU test.
pub(crate) const INVENTORY_PATH: &str = ".config/device-tests.tsv";

/// Exit code of a run that judged nothing (EX_TEMPFAIL), such as one with no GPU to use.

/// One exact Nextest case identity (`<binary_id> <case_name>`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct TestCase {
    pub(crate) binary: String,
    pub(crate) name: String,
}

impl TestCase {
    pub(crate) fn package(&self) -> &str {
        self.binary
            .split_once("::")
            .map_or(self.binary.as_str(), |(package, _)| package)
    }

    pub(crate) fn from_full_name(name: &str) -> Option<Self> {
        let (binary, name) = name.split_once(' ')?;
        Some(Self {
            binary: binary.to_owned(),
            name: name.to_owned(),
        })
    }

    pub(crate) fn full_name(&self) -> String {
        format!("{} {}", self.binary, self.name)
    }
}

/// The packages with a case that left the list since `base`.
pub(crate) fn unlisted(root: &Path, base: &str) -> BTreeSet<String> {
    let before = crate::runner::git(root, &["show", &format!("{base}:{INVENTORY_PATH}")])
        .ok()
        .and_then(|bytes| Inventory::parse(&String::from_utf8_lossy(&bytes)).ok());
    match (before, Inventory::read(root)) {
        (Some(before), Ok(now)) => before.unlisted_in(&now),
        _ => BTreeSet::new(),
    }
}

/// The parsed list: for each build, its device cases and whether each is ignored there.
#[derive(Debug, Default, Clone)]
pub(crate) struct Inventory {
    pub(crate) variants: BTreeMap<String, BTreeMap<TestCase, bool>>,
}

impl Inventory {
    pub(crate) fn read(root: &Path) -> Result<Self, Box<dyn Error>> {
        let text = std::fs::read_to_string(root.join(INVENTORY_PATH))?;
        Ok(Self::parse(&text)?)
    }

    /// Reads the list. Until `python3 scripts/device_tests.py tidy` is run after a merge, it may
    /// also hold the older five-column lines: a `cpu` one says nothing, and a `device` one is read.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let mut inventory = Self::default();
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = line.split('\t').collect();
            let (binary, name, variants) = match fields.as_slice() {
                [_, _, "cpu", _, _] => continue,
                [binary, name, variants] | [binary, name, "device", variants, _] => {
                    (binary, name, variants)
                }
                _ => {
                    return Err(format!(
                        "{INVENTORY_PATH}:{}: expected `<binary ID>\\t<test>\\t<builds>`",
                        index + 1
                    ));
                }
            };
            let case = TestCase {
                binary: (*binary).to_owned(),
                name: (*name).to_owned(),
            };
            for variant in variants.split(", ") {
                let ignored = variant.starts_with("ignored:");
                let variant = variant.strip_prefix("ignored:").unwrap_or(variant);
                inventory
                    .variants
                    .entry(variant.into())
                    .or_default()
                    .insert(case.clone(), ignored);
            }
        }
        Ok(inventory)
    }

    /// The packages of the cases that `self` lists and `now` does not: each is a CPU test from here
    /// on, and running it shows whether it still opens a device.
    pub(crate) fn unlisted_in(&self, now: &Self) -> BTreeSet<String> {
        let cases = |inventory: &Self| -> BTreeSet<TestCase> {
            inventory
                .variants
                .values()
                .flat_map(|cases| cases.keys().cloned())
                .collect()
        };
        cases(self)
            .difference(&cases(now))
            .map(|case| case.package().to_owned())
            .collect()
    }

    /// The device cases that run in the build `variant`, optionally only those of `packages`.
    pub(crate) fn device_cases(
        &self,
        variant: &str,
        packages: Option<&BTreeSet<String>>,
    ) -> Vec<TestCase> {
        self.variants
            .get(variant)
            .into_iter()
            .flatten()
            .filter(|(case, ignored)| {
                !**ignored && packages.is_none_or(|allowed| allowed.contains(case.package()))
            })
            .map(|(case, _)| case.clone())
            .collect()
    }

    /// The device cases that some build marks ignored.
    pub(crate) fn ignored_device_cases(&self) -> BTreeSet<&TestCase> {
        self.variants
            .values()
            .flatten()
            .filter(|(_, ignored)| **ignored)
            .map(|(case, _)| case)
            .collect()
    }

    /// The device cases of `binary` that some build runs without `--ignored`.
    pub(crate) fn unignored_cases(&self, binary: &str) -> BTreeSet<TestCase> {
        self.variants
            .values()
            .flatten()
            .filter(|(case, ignored)| !**ignored && case.binary == binary)
            .map(|(case, _)| case.clone())
            .collect()
    }

    /// Every listed case, whatever its build, optionally only those of `packages`.
    pub(crate) fn every_case(&self, packages: Option<&BTreeSet<String>>) -> BTreeSet<TestCase> {
        self.variants
            .values()
            .flat_map(BTreeMap::keys)
            .filter(|case| packages.is_none_or(|allowed| allowed.contains(case.package())))
            .cloned()
            .collect()
    }
}

/// cargo-nextest filters that match exactly `cases`, one for each binary.
pub(crate) fn nextest_filters<'a>(cases: impl Iterator<Item = &'a TestCase>) -> Vec<String> {
    let mut by_binary: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for case in cases {
        by_binary
            .entry(case.binary.as_str())
            .or_default()
            .push(case.name.as_str());
    }
    by_binary
        .into_iter()
        .map(|(binary, names)| {
            let tests: Vec<String> = names.iter().map(|name| format!("test(={name})")).collect();
            format!("(binary_id(={binary}) & ({}))", tests.join(" | "))
        })
        .collect()
}

/// The `-E` arguments that select exactly `cases`. cargo-nextest ORs several.
pub(crate) fn nextest_filter_args(cases: &[TestCase]) -> Vec<String> {
    nextest_filters(cases.iter())
        .into_iter()
        .flat_map(|filter| ["-E".to_owned(), filter])
        .collect()
}
