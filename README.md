<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/tsumugi-logo-horizontal-light.svg">
    <img src="assets/logo/tsumugi-logo-horizontal.svg" alt="Tsumugi" width="360">
  </picture>
</p>

<p align="center">Coding agents, terminals and your Neovim. One place to weave the work together.</p>

Tsumugi（つむぎ）is a cross-platform desktop workspace for people who work with
coding agents and live in Vim. Keep agents beside your files and shells,
write prompts in a real Neovim, and move between them with familiar keys.

This is an independent hobby project. Expect changes, rough edges and
limited platform coverage; issues and small, focused contributions are welcome.

[Japanese guide](docs/guide.ja.md) · [Key bindings (日本語)](docs/keybindings.ja.md) · [Concept](docs/concept.md) ·
[Specifications](docs/spec/README.md) · [Building and releases](docs/building.md)

## Work in your own tools

- Run Claude Code, Codex, Pi, OpenCode, Cursor CLI, Antigravity and other command-line agents in their own terminal interfaces.
- Write prompts in embedded Neovim and edit files with your normal Neovim setup.
- Keep projects, worktrees, sessions and shells together, with tabs and splits.
- Read changes, conversation history and session activity beside the work.
- Keep Tree and Agents together in the sidebar, with more room for the section in focus.
- Queue local issues from a `+` menu for the default agent to work through.
- Schedule recurring requests (hourly, daily, weekdays, weekly) that the work host queues as local issues, from the same sheet or `tsumugi schedule`.
- Close a window and return to the sessions still running in the background.
- Use an integrated Linux header, system clipboard, notifications and display scaling.

You install and authenticate the agents you want to use. Tsumugi does not
provide model access or replace their account settings.

## Run on Linux

Install Rust (the repository pins its toolchain), Neovim, Git and at least one
supported agent. Pi and OpenCode integrations require their supported current
CLI versions; OpenCode requires 2.1 or later.

```sh
# Debian / Ubuntu
sudo apt install build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev \
  libsoup-3.0-dev libssl-dev libxdo-dev wl-clipboard xclip xdg-utils \
  libnotify-bin ghostscript

# Arch Linux
sudo pacman -S --needed base-devel pkgconf gtk3 webkit2gtk-4.1 libsoup3 \
  openssl xdotool wl-clipboard xclip xdg-utils libnotify ghostscript

cargo run --locked -p tsumugi
```

Choose a directory with `Ctrl+Shift+p`, select an agent profile, write a prompt
and press `Ctrl+Enter`. `F1` shows the keys. Settings → Agents manages profiles;
Settings → Programs chooses your shell and file editor.

On Linux, Settings → Console → Terminal display can use VTE inside the focused
terminal tab. Install GTK3 VTE (`vte3` on Arch Linux or `libvte-2.91-0` on
Debian/Ubuntu) before starting Tsumugi. Without it the built-in display remains
available.

The same setting can use kitty itself on Linux. Install `kitty` and start
Tsumugi with `GDK_BACKEND=x11` (XWayland works on a Wayland desktop). kitty
draws agent session consoles and terminal tabs using its own font configuration;
Tsumugi keeps running programs, history and input routing. Native Wayland windows use the built-in display
when kitty is selected.

Tsumugi's browser draws pages with WebKitGTK. For sites that need Chromium,
install the Chromium Embedded Framework for it. It takes about 400 MB, and some
4 GB while it installs, and needs a window open through X11 (`GDK_BACKEND=x11`,
XWayland included):

```sh
cargo xtask cef
```

It is fetched into `~/.local/share/cef`, or the folder `CEF_PATH` names, and
used from the next start. Run it again after updating Tsumugi, which also brings
Chromium's security fixes. To browse with WebKitGTK all the same, choose it as
the browser engine in Settings › Window. Chromium's sandbox needs unprivileged
user namespaces. Where the distribution restricts them, as Ubuntu does, make the
`chrome-sandbox` in that folder owned by root with mode 4755; without a sandbox
Chromium does not start and WebKitGTK is used.

Configuration and state use the `tsumugi` directory beneath the corresponding
XDG roots. Advanced controls use `TSUMUGI_*`. `--instance playground` separates
workspace state while preserving your shell and editor environment.

## Install

```sh
cargo build --release --locked -p tsumugi
assets/linux/install.sh
```

The installer places the app, desktop launcher, icon and license notices under
`~/.local`. It also accepts `--prefix PATH` and `--binary PATH` and requires
Python 3. Background services for paired clients are enabled separately with
`tsumugi remote enable`.

## Run on macOS

Apple Silicon and Intel Macs have separate disk images in
[GitHub Releases](https://github.com/aikawa9376/tsumugi/releases): choose
`aarch64` for Apple Silicon or `x86_64` for Intel, open the image and drag
Tsumugi to Applications. The app carries Neovim; install and authenticate the
agents you want to use separately.

For a source build, install the Xcode Command Line Tools, Rust, Neovim and Git,
then run the same `cargo run --locked -p tsumugi` command as on Linux. macOS
uses its system webview and does not need GTK or WebKitGTK. With the
[development tools](docs/building.md) installed, build a standalone app with:

```sh
cargo xtask build-macos
open target/macos/Tsumugi.app
```

Move the built app to `/Applications` to keep it. Builds without a signing
identity use ad hoc signing and are not notarized; macOS may require you to allow
the app in System Settings → Privacy & Security before opening it. macOS keeps
the native menu bar and window controls; `F1` shows the active keys.

## Platform coverage

Linux remains the primary development environment. The quality gate can run
on Linux, macOS, and Windows. The release workflow
packages Linux archives and both Mac disk images; Windows remains a source
build. Desktop interaction, input methods and permissions still need testing
on the actual OS. Agent availability, authentication and remote machines
require their own setup.

An Android app in `android/` pairs with a work machine's gateway and shows
the sessions that wait on you, sending a short reply to one whose turn ended
([spec](docs/spec/android.md)). Building its APK with Gradle
(`./gradlew assembleDebug` in `android/`) requires Java 21, the Android SDK and
NDK, Rust Android targets, `cargo-ndk`, and Go 1.27.4 or later for the bundled
Tailcat bridge.

## Development

```sh
cargo xtask run
cargo xtask test -p tsumugi-core
cargo xtask ci
```

The [build guide](docs/building.md) lists the tools and release process.
`cargo xtask ci` checks formatting, Clippy, workspace tests with the pinned
Neovim and the build without the desktop runtime; `cargo xtask` lists the
other tasks. Pushes and pull requests do not run automated CI. Keep contributions small and include a
regression test for behavior changes.

## License and credits

Tsumugi is distributed under the [MIT license](LICENSE). Its implementation
includes open source code and assets with their own notices; see
[acknowledgements and provenance](ACKNOWLEDGEMENTS.md) and
[third-party licenses](THIRD-PARTY-LICENSES.txt). Those notices accompany
packaged distributions.
