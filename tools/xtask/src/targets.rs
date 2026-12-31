//! Web, Windows and iOS cross-target checks.

#[cfg(target_os = "macos")]
use crate::cross_target;
use crate::runner::{TaskResult, cargo};

pub(crate) struct WebLint {
    pub(crate) packages: &'static [&'static str],
    pub(crate) targets: &'static str,
    pub(crate) features: Option<&'static str>,
    /// Whether the packages' own default features are on.
    default_features: bool,
}

// Separate invocations keep Cargo from unifying features across these configurations.
pub(crate) const WEB_LINT: &[WebLint] = &[
    WebLint {
        packages: &["thrum-game"],
        targets: "--lib",
        features: None,
        default_features: true,
    },
    WebLint {
        packages: &["thrum-game"],
        targets: "--lib",
        features: Some("multiplayer,dev"),
        default_features: true,
    },
    // A checked page may need either, both or neither. Compile each set on its own.
    WebLint {
        packages: &["thrum-game"],
        targets: "--lib",
        features: Some("multiplayer,weather"),
        default_features: true,
    },
    WebLint {
        packages: &["thrum-game"],
        targets: "--lib",
        features: Some("multiplayer,water"),
        default_features: true,
    },
    // The page of a game with a sky, which plays alone.
    WebLint {
        packages: &["thrum-game"],
        targets: "--lib",
        features: Some("dev,weather,water"),
        default_features: true,
    },
    WebLint {
        packages: &["thrum-audio"],
        targets: "--lib",
        features: Some("mix-module"),
        default_features: true,
    },
    WebLint {
        packages: &["thrum-transport", "link-proof"],
        targets: "--lib",
        features: Some("thrum-transport/browser"),
        default_features: true,
    },
    WebLint {
        packages: &["v1-game", "thrum-app"],
        targets: "--lib",
        features: None,
        default_features: true,
    },
    // The coast includes generated declarations for both the rivers and the settled beach.
    WebLint {
        packages: &["water-scene"],
        targets: "--lib",
        features: None,
        default_features: true,
    },
    // The development page also supports material hook reload.
    WebLint {
        packages: &["v1-game", "thrum-app"],
        targets: "--lib",
        features: Some("dev-material"),
        default_features: true,
    },
    WebLint {
        packages: &[
            "thrum-starter",
            "thrum-stones",
            "thrum-lighthouse",
            "thrum-scene-kit",
        ],
        targets: "--all-targets",
        features: None,
        default_features: true,
    },
    // The page that ships, as `sh tests/v1-game/web/build.sh` builds it, without what proves the engine.
    WebLint {
        packages: &["v1-game"],
        targets: "--lib",
        features: None,
        default_features: false,
    },
    // A page of a game that has neither an interface nor sound.
    WebLint {
        packages: &["thrum-game"],
        targets: "--lib",
        features: Some("play"),
        default_features: false,
    },
];

#[cfg(target_os = "macos")]
pub(crate) fn check_windows() -> TaskResult {
    cross_target::check_windows()
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn check_windows() -> TaskResult {
    Err("the Windows type-check runs on macOS; this host compiles the workspace off Apple".into())
}

/// The engine as a game on the iPhone simulator has it, while it is made and for its players.
/// `./dev check` compiles neither, so a fault in either showed only when somebody made a release.
pub(crate) fn check_phone() -> TaskResult {
    for features in [
        "multiplayer,play,ui,sound,weather,water,dev",
        "multiplayer,play,ui,sound,weather,water",
    ] {
        cargo(&[
            "check",
            "--locked",
            "--offline",
            "--package",
            "thrum-game",
            "--no-default-features",
            "--features",
            features,
            "--target",
            "aarch64-apple-ios-sim",
        ])?;
    }
    Ok(())
}

pub(crate) fn check_web() -> TaskResult {
    for lint in WEB_LINT {
        let mut args = vec![
            "clippy",
            "--locked",
            "--offline",
            lint.targets,
            "--target",
            "wasm32-unknown-unknown",
        ];
        for package in lint.packages {
            args.extend(["--package", package]);
        }
        if let Some(features) = lint.features {
            args.extend(["--features", features]);
        }
        if !lint.default_features {
            args.push("--no-default-features");
        }
        args.extend(["--", "-D", "warnings"]);
        cargo(&args)?;
    }
    // An exported 2D game leaves out what draws 3D scenes (crates/thrum-render/src/solid.rs).
    cargo(&[
        "clippy",
        "--lib",
        "--no-default-features",
        "--locked",
        "--offline",
        "--config",
        r#"target.wasm32-unknown-unknown.rustflags=["--cfg", "thrum_flat"]"#,
        "--target",
        "wasm32-unknown-unknown",
        "--package",
        "thrum-game",
        "--features",
        "multiplayer,interface,sound",
        "--",
        "-D",
        "warnings",
    ])
}
