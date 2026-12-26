//! The program that a person installs, against a release that lies in a folder. The tool it brings is
//! a shell, which says how it was started.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    thread,
};

struct Release(PathBuf);

impl Drop for Release {
    fn drop(&mut self) {
        let _removed = fs::remove_dir_all(&self.0);
    }
}

const TOOL: &str = "tool.tar.xz";
/// What the shell is told to say.
const SAYS: &str = "echo \"$THRUM_LAUNCHER: $*${SAYS_BEFORE:+ before=$THRUM_MOVED_FROM}\"";

impl Release {
    /// Version 0.2.0, whose tool is in the folder `downloads`, and a game that is locked to it.
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("thrum-arrival-{name}-{}", std::process::id()));
        let _old = fs::remove_dir_all(&root);
        for folder in ["home/0.2.0", "downloads", "game", "packed"] {
            fs::create_dir_all(root.join(folder)).expect("make a folder");
        }
        let release = Self(root);
        let start = Path::new(env!("CARGO_MANIFEST_DIR")).join("../thrum-start/src/main.rs");
        let mut rustc = Command::new("rustc");
        rustc.args(["--edition", "2024", "-Copt-level=0", "-Cstrip=none"]);
        rustc.args(["-Dwarnings", "-o"]);
        run(rustc.arg(release.0.join("thrum")).arg(start));
        // A link, because macOS scans a program that is new to it before it starts.
        let mut link = Command::new("ln");
        run(link
            .args(["-s", "/bin/sh"])
            .arg(release.0.join("packed/thrum")));
        let archive = release.0.join("downloads").join(TOOL);
        let mut tar = Command::new("tar");
        tar.arg("-cJf").arg(&archive).arg("-C");
        run(tar.arg(release.0.join("packed")).arg("thrum"));
        release.write(
            "home/0.2.0/crate.txt",
            "source registry\nchecksum 0\npackage /nowhere\n",
        );
        release.sign();
        release.write(
            "game/Cargo.toml",
            "[package]\nname = \"game\"\n\n[dependencies]\nthrum-engine = \"0.2\"\n",
        );
        release.write(
            "game/Cargo.lock",
            "[[package]]\nname = \"thrum-engine\"\nversion = \"0.2.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
        );
        release
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).expect("write a file");
    }

    /// Have the release name its download as it is now.
    fn sign(&self) {
        let archive = self.0.join("downloads").join(TOOL);
        let mut sum = Command::new("shasum");
        let sum =
            String::from_utf8(run(sum.args(["-a", "256"]).arg(&archive)).stdout).expect("a sum");
        let sum = sum.split(' ').next().expect("a sum");
        let computer = if cfg!(target_os = "macos") {
            "apple-darwin"
        } else {
            std::env::consts::OS
        };
        let computer = format!("{}-{computer}", std::env::consts::ARCH);
        self.write(
            "home/0.2.0/release.txt",
            &format!("engine 0.2.0\npart tool-{computer} 200 {sum} {TOOL}\n"),
        );
    }

    fn thrum(&self) -> Command {
        let mut thrum = Command::new(self.0.join("thrum"));
        thrum
            .args(["-c", SAYS, "thrum", "check", "--strict"])
            .current_dir(self.0.join("game"))
            .env("THRUM_HOME", self.0.join("home"))
            .env("THRUM_DOWNLOADS", self.0.join("downloads"));
        thrum
    }

    /// A refusal, after which nothing of the tool is there.
    fn refused(&self) -> String {
        let said = self.thrum().output().expect("start thrum");
        assert!(!said.status.success());
        assert!(!self.0.join("home/0.2.0/tool").exists());
        let incoming = fs::read_dir(self.0.join("home/0.2.0/incoming")).expect("the folder");
        let left: Vec<_> = incoming.flatten().map(|entry| entry.file_name()).collect();
        assert!(
            left.iter()
                .all(|name| name.to_string_lossy().ends_with(".lock")),
            "{left:?}"
        );
        String::from_utf8(said.stderr).expect("text")
    }
}

fn run(command: &mut Command) -> Output {
    let done = command.output().expect("start a program");
    let said = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{command:?}: {said}");
    done
}

#[test]
fn a_game_brings_the_tool_of_its_version_once() {
    if cfg!(windows) {
        return;
    }
    let release = Release::new("once");
    // Two commands at once, as an editor and a person give them.
    let said = thread::scope(|scope| {
        let starts = [(); 2].map(|()| scope.spawn(|| run(&mut release.thrum())));
        starts.map(|start| start.join().expect("it ends"))
    });
    let own = fs::canonicalize(release.0.join("thrum")).expect("the program");
    for said in said {
        let out = String::from_utf8(said.stdout).expect("text");
        let (launcher, words) = out.trim().split_once(": ").expect("what the tool says");
        assert_eq!(fs::canonicalize(launcher).expect("the program"), own);
        assert_eq!(words, "check --strict");
    }
    // It is here now, and the download is not asked for again.
    fs::remove_dir_all(release.0.join("downloads")).expect("take the downloads away");
    let again = run(&mut release.thrum());
    assert_eq!(again.stderr, b"");
}

