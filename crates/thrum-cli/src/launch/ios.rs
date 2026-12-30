use crate::fs::{self, Run as _};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{
    Result, catalog,
    direct::reported::Reported,
    engine::{Set, Stage},
    own::Turn,
    refusal::Refusal,
    rules::{Cargo, has_kind, probe::messages, text},
    source, targets,
};

const MIN_IOS: &str = "18.0";

pub(crate) use crate::process::IosEnvironment;

pub(crate) fn prerequisites(compiler: &OsStr, targets: &[&str]) -> Result<()> {
    for target in targets {
        targets::have(compiler, target)?;
    }
    let sdk = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .run_and_read()?;
    if !sdk.status.success() || String::from_utf8_lossy(&sdk.stdout).trim().is_empty() {
        return Err(Refusal::new(
            "missing-tool",
            "missing Xcode iOS Simulator SDK. Install Xcode and select it with xcode-select",
        )
        .into());
    }
    Ok(())
}

pub(super) fn build_app(
    cargo: &Cargo<'_>,
    digest: &str,
    work: &Path,
    dev: bool,
) -> Result<(PathBuf, String, Reported)> {
    let target = cargo.game["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|target| has_kind(target, "lib") || has_kind(target, "rlib"))
        .ok_or("the game must declare a library target (src/lib.rs with pub fn game() -> Game) to run on iOS")?;
    let lib_name = text(target, "name")?.replace('-', "_");
    let pkg_name = text(cargo.game, "name")?;

    let _turn = turn(cargo, &IosBuild::RUN)?;
    let (rlib, links, reported) = build_ios_rlib(cargo, pkg_name, digest, dev, &IosBuild::RUN)?;
    fs::create_dir_all(work)?;
    let staticlib = link_ios_staticlib(cargo, &lib_name, &rlib, &links, work, &IosBuild::RUN)?;
    let (app, id) = package_ios_app(pkg_name, &staticlib, work)?;
    Ok((app, id, reported))
}

/// One iPhone build of the game's library: the simulator's for `thrum run --ios`, and each slice of
/// an export, built as a release with no path to this machine's store.
pub(crate) struct IosBuild<'a> {
    pub(crate) target: &'a str,
    pub(crate) export: Option<&'a [String]>,
}

impl IosBuild<'_> {
    const RUN: IosBuild<'static> = IosBuild {
        target: targets::SIMULATOR,
        export: None,
    };
}

/// Wait for the folder this build writes its library into, which the link after it reads.
fn turn(cargo: &Cargo<'_>, build: &IosBuild<'_>) -> Result<Turn> {
    let folder = Path::new(text(cargo.metadata, "target_directory")?);
    Turn::wait(&folder.join(build.target))
}

