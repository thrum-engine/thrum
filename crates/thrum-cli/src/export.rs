//! `thrum export`: what a player or an operator is given.
//!
//! Every export is a release build with the SDK's `dev` feature off. It is refused where the
//! game's generated catalog is stale, where its resolved dependencies would carry the dev link, or
//! where its rules check fails, each with the step to take. It carries its rules' recorded pass and
//! its cooked store inside it, and no path into the game's folder or an engine checkout, so it runs
//! wherever it is copied.

mod ios;
mod licences;
mod plan;
mod server;
mod staging;
mod store;
mod web;

use crate::fs::{self, Run as _};
pub(crate) use plan::resolved_features;
use plan::{Plan, bundle_identifier, closure, triple};
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

use crate::{
    ProcessEnvironment, Result,
    args::{ExportCommand, ExportTarget},
    catalog,
    engine::{PAGE, Stage},
    metadata,
    one_graph::Graph,
    rules::{self, Cargo, text},
    source, targets,
};

/// A probe from an older SDK can say nothing about either feature. Keep the
/// complete set for unknown answers, even for games which start in an empty menu.
fn shipping_page(face: &Value) -> Stage {
    match (
        face["is_3d"].as_bool(),
        face["uses_weather"].as_bool(),
        face["uses_water"].as_bool(),
    ) {
        (Some(false), _, _) => Stage::ShippingFlat,
        (Some(true), Some(false), Some(false)) => Stage::ShippingIndoor,
        (Some(true), Some(true), Some(false)) => Stage::ShippingWeather,
        (Some(true), Some(false), Some(true)) => Stage::ShippingWater,
        _ => Stage::Shipping,
    }
}

/// Build one target and return what was made with the folder that holds it.
pub(crate) fn run(
    directory: &Path,
    command: &ExportCommand,
    legacy: Option<&Path>,
    environment: &ProcessEnvironment,
) -> Result<(Value, PathBuf)> {
    let target = command.target;
    let metadata = metadata::matched(directory, legacy)?;
    let game = metadata::package(&metadata, directory)?;
    let compiler = rules::compiler(environment.rustc.clone(), directory)?;
    let path = crate::prepared_path(&compiler, environment.path.as_ref());
    let web = target == ExportTarget::Web;
    if web {
        targets::have(&compiler, PAGE)?;
    }
    if target == ExportTarget::Ios {
        crate::launch::ios::prerequisites(&compiler, &ios::SLICES)?;
    }
    let name = text(game, "name")?;
    // A store of the export's own, so that nothing saved while it copies changes what ships.
    let output = Path::new(text(&metadata, "target_directory")?)
        .join("sdk")
        .join(name)
        .join("export");
    let assets = catalog::Assets::prepare(
        directory,
        output.clone(),
        true,
        false,
        legacy.and(environment.fixture.clone()),
    )
    .map_err(|error| -> Result<catalog::Assets> {
        let text = error.to_string();
        if text.contains("T0612") {
            Err(format!(
                "thrum export refused: {text}\nThe game's generated asset catalog, src/art.rs, is stale. Run `thrum check --cook` to write it, then export again."
            )
            .into())
        } else {
            Err(error)
        }
    });
    let assets = match assets {
        Ok(assets) => assets,
        Err(result) => result?,
    };
    environment.tell_of_the_move(&assets);
    let cargo = Cargo {
        directory,
        game,
        metadata: &metadata,
        assets: &assets,
        legacy,
        structured_findings: false,
        agent: false,
        launch_jobs: None,
        web,
        compiler,
        path,
        engine: environment.engine.clone(),
    };
    let closure = closure(&cargo, target)?;
    let digest = rules::check(&cargo, &output).map_err(|error| {
        format!(
            "thrum export refused: the game's rules check failed.\n{error}\nFix what it names and run `thrum check`, then export again."
        )
    })?;
    rules::tell(cargo.assets.stand_ins().as_slice());
    let out = command
        .out
        .clone()
        .unwrap_or_else(|| directory.join("export").join(target.name()));
    let out = if out.is_absolute() {
        out
    } else {
        std::env::current_dir()?.join(out)
    };
    let staging = staging::Staging::new(&out, name, target.name())?;
    let face = match target {
        ExportTarget::Web => Some(rules::face(&cargo, &output)?),
        _ => None,
    };
    let stage = face.as_ref().map_or(Stage::Shipping, shipping_page);
    let graph = if web { Graph::of(&cargo, stage)? } else { None };
    let plan = Plan::new(&cargo, graph.as_ref(), &digest, stage, environment, &output)?;
    let mut record = match target {
        ExportTarget::Mac => mac(&plan, staging.folder())?,
        ExportTarget::Web => web::export(&plan, staging.folder(), &face.expect("a page's face"))?,
        ExportTarget::Ios => ios::export(&plan, staging.folder())?,
        ExportTarget::Server => server::export(&plan, staging.folder(), environment)?,
    };
    record["target"] = json!(target.name());
    record["game"] = json!(name);
    record["tool"] = json!({"version": source::VERSION, "revision": source::REVISION});
    record["release"] = json!(true);
    record["sdk_features"] = if let Some(features) = closure {
        json!(features)
    } else {
        let fit = cargo.fit(Some(triple(target)), plan.stage())?;
        fit.features().split(',').collect()
    };
    staging::seal(staging.folder(), &mut record)?;
    staging.publish()?.retire(&mut record);

    Ok((record, out))
}