#[test]
fn a_download_that_is_damaged_or_missing_leaves_nothing() {
    if cfg!(windows) {
        return;
    }
    let release = Release::new("damaged");
    let archive = release.0.join("downloads").join(TOOL);
    let whole = fs::read(&archive).expect("the archive");
    let mut damaged = whole.clone();
    damaged[whole.len() / 2] ^= 1;
    fs::write(&archive, damaged).expect("damage it");
    let said = release.refused();
    assert!(
        said.contains("the download is not what 0.2.0 was released with"),
        "{said}"
    );
    // A release that names what cannot be unpacked is no better.
    fs::write(&archive, &whole[..whole.len() / 2]).expect("cut it");
    release.sign();
    let said = release.refused();
    assert!(said.contains("could not unpack the download"), "{said}");
    fs::remove_file(&archive).expect("take it away");
    let said = release.refused();
    assert!(said.contains("could not download file://"), "{said}");
    fs::write(&archive, &whole).expect("mend it");
    release.sign();
    run(&mut release.thrum());
}

#[test]
fn a_computer_without_a_tool_compiles_it_when_somebody_asks() {
    if cfg!(windows) {
        return;
    }
    let release = Release::new("compiles");
    // What is packed as the tool stands for its source here: this release has no tool for any computer.
    let known = release.0.join("home/0.2.0/release.txt");
    let says = fs::read_to_string(&known).expect("the release");
    let (engine, part) = says.split_once("part tool-").expect("its tool");
    let (_, rest) = part.split_once(' ').expect("its size");
    fs::write(&known, format!("{engine}part tool-source {rest}")).expect("name the source");
    let path = cargo(
        &release,
        "[ \"$1\" = build ] && [ -e thrum ] || exit 1\nmkdir -p \"$7/release\"\nprintf '#!/bin/sh\\necho \"$*\"\\n' > \"$7/release/thrum\"\nchmod +x \"$7/release/thrum\"",
    );
    let said = release
        .thrum()
        .env("PATH", &path)
        .output()
        .expect("start thrum");
    let said = String::from_utf8(said.stderr).expect("text");
    assert!(said.contains("0.2.0 does not come compiled for"), "{said}");
    let mut asked = release.thrum();
    asked.env("PATH", &path).env("THRUM_BUILD", "source");
    let said = String::from_utf8(run(&mut asked).stdout).expect("text");
    assert!(said.contains("check --strict"), "{said}");
    // The tool is all that stays of it, and the next command starts it.
    for folder in ["tool-source", "built/tool"] {
        assert!(
            !release.0.join("home/0.2.0").join(folder).exists(),
            "{folder}"
        );
    }
    fs::remove_dir_all(release.0.join("downloads")).expect("take the downloads away");
    run(&mut release.thrum());
}

#[test]
fn an_engine_from_git_or_a_checkout_has_a_tool_of_its_own() {
    if cfg!(windows) {
        return;
    }
    let release = Release::new("git");
    run(&mut release.thrum());
    let lock = |source: &str| {
        let text = format!("[[package]]\nname = \"thrum-engine\"\nversion = \"0.2.0\"\n{source}");
        release.write("game/Cargo.lock", &text);
        String::from_utf8(release.thrum().output().expect("start thrum").stderr).expect("text")
    };
    let said = lock("source = \"git+https://example.org/thrum?branch=main#0abc\"\n");
    let install =
        "cargo install --locked --force --git https://example.org/thrum --rev 0abc thrum-cli";
    assert!(said.contains(install), "{said}");
    let said = lock("");
    assert!(
        said.contains("--path <checkout>/crates/thrum-cli"),
        "{said}"
    );
    // A new game beside it is of the newest version all the same, which is the one here for a Cargo that finds none.
    release.write("game/new", "echo \"made $1\"\n");
    let mut made = Command::new(release.0.join("thrum"));
    made.args(["new", "starboard"])
        .current_dir(release.0.join("game"))
        .env("THRUM_HOME", release.0.join("home"))
        .env("PATH", cargo(&release, "exit 1"));
    let said = String::from_utf8(run(&mut made).stdout).expect("text");
    assert_eq!(said, "made starboard\n");
}