/// The game's library linked with its start function, as a static library for one iPhone target.
pub(crate) fn export_staticlib(
    cargo: &Cargo<'_>,
    digest: &str,
    work: &Path,
    build: &IosBuild<'_>,
) -> Result<PathBuf> {
    let target = cargo.game["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|target| has_kind(target, "lib") || has_kind(target, "rlib"))
        .ok_or("the game must declare a library target (src/lib.rs with pub fn game() -> Game) to export for the iPhone")?;
    let lib_name = text(target, "name")?.replace('-', "_");
    let _turn = turn(cargo, build)?;
    let (rlib, links, _) = build_ios_rlib(cargo, text(cargo.game, "name")?, digest, false, build)?;
    fs::create_dir_all(work)?;
    link_ios_staticlib(cargo, &lib_name, &rlib, &links, work, build)
}

/// The iPhone shell's Swift entry point, which an exported Xcode project compiles.
pub(crate) fn main_swift() -> String {
    [
        thrum_app_web::IOS_BOOTSTRAP,
        include_str!("../../support/ios-main.swift"),
    ]
    .concat()
}

/// The oldest iOS a game runs on.
pub(crate) const MINIMUM_IOS: &str = MIN_IOS;

/// The C compiler's form of an export's path remaps. A static library is not linked until Xcode
/// links the app, so C objects built with debugging records (ring's, in the transport, always are on
/// Apple targets) would otherwise carry this Mac's folders. Stripping the finished archive instead
/// is wrong: Apple's `strip` drops the `.llvm.` suffixes that keep LLVM's per-unit copies of a
/// function apart, and Xcode's link then binds calls to a copy with another calling convention.
fn c_remaps(remaps: &[String]) -> String {
    remaps
        .iter()
        .filter_map(|flag| flag.strip_prefix("--remap-path-prefix="))
        .map(|pair| format!("-ffile-prefix-map={pair}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn build_ios_rlib(
    cargo: &Cargo<'_>,
    pkg_name: &str,
    digest: &str,
    dev: bool,
    variant: &IosBuild<'_>,
) -> Result<(PathBuf, std::collections::BTreeSet<String>, Reported)> {
    let mut build = cargo.command("build");
    if let Some(remaps) = variant.export {
        cargo.assets.apply_export(&mut build);
        build
            .arg("--release")
            .env("CARGO_ENCODED_RUSTFLAGS", remaps.join("\x1f"))
            .env("CARGO_PROFILE_RELEASE_STRIP", "debuginfo")
            .env("CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_STRIP", "none")
            .env(
                format!("CFLAGS_{}", variant.target.replace('-', "_")),
                c_remaps(remaps),
            );
    } else {
        cargo.assets.apply(&mut build);
    }
    build
        .args([
            "--locked",
            "-p",
            pkg_name,
            "--lib",
            "--target",
            variant.target,
            "--message-format=json",
        ])
        .env("IPHONEOS_DEPLOYMENT_TARGET", MIN_IOS)
        .env("THRUM_CHECKED_RULES_DIGEST", digest);
    let stage = if variant.export.is_some() {
        Stage::Shipping
    } else {
        Stage::Making
    };
    let set = cargo.use_engine(&mut build, Some(variant.target), stage)?;
    if dev && set.is_none() {
        build.args(["--features", &source::dev_feature(cargo.game)?]);
    }
    let content: BTreeMap<_, _> = catalog::files(&cargo.directory.join("assets/content"))?
        .into_iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "ron"))
        .map(|path| -> Result<_> {
            let relative = path
                .strip_prefix(cargo.directory)?
                .to_str()
                .ok_or("non-UTF-8 content path")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            Ok((relative, fs::read_to_string(path)?))
        })
        .collect::<Result<_>>()?;
    build.env("THRUM_SDK_CONTENT_JSON", serde_json::to_string(&content)?);

    let report = Reported::start();
    let artifacts = messages(&mut build)?;
    let mut links = std::collections::BTreeSet::new();
    links.extend(set.iter().flat_map(Set::searches));
    let mut rlib = None;
    for artifact in &artifacts {
        if artifact["reason"] == "build-script-executed" {
            for linked in artifact["linked_paths"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str)
            {
                links.insert(linked.to_owned());
            }
            continue;
        }
        if artifact["reason"] != "compiler-artifact" {
            continue;
        }
        for file in artifact["filenames"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
        {
            let path = Path::new(file);
            if let Some(parent) = path.parent() {
                links.insert(format!("dependency={}", parent.display()));
            }
            if rlib.is_none()
                && artifact["package_id"] == cargo.game["id"]
                && (has_kind(&artifact["target"], "lib") || has_kind(&artifact["target"], "rlib"))
                && path.extension().is_some_and(|ext| ext == "rlib")
            {
                rlib = Some(path.to_owned());
            }
        }
    }
    let rlib = rlib.ok_or("Cargo did not emit an .rlib for the iOS simulator build")?;
    let reported = if variant.export.is_none() {
        report.cargo(cargo, &artifacts)?
    } else {
        report
    };
    Ok((rlib, links, reported))
}

fn link_ios_staticlib(
    cargo: &Cargo<'_>,
    lib_name: &str,
    rlib: &Path,
    links: &std::collections::BTreeSet<String>,
    work: &Path,
    variant: &IosBuild<'_>,
) -> Result<PathBuf> {
    let shim_rs = work.join("ios_shim.rs");
    fs::write(
        &shim_rs,
        format!(
            "#[unsafe(no_mangle)]\npub extern \"C\" fn thrum_mobile_start() {{\n    if let Err(error) = {lib_name}::game().run() {{\n        eprintln!(\"thrum iOS launch failed: {{error}}\");\n    }}\n}}\n"
        ),
    )?;
    let staticlib = work.join("libthrum_ios_game.a");
    let mut rustc = Command::new(&cargo.compiler);
    rustc
        .args([
            "--crate-name",
            "thrum_ios_game",
            "--crate-type",
            "staticlib",
            "--edition",
            "2024",
            "--target",
            variant.target,
            "--extern",
        ])
        .arg(format!("{lib_name}={}", rlib.display()));
    if let Some(remaps) = variant.export {
        rustc.args(["-C", "opt-level=3", "-C", "strip=debuginfo"]);
        rustc.args(remaps);
    }
    for link in links {
        rustc.args(["-L", link]);
    }
    rustc
        .arg("-o")
        .arg(&staticlib)
        .arg(&shim_rs)
        .env("IPHONEOS_DEPLOYMENT_TARGET", MIN_IOS);
    let output = rustc.run_and_read()?;
    if !output.status.success() {
        return Err(format!(
            "failed to link iOS simulator static library:\n{}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(staticlib)
}

fn package_ios_app(pkg_name: &str, staticlib: &Path, work: &Path) -> Result<(PathBuf, String)> {
    let sdk_out = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .run_and_read()?;
    let sdk = String::from_utf8_lossy(&sdk_out.stdout).trim().to_owned();
    if !sdk_out.status.success() || sdk.is_empty() {
        return Err("could not locate iphonesimulator SDK".into());
    }

    let sanitized: String = pkg_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let bundle_id = format!("org.thrum.sdk.{sanitized}");
    let app = work.join("ThrumGame.app");
    let cache = work.join("module-cache");
    fs::create_dir_all(&app)?;
    fs::create_dir_all(&cache)?;

    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key><string>en</string>
    <key>CFBundleDisplayName</key><string>{pkg_name}</string>
    <key>CFBundleExecutable</key><string>ThrumGame</string>
    <key>CFBundleIdentifier</key><string>{bundle_id}</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleName</key><string>ThrumGame</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>0.1</string>
    <key>CFBundleVersion</key><string>1</string>
    <key>LSRequiresIPhoneOS</key><true/>
    <key>MinimumOSVersion</key><string>{MIN_IOS}</string>
    <key>CADisableMinimumFrameDurationOnPhone</key><true/>
    <key>UIApplicationSceneManifest</key>
    <dict>
        <key>UIApplicationSupportsMultipleScenes</key><false/>
        <key>UISceneConfigurations</key>
        <dict>
            <key>UIWindowSceneSessionRoleApplication</key>
            <array>
                <dict>
                    <key>UISceneConfigurationName</key><string>Thrum Game</string>
                    <key>UISceneDelegateClassName</key><string>ThrumSceneDelegate</string>
                </dict>
            </array>
        </dict>
    </dict>
    <key>UILaunchScreen</key><dict/>
    <key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
    <key>UISupportedInterfaceOrientations</key>
    <array>
        <string>UIInterfaceOrientationPortrait</string>
        <string>UIInterfaceOrientationLandscapeLeft</string>
        <string>UIInterfaceOrientationLandscapeRight</string>
    </array>
</dict>
</plist>
"#
    );
    fs::write(app.join("Info.plist"), plist)?;
    let swift_main = work.join("main.swift");
    fs::write(&swift_main, main_swift())?;

    let swift_out = Command::new("xcrun")
        .args([
            "swiftc",
            "-target",
            &format!("arm64-apple-ios{MIN_IOS}-simulator"),
            "-sdk",
            &sdk,
            "-module-cache-path",
        ])
        .arg(&cache)
        .arg(&swift_main)
        .arg(staticlib)
        .args([
            "-framework",
            "UIKit",
            "-framework",
            "Foundation",
            "-framework",
            "CoreFoundation",
            "-framework",
            "CoreGraphics",
            "-framework",
            "QuartzCore",
            "-framework",
            "Metal",
            // The sound output: AUDIO's Apple unit and the app's audio session.
            "-framework",
            "AudioToolbox",
            "-framework",
            "AVFAudio",
            "-lobjc",
            "-o",
        ])
        .arg(app.join("ThrumGame"))
        .env("SDKROOT", &sdk)
        .env("CLANG_MODULE_CACHE_PATH", &cache)
        .env("SWIFT_MODULE_CACHE_PATH", &cache)
        .run_and_read()?;
    if !swift_out.status.success() {
        return Err(format!(
            "swiftc failed to link iOS simulator app:\n{}",
            String::from_utf8_lossy(&swift_out.stderr)
        )
        .into());
    }

    Ok((app, bundle_id))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_cli_appends_one_game_entry_to_the_simulator_bridge() {
        let main = super::main_swift();
        assert!(main.starts_with(thrum_app_web::IOS_BOOTSTRAP));
        for marker in [
            "MobileApplication.start()",
            "struct MobileApplication:",
            "thrum_ios_request_orientation",
            "protocol ThrumMobileApplication",
        ] {
            assert_eq!(main.matches(marker).count(), 1, "{marker}");
        }
    }

    #[test]
    fn c_objects_take_the_exports_path_remaps_in_order() {
        let remaps = [
            "--remap-path-prefix=/Users/me=home".to_owned(),
            "--remap-path-prefix=/Users/me/.cargo=cargo".to_owned(),
        ];
        assert_eq!(
            super::c_remaps(&remaps),
            "-ffile-prefix-map=/Users/me=home -ffile-prefix-map=/Users/me/.cargo=cargo"
        );
    }
}
