# Building and releases

Tsumugi is developed primarily on Linux. `README.md` lists desktop libraries
and runtime helpers. Install rustup, which reads the pinned Rust toolchain
from `rust-toolchain.toml`, and Node.js, Python 3, Perl and Ghostscript
alongside those libraries. The bundled Neovim is pinned in the repository and
fetched by the tests.

On macOS, install the Xcode Command Line Tools (`xcode-select --install`) and
Rust before building. The system webview replaces Linux's GTK/WebKitGTK
libraries, and PDF rendering uses PDFKit rather than Ghostscript. Install
Node.js and cargo-about as well to run the complete quality gate.

The project's tasks are a Rust program in the workspace: `cargo xtask` lists
them.

For a focused, isolated test run, pass Cargo test arguments, for example
`cargo xtask test -p tsumugi-core` or `cargo xtask test -p tsumugi-host --lib NAME`.
These use `TSUMUGI_NVIM` when set, otherwise the bundled Neovim if present,
then `nvim` on `PATH`.

Use `cargo xtask test` when testing inside a running Tsumugi session. It sets
temporary XDG directories and removes inherited Tsumugi variables that point
to the running hosts and their delegation state.

Verify each change with checks appropriate to its scope. Run `cargo xtask ci`
for cross-cutting changes and before a release; it runs formatting, Clippy,
release checks, workspace tests with the pinned Neovim, and the headless build
on the current platform. On macOS it also checks the generated licenses.
Pushes and pull requests do not run CI; run the gate on each relevant platform
when the change needs that coverage. For Android or mobile changes, also run
`./gradlew testDebugUnitTest assembleDebug` in `android/`. Android builds also
require Go 1.27.4 or later on `PATH` for the pinned Tailcat bridge, alongside
the Android SDK, NDK, Java 21, Rust Android targets and `cargo-ndk`. For a Neovim pin
update, run the gate with the new pin. The release workflow builds packages.

The gate builds the version without the desktop runtime in its
own target directory, so `target/debug/tsumugi` stays the desktop build.
`cargo xtask run` runs it.

Cargo keeps every build it made of a crate. Tests and the full gate end with a
sweep, even when a check fails, keeping the newest builds of each and taking
the rest away. Their builds disable incremental compilation unless
`CARGO_INCREMENTAL` is set. Run `cargo xtask sweep` separately when needed.

## Chromium for the Linux browser

`crates/cef` holds the program that draws the browser's pages in Chromium. It
links CEF, so it is built only with the crate's `runtime` feature, which no
other build and no check turns on. `cargo xtask cef` fetches the CEF release
that `cef-dll-sys` names, builds the program in `target/cef` and puts it beside
`libcef.so`, where the window finds the two. Set `CEF_PATH` to keep a copy
apart from the installed one, for the build and the window alike.

After a change to it, run its checks with the feature, and the tests of the
window against it on an X11 display with `xdotool` installed. Each of those
runs in a process of its own, since GTK stays on the thread it started on:

```sh
export CEF_PATH=$PWD/target/cef-runtime
cargo clippy -p tsumugi-cef --features runtime --all-targets --target-dir target/cef -- -D warnings
cargo xtask cef
cargo xtask test -p tsumugi-cef --features runtime --target-dir target/cef
window="cargo xtask test -p tsumugi-window --lib"
for test in $($window chromium_native -- --ignored --list | sed -n 's/: test$//p'); do
  $window "$test" -- --ignored --exact
done
```

## Packaging

`cargo xtask bundle-linux VERSION` builds a Linux archive with its installer, desktop
icon, full license notices and a source-code reference. Build on the oldest
Linux distribution you intend to support: the executable links system GTK,
WebKitGTK and other libraries and is not a universal static binary.

On macOS, `cargo xtask build-macos` builds `target/macos/Tsumugi.app` and verifies its
signature, executable startup and bundled Neovim runtime with isolated user
state. `cargo xtask bundle VERSION` also writes the disk image. Build with
rustup's toolchain for distribution, not inside a Nix shell: the image rejects
executables linked to `/nix/store`.
Both Apple Silicon and Intel packages are built natively for releases, with distinct
architecture names; the app is not a universal binary. Windows remains a
source build.

Default bundles are signed ad hoc and are not notarized. A maintainer can
provide their own signing identity through `TSUMUGI_SIGN_IDENTITY`; the bundle
workflow's `sign` input imports the identity from its release environment.
No signing account is required for a local build. macOS may ask users to allow
an unnotarized app in Privacy & Security.

A published GitHub Release builds artifacts in this repository, attaches their
checksums and includes a source archive with vendored Cargo dependencies.
The release version is stamped from the release tag; no external Homebrew tap,
upstream signing account or private build cache is required.

## Rebuilding and relinking

The application is MIT licensed; dependency licenses are listed separately.
To rebuild with a modified LGPL `nvim-rs`, unpack the matching source archive,
modify its vendored source and run `cargo build --release --locked -p tsumugi`.
The included `.cargo/config.toml` selects the vendored crates. The complete
application source, lockfile and build scripts are included so a modified
library can be relinked into the application. System libraries and the Rust
toolchain are prerequisites listed above. A modified macOS app can be signed
ad hoc using the normal bundle script.

## Repository identity

Application commands, internal packages and advanced environment variables use
`tsumugi`, `tsumugi-*` and `TSUMUGI_*`. Old pre-release terminal tags can still
be read so existing local terminal resources remain discoverable. Current
writes use the Tsumugi namespace. Source attribution lives in
`ACKNOWLEDGEMENTS.md` and the original notices remain in `LICENSE`.