#[test]
fn a_game_that_no_version_was_chosen_for_asks_cargo() {
    if cfg!(windows) {
        return;
    }
    let release = Release::new("asks");
    // The crate as Cargo unpacks it, beside a game that has no lock file yet.
    for folder in ["crate/src", "game/src"] {
        fs::create_dir_all(release.0.join(folder)).expect("make a folder");
    }
    release.write("crate/src/lib.rs", "");
    release.write("game/src/lib.rs", "");
    release.write(
        "crate/Cargo.toml",
        "[package]\nname = \"thrum-engine\"\nversion = \"0.2.0\"\n",
    );
    let known = release.0.join("home/0.2.0");
    fs::rename(
        known.join("release.txt"),
        release.0.join("crate/release.txt"),
    )
    .expect("pack it");
    fs::remove_dir_all(known).expect("know nothing");
    fs::remove_file(release.0.join("game/Cargo.lock")).expect("choose nothing");
    release.write(
        "game/Cargo.toml",
        "[package]\nname = \"game\"\n\n[workspace]\n\n[dependencies]\nthrum-engine = { path = \"../crate\" }\n",
    );
    let said = String::from_utf8(run(&mut release.thrum()).stdout).expect("text");
    assert!(said.contains("check --strict"), "{said}");
    let from = fs::read_to_string(release.0.join("home/0.2.0/crate.txt")).expect("where it is");
    let package = from
        .lines()
        .find_map(|line| line.strip_prefix("package "))
        .expect("a folder");
    assert!(Path::new(package).join("release.txt").is_file(), "{from}");
}

/// A Cargo that writes down what it is asked and then does as the lines say.
fn cargo(release: &Release, lines: &str) -> String {
    fs::create_dir_all(release.0.join("bin")).expect("make a folder");
    let script = format!("#!/bin/sh\necho \"$*\" >> ../asked.txt\n{lines}\n");
    release.write("bin/cargo", &script);
    let mut mode = Command::new("chmod");
    run(mode.arg("+x").arg(release.0.join("bin/cargo")));
    format!("{}:/usr/bin:/bin", release.0.join("bin").display())
}

#[test]
fn a_game_whose_line_changed_starts_the_tool_of_that_version() {
    if cfg!(windows) {
        return;
    }
    let release = Release::new("moves");
    for folder in ["home/0.2.0/tool", "home/0.3.0/tool", "crate"] {
        fs::create_dir_all(release.0.join(folder)).expect("make a folder");
    }
    release.write("home/0.2.0/release.txt", "engine 0.2.0\n");
    release.write("crate/release.txt", "engine 0.3.0\n");
    for version in ["0.2.0", "0.3.0"] {
        let tool = release.0.join("home").join(version).join("tool/thrum");
        run(Command::new("ln").args(["-s", "/bin/sh"]).arg(tool));
    }
    let found = format!(
        "{{\"packages\":[{{\"name\":\"thrum-engine\",\"version\":\"0.3.0\",\"manifest_path\":\"{}/crate/Cargo.toml\"}}]}}",
        release.0.display()
    );
    release.write("found.json", &found);
    let path = cargo(&release, "[ \"$1\" = --version ] || cat ../found.json");
    // The tool says what it was told of the version before.
    let told = |line: &str| {
        let manifest = format!("[package]\nname = \"game\"\n\n[dependencies]\n{line}\n");
        release.write("game/Cargo.toml", &manifest);
        release.write("asked.txt", "");
        let mut thrum = release.thrum();
        thrum.env("PATH", &path).env("SAYS_BEFORE", "1");
        let out = run(&mut thrum).stdout;
        let asked = fs::read_to_string(release.0.join("asked.txt")).expect("what was asked");
        let out = String::from_utf8(out).expect("text");
        (
            out.trim().rsplit(' ').next().unwrap_or_default().to_owned(),
            !asked.is_empty(),
        )
    };
    let same = ("before=".to_owned(), false);
    let moved = ("before=0.2.0".to_owned(), true);
    assert_eq!(told("thrum-engine = \"=0.2.0\""), same);
    assert_eq!(told("thrum-engine = \"=0.3.0\""), moved);
    assert_eq!(
        told("thrum-engine = { version = \"=0.3.0\", features = [] }"),
        moved
    );
    // A line that allows several versions leaves the choice to the lock file.
    assert_eq!(told("thrum-engine = \"0.2\""), same);
}

#[test]
fn cargo_is_asked_for_what_is_here_before_the_network() {
    if cfg!(windows) {
        return;
    }
    let release = Release::new("offline");
    fs::remove_dir_all(release.0.join("home/0.2.0")).expect("know nothing");
    // A Cargo that has nothing here and finds nothing outside.
    let path = cargo(&release, "exit 1");
    let said = release
        .thrum()
        .env("PATH", path)
        .output()
        .expect("start thrum");
    assert!(!said.status.success());
    let said = String::from_utf8(said.stderr).expect("text");
    assert!(
        said.contains("Cargo did not say which engine to use"),
        "{said}"
    );
    let asked = fs::read_to_string(release.0.join("asked.txt")).expect("what Cargo was asked");
    assert_eq!(
        asked,
        "--version\nmetadata --format-version 1 --offline\nmetadata --format-version 1\n"
    );
}
