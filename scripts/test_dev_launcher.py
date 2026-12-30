"""Exercise the real developer launcher against isolated shell tools."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]


class DevLauncher(unittest.TestCase):
    @staticmethod
    def tool(tools, name, script):
        """Keep the real dev launcher. Its fake tools only need shell builtins."""
        (tools / name).symlink_to(Path(__file__).with_name("child_fixture_exec.sh").resolve())
        (tools / f"{name}.body").write_text("# source in child_fixture_exec.sh\n" + script + "\n")

    @unittest.skipUnless(shutil.which("bash"), "the Unix dev launcher requires Bash")
    def test_configured_wrapper_is_opt_in_and_explicit_wrapper_is_preserved(self):
        with tempfile.TemporaryDirectory(prefix="dev tools ") as directory:
            tools = Path(directory)
            self.tool(tools, "rustup", """
if [ "$1" = which ]; then
    echo "${0%/*}/rustc"
else
    echo "${RUSTC_WRAPPER-configured-wrapper}"
fi""")
            # The wrapper probe needs the launcher, but cleaning the checkout's
            # build folder is unrelated. Verify that request in a child too.
            # Both Cargo dispatch paths below still run the real Python script.
            self.tool(tools, "python", r'printf "%s\n" "$@" >&2')
            for supplied in [None, "", "/explicit/compiler-wrapper"]:
                with self.subTest(supplied=supplied):
                    environment = dict(os.environ, PATH=str(tools) + os.pathsep + os.environ["PATH"])
                    environment["THRUM_PYTHON"] = str(tools / "python")
                    environment.pop("RUSTC_WRAPPER", None)
                    if supplied is not None:
                        environment["RUSTC_WRAPPER"] = supplied
                    result = subprocess.run(
                        ["bash", str(ROOT / "dev"), "help"],
                        env=environment, text=True, capture_output=True, check=True,
                    )
                    self.assertEqual(result.stdout, (supplied or "") + "\n")
                    self.assertEqual(result.stderr, "scripts/build_folder.py\n")

    @unittest.skipUnless(shutil.which("bash"), "the Unix dev launcher requires Bash")
    def test_a_cargo_command_about_packages_has_the_features_of_the_quick_check(self):
        shape = ["-p", "dev-features", "--features", "dev-features/lines"]
        with tempfile.TemporaryDirectory(prefix="dev tools ") as directory:
            tools = Path(directory)
            self.tool(tools, "rustup", 'echo "${0%/*}/rustc"')
            self.tool(tools, "cargo", r"""printf '%s\000' "${CARGO_BUILD_INCREMENTAL-unset}" "$@" """)
            environment = dict(os.environ, PATH=str(tools) + os.pathsep + os.environ["PATH"])
            environment.pop("CARGO_BUILD_INCREMENTAL", None)

            # Exercise the launcher's argument selection in one Bash process. Each invocation
            # still execs a fresh Cargo child to check which environment settings reach it.
            cases = {}
            for before, after in (("test", "-p a --test it -- --release"), ("nextest run", "--profile x --package=a"),
                                  ("clippy", "-pa --all-targets -- -D warnings"), ("build", "--package a")):
                cases[f"{before} {after}"] = before.split() + shape + after.split()
            for own in ("test", "test --test it -- -p", "build -p a --release", "build -p a --profile game-dev",
                        "nextest run -p a --cargo-profile long-tests", "test -p a --no-default-features",
                        "clippy -p a --target wasm32-unknown-unknown", "run -p a -- -p b", "fetch --locked"):
                cases[own] = own.split()

            runner = """
                set -euo pipefail
                source "$0"
                for command in "$@"; do
                    read -ra words <<< "$command"
                    (thrum_run_cargo "${words[@]}")
                    echo
                done
            """
            script = Path(__file__).with_name("dev_cargo.sh").resolve()
            ran = subprocess.run(["bash", "-c", runner, str(script), *cases],
                                 env=environment, text=True, capture_output=True, check=True)
            for (command, expected), line in zip(cases.items(), ran.stdout.splitlines(), strict=True):
                with self.subTest(command=command):
                    # Both dispatch paths must give the same result through the real launcher.
                    if command in ("test -p a --test it -- --release", "nextest run --profile x --package=a"):
                        launched = subprocess.run(["bash", str(ROOT / "dev"), "cargo", *command.split()],
                                                  env=environment, text=True, capture_output=True, check=True)
                        self.assertEqual(launched.stdout, line)
                    variable, *arguments, end = line.split("\0")
                    self.assertEqual(end, "")
                    if command.startswith("nextest"):
                        self.assertEqual(variable, "true")
                    else:
                        self.assertEqual((arguments[:2], variable), (["--config", "build.incremental=true"], "unset"))
                        arguments = arguments[2:]
                    self.assertEqual(arguments, expected)


if __name__ == "__main__":
    unittest.main()
