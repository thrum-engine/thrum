//! The notices that go with an exported game: of the engine, which its compiled crates carry, and of
//! what the game itself uses.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;

use super::plan::{Plan, triple};
use crate::{
    Result,
    args::ExportTarget,
    engine_kit::licences::{self, Notice},
    fs::{self, Run as _},
    rules::text,
    source,
};

pub(super) use crate::engine_kit::licences::FILE;

/// Write what players get with the game into a folder. Each of these packages asks for that.
pub(super) fn write(plan: &Plan<'_>, target: ExportTarget, folder: &Path) -> Result<()> {
    fs::write(folder.join(FILE), notices(plan, target)?)?;
    Ok(())
}

fn notices(plan: &Plan<'_>, target: ExportTarget) -> Result<String> {
    let cargo = plan.builds();
    let name = text(cargo.game, "name")?;
    let triple = triple(target);
    let mut used = used(&mut cargo.command("metadata"), triple, name)?;
    // What the maker of the game wrote needs none.
    used.retain(|package| package["name"] != source::GAME_CRATE);
    let (own, others): (Vec<_>, Vec<_>) = used
        .into_iter()
        .partition(|package| package["source"].is_null());
    let version = source::VERSION;
    let engine = if let Some(checkout) = cargo.engine_source()? {
        if target == ExportTarget::Server && cfg!(not(target_os = "linux")) {
            let source = checkout.source()?;
            let used = used_elsewhere(plan, &source, triple)?;
            licences::of_an_engine(version, source::COMPILER, &source, &folders(&used)?)?
        } else {
            let set = cargo.engine_set(Some(triple), plan.stage())?;
            let set = set.ok_or("the game has no compiled engine")?;
            fs::read_to_string(set.folder.join(FILE))?
        }
    } else {
        // It is compiled with the game, and what the two use is one list.
        let engine = source::resolved_thrum(cargo.metadata, cargo.game)?;
        let manifest = fs::canonicalize(text(engine, "manifest_path")?)?;
        let root = manifest.ancestors().nth(3).unwrap_or(&manifest);
        let mut all = folders(&own)?;
        all.retain(|folder| folder.starts_with(root));
        all.extend(folders(&others)?);
        return Ok(licences::of_an_engine(
            version,
            source::COMPILER,
            root,
            &all,
        )?);
    };
    if others.is_empty() {
        return Ok(engine);
    }
    let notices = folders(&others)?;
    let notices: Vec<_> = notices
        .iter()
        .map(|folder| Notice::of(folder, None))
        .collect::<std::io::Result<_>>()?;
    Ok(format!("{}\n{engine}", licences::file(name, &notices)))
}

/// What the engine of the Linux host uses, which was compiled in a container and stays there. That
/// left the crates on this Mac.
fn used_elsewhere(plan: &Plan<'_>, source: &Path, triple: &str) -> Result<Vec<Value>> {
    let cargo = plan.builds();
    let features = cargo.fit(Some(triple), plan.stage())?.features();
    let mut metadata = cargo.command("metadata");
    metadata
        .current_dir(source.join("crates/thrum-game"))
        .args(["--no-default-features", "--features", &features]);
    used(&mut metadata, triple, source::SDK)
}

/// The folders of the packages that a program of `package` is linked from. Macros are not: they run
/// while it is compiled.
fn used(metadata: &mut Command, triple: &str, package: &str) -> Result<Vec<Value>> {
    let said = metadata
        .args(["--locked", "--format-version", "1", "--filter-platform"])
        .arg(triple)
        .run_and_read()?;
    if !said.status.success() {
        let why = String::from_utf8_lossy(&said.stderr);
        return Err(format!("Cargo could not name what the game uses: {}", why.trim()).into());
    }
    Ok(linked(&serde_json::from_slice(&said.stdout)?, package))
}

fn linked(metadata: &Value, package: &str) -> Vec<Value> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let mut packages: BTreeMap<String, Value> = list(&metadata["packages"])
        .into_iter()
        .filter_map(|package| Some((package["id"].as_str()?.to_owned(), package)))
        .collect();
    let uses: BTreeMap<_, _> = list(&metadata["resolve"]["nodes"])
        .into_iter()
        .filter_map(|node| Some((node["id"].as_str()?.to_owned(), list(&node["deps"]))))
        .collect();
    // The one in the workspace, should another package have the same name.
    let own = packages
        .iter()
        .find(|(_, own)| own["name"] == package && own["source"].is_null());
    let mut next: Vec<String> = own.map(|(id, _)| id.clone()).into_iter().collect();
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    while let Some(id) = next.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(package) = packages.remove(&id) else {
            continue;
        };
        let targets = list(&package["targets"]);
        if targets
            .iter()
            .any(|target| crate::rules::has_kind(target, "proc-macro"))
        {
            continue;
        }
        found.push(package);
        for edge in uses.get(&id).into_iter().flatten() {
            let kinds = list(&edge["dep_kinds"]);
            if kinds.iter().any(|kind| kind["kind"].is_null())
                && let Some(id) = edge["pkg"].as_str()
            {
                next.push(id.to_owned());
            }
        }
    }
    found.sort_by_key(|package| package["name"].to_string());
    found
}

/// The folders of packages.
fn folders(used: &[Value]) -> Result<Vec<PathBuf>> {
    let folders = used.iter().map(|package| {
        let manifest = Path::new(text(package, "manifest_path")?);
        Ok(manifest.parent().unwrap_or(manifest).to_owned())
    });
    folders.collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::linked;

    #[test]
    fn only_what_is_linked_into_a_game_needs_a_notice() {
        let package = |name: &str, kind: &str, source: Option<&str>| json!({"id": name, "name": name, "source": source, "targets": [{"kind": [kind]}]});
        let edge = |to: &str, kind: Option<&str>| json!({"pkg": to, "dep_kinds": [{"kind": kind}]});
        let metadata = json!({
            "packages": [
                package("game", "lib", None),
                package("rand", "lib", Some("registry")),
                package("serde", "lib", Some("registry")),
                package("serde_derive", "proc-macro", Some("registry")),
                package("syn", "lib", Some("registry")),
                package("cc", "lib", Some("registry")),
                package("unused", "lib", Some("registry")),
            ],
            "resolve": {"nodes": [
                {"id": "game", "deps": [edge("serde", None), edge("cc", Some("build")), edge("rand", None)]},
                {"id": "serde", "deps": [edge("serde_derive", None)]},
                {"id": "serde_derive", "deps": [edge("syn", None)]},
            ]},
        });
        let found = linked(&metadata, "game");
        let names: Vec<_> = found.iter().map(|found| found["name"].as_str()).collect();
        assert_eq!(names, [Some("game"), Some("rand"), Some("serde")]);
    }
}