/// `--mac`: an app bundle with the game and its cooked store inside. Not signed: signing and
/// notarising need the maker's own Apple developer identity.
fn mac(plan: &Plan<'_>, folder: &Path) -> Result<Value> {
    let binary = plan.binary()?.to_owned();
    let mut build = plan.cargo_build(ExportTarget::Mac, None)?;
    build
        .args(["-p", text(plan.cargo.game, "name")?, "--bin", &binary])
        .env("THRUM_SDK_CONTENT_JSON", plan.content()?);
    let turn = plan.turn(ExportTarget::Mac)?;
    let executable = plan.built(&mut build, "bin", None)?;
    let package = text(plan.cargo.game, "name")?;
    let app = folder.join(format!("{package}.app"));
    let contents = app.join("Contents");
    fs::create_dir_all(contents.join("MacOS"))?;
    let program = contents.join("MacOS").join(&binary);
    fs::copy(&executable, &program)?;
    drop(turn);
    let resources = contents.join("Resources");
    fs::create_dir_all(&resources)?;
    let store_bytes = plan.native_store(&resources)?;
    licences::write(plan, ExportTarget::Mac, &resources)?;
    fs::write(
        contents.join("Info.plist"),
        info_plist(&[
            ("CFBundleExecutable", &binary),
            ("CFBundleIdentifier", &bundle_identifier(package)),
            ("CFBundleName", package),
            ("CFBundleDisplayName", package),
            ("CFBundlePackageType", "APPL"),
            (
                "CFBundleShortVersionString",
                text(plan.cargo.game, "version")?,
            ),
            ("CFBundleVersion", "1"),
            ("CFBundleInfoDictionaryVersion", "6.0"),
            ("LSMinimumSystemVersion", "14.0"),
            ("NSHighResolutionCapable", "true"),
            ("NSPrincipalClass", "NSApplication"),
        ]),
    )?;
    // This also takes out the linker's debug map, which names the object files the standard library
    // and C dependencies were linked from by their paths on this Mac.
    let stripped = std::process::Command::new("xcrun")
        .args(["strip", "-S"])
        .arg(&program)
        .run_and_read()?;
    if !stripped.status.success() {
        return Err(format!(
            "strip could not remove the program's debug map: {}",
            String::from_utf8_lossy(&stripped.stderr)
        )
        .into());
    }
    // An ad-hoc signature over the whole bundle, as the linker gives the program alone: the
    // bundle verifies and opens on this Mac. Signing for other Macs needs the maker's identity.
    let signed = std::process::Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(&app)
        .run_and_read()?;
    if !signed.status.success() {
        return Err(format!(
            "codesign could not seal the app bundle: {}",
            String::from_utf8_lossy(&signed.stderr)
        )
        .into());
    }
    // Measured as shipped: stripped and sealed.
    let program_bytes = fs::metadata(&program)?.len();
    Ok(json!({
        "app": format!("{package}.app"),
        "licences": format!("{package}.app/Contents/Resources/{}", licences::FILE),
        "artifacts": {
            format!("{package}.app/Contents/MacOS/{binary}"): program_bytes,
            format!("{package}.app/Contents/Resources/sdk"): store_bytes,
        },
    }))
}

pub(super) fn info_plist(entries: &[(&str, &str)]) -> String {
    let mut plist = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n",
    );
    for (key, value) in entries {
        let value = match *value {
            "true" => "<true/>".to_owned(),
            "false" => "<false/>".to_owned(),
            text => format!(
                "<string>{}</string>",
                text.replace('&', "&amp;").replace('<', "&lt;")
            ),
        };
        let _written = writeln!(plist, "    <key>{key}</key>{value}");
    }
    plist.push_str("</dict>\n</plist>\n");
    plist
}

#[cfg(test)]
mod tests {
    use super::{Stage, json, shipping_page};

    #[test]
    fn cleanup_warning_preserves_the_shipping_advice() {
        let mut reply = json!({"advice":"Compress the web program."});
        super::staging::note_cleanup(&mut reply, &std::io::Error::other("folder busy"));
        let advice = reply["advice"].as_str().expect("command advice");
        assert!(advice.starts_with("Compress the web program.\n"));
        assert!(advice.contains("installed"));
        assert!(advice.contains("folder busy"));
    }

    #[test]
    fn page_sets_include_every_declared_feature_and_cover_an_older_probe() {
        for (weather, water, expected) in [
            (false, false, Stage::ShippingIndoor),
            (true, false, Stage::ShippingWeather),
            (false, true, Stage::ShippingWater),
            (true, true, Stage::Shipping),
        ] {
            let face = json!({"is_3d":true,"uses_weather":weather,"uses_water":water});
            assert!(shipping_page(&face) == expected, "{face}");
        }
        assert!(shipping_page(&json!({"is_3d": false})) == Stage::ShippingFlat);
        for old in [
            json!({}),
            json!({"is_3d": true}),
            json!({"is_3d": true,"uses_water": false}),
        ] {
            assert!(shipping_page(&old) == Stage::Shipping);
        }
    }
}
