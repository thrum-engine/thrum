# Sourced by dev after toolchain selection. Keep the arguments intact for Cargo and its subcommands.
thrum_run_cargo() {
  unset CARGO_INCREMENTAL
  # Cargo compiles a crate again for each set of features that the packages it is given ask for. A command that
  # names packages is given this one too, as `./dev quick` is, so both use the same builds
  # (tools/dev-features/Cargo.toml). One that says how to build, such as with --release, gets what it says.
  words=1
  shape=(-p dev-features --features dev-features/lines)
  named=
  case "${1:-}" in
    build|b|check|c|clippy|test|t) ;;
    nextest) words=2 ;;
    *) shape=() ;;
  esac
  for word in "$@"; do
    case "$word" in
      --) break ;;
      -p*|--package|--package=*) named=1 ;;
      -r|--release|--target|--target=*|--manifest-path*|--no-default-features|--all-features|--workspace|--all|\
      --cargo-profile*) shape=() ;;
      --profile|--profile=*) if [[ $words == 1 ]]; then shape=(); fi ;;
    esac
  done
  if [[ -n "$named" && ${#shape[@]} -gt 0 && $# -ge $words ]]; then
    set -- "${@:1:words}" "${shape[@]}" "${@:words+1}"
  fi
  # Cargo hands no --config to a command that is a program of its own, and that one's Cargo would build everything
  # a second time without incremental state. The variable reaches it, as it does under `./dev quick`. Nothing else
  # gets it: a game that `cargo run` starts would hand it to the engine's own build under THRUM_HOME.
  if [[ "${1:-}" == nextest ]]; then
    export CARGO_BUILD_INCREMENTAL=true
    exec cargo "$@"
  fi
  exec cargo --config build.incremental=true "$@"
}
