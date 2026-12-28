//! The project's tasks, run as `cargo xtask <task>`: the quality gate, the
//! tests in isolation, the references and the bundles. Developing Tsumugi
//! needs only rustup and the platform's packages; a task runs Cargo, the
//! scripts under `assets/` and the platform's own tools.

use std::ffi::{OsStr, OsString};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

/// A task, as `cargo xtask` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Task {
    Ci,
    Fmt,
    FmtCheck,
    Lint,
    Test,
    TestNeovim,
    TestHeadless,
    References,
    StampCheck,
    Licenses,
    LicensesCheck,
    NoticesTest,
    BundleTest,
    Run,
    BuildMacos,
    InstallMacos,
    Bundle,
    MacosMakeIdentity,
    MacosImportIdentity,
    InstallLinux,
    BundleLinux,
    Cef,
    SourceArchive,
    Sweep,
}

impl Task {
    const ALL: &[Task] = &[
        Task::Ci,
        Task::Fmt,
        Task::FmtCheck,
        Task::Lint,
        Task::Test,
        Task::TestNeovim,
        Task::TestHeadless,
        Task::References,
        Task::StampCheck,
        Task::Licenses,
        Task::LicensesCheck,
        Task::NoticesTest,
        Task::BundleTest,
        Task::Run,
        Task::BuildMacos,
        Task::InstallMacos,
        Task::Bundle,
        Task::MacosMakeIdentity,
        Task::MacosImportIdentity,
        Task::InstallLinux,
        Task::BundleLinux,
        Task::Cef,
        Task::SourceArchive,
        Task::Sweep,
    ];

    fn name(self) -> &'static str {
        match self {
            Task::Ci => "ci",
            Task::Fmt => "fmt",
            Task::FmtCheck => "fmt-check",
            Task::Lint => "lint",
            Task::Test => "test",
            Task::TestNeovim => "test-neovim",
            Task::TestHeadless => "test-headless",
            Task::References => "references",
            Task::StampCheck => "stamp-check",
            Task::Licenses => "licenses",
            Task::LicensesCheck => "licenses-check",
            Task::NoticesTest => "notices-test",
            Task::BundleTest => "bundle-test",
            Task::Run => "run",
            Task::BuildMacos => "build-macos",
            Task::InstallMacos => "install-macos",
            Task::Bundle => "bundle",
            Task::MacosMakeIdentity => "macos-make-identity",
            Task::MacosImportIdentity => "macos-import-identity",
            Task::InstallLinux => "install-linux",
            Task::BundleLinux => "bundle-linux",
            Task::Cef => "cef",
            Task::SourceArchive => "source-archive",
            Task::Sweep => "sweep",
        }
    }

    fn named(name: &str) -> Option<Task> {
        Task::ALL.iter().copied().find(|t| t.name() == name)
    }

    /// What it does, and what it takes, as `cargo xtask` lists it.
    fn about(self) -> &'static str {
        match self {
            Task::Ci => "the full platform quality gate, with the Neovim the app carries",
            Task::Fmt => "format every source",
            Task::FmtCheck => "check formatting without changing files",
            Task::Lint => "lint with every warning as an error",
            Task::Test => {
                "[cargo test args] run the tests, in the Neovim TSUMUGI_NVIM names when it is set"
            }
            Task::TestNeovim => {
                "[nvim] run the tests in the Neovim at nvim, the one the app carries by default"
            }
            Task::TestHeadless => {
                "check the executable for a work machine, with no desktop runtime linked"
            }
            Task::References => "write the references in docs/spec/reference/ from the code",
            Task::StampCheck => {
                "fail when the release could not stamp its version over the placeholder"
            }
            Task::Licenses => "write THIRD-PARTY-LICENSES.txt from Cargo.lock",
            Task::LicensesCheck => "fail when THIRD-PARTY-LICENSES.txt is stale (checked on macOS)",
            Task::NoticesTest => "test the normalization of the licence notices",
            Task::BundleTest => {
                "test that app startup verification rejects broken bundled programs"
            }
            Task::Run => "[args] run Tsumugi with every desktop feature enabled",
            Task::BuildMacos => "build target/macos/Tsumugi.app (macOS)",
            Task::InstallMacos => "put the app build-macos makes in /Applications (macOS)",
            Task::Bundle => {
                "[version] build Tsumugi.app for release and its disk image in dist/ (macOS)"
            }
            Task::MacosMakeIdentity => {
                "<folder> make a new signing identity, \"Tsumugi Release\" (macOS)"
            }
            Task::MacosImportIdentity => "import MACOS_SIGNING_P12 into the login keychain (macOS)",
            Task::InstallLinux => {
                "build Tsumugi and install its desktop launcher for this user (Linux)"
            }
            Task::BundleLinux => {
                "[version] build a Linux archive with its installer and notices (Linux)"
            }
            Task::Cef => {
                "install CEF in CEF_PATH, or in the user's data folder, with the program that draws the browser's pages in it (Linux)"
            }
            Task::SourceArchive => {
                "[version] package the source and vendored dependencies of a release"
            }
            Task::Sweep => "take away the stale builds Cargo left in the target directory",
        }
    }
}

/// The platform a gate is run on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Os {
    Linux,
    Macos,
    Windows,
}

impl Os {
    fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Macos
        } else {
            Os::Linux
        }
    }
}

/// What the gate runs on `os`, in order. With `full`, Unix also builds and
/// tests the separate headless target in `target/headless`.
fn gate(os: Os, full: bool) -> Vec<Task> {
    use Task::*;
    let mut tasks = match os {
        Os::Windows => vec![FmtCheck, Lint, StampCheck, TestNeovim],
        // The licences are checked where the app that ships them is built.
        Os::Macos => vec![
            FmtCheck,
            Lint,
            StampCheck,
            NoticesTest,
            BundleTest,
            LicensesCheck,
            TestNeovim,
        ],
        Os::Linux => vec![
            FmtCheck,
            Lint,
            StampCheck,
            NoticesTest,
            BundleTest,
            TestNeovim,
        ],
    };
    if full && os != Os::Windows {
        tasks.push(TestHeadless);
    }
    tasks
}

/// The variables the tests run with, beside those they inherit: `Some` sets
/// one, `None` removes it. What Tsumugi or an editor running this set would
/// steer the tests by is removed, but for the Neovim they are asked to run in
/// and whether they may listen on the local network; the shell's and the XDG
/// directories are the run's own, under `root`.
fn test_env<'a>(
    names: impl Iterator<Item = &'a OsStr>,
    root: &Path,
) -> Vec<(OsString, Option<PathBuf>)> {
    let kept = ["TSUMUGI_NVIM", "TSUMUGI_TEST_LAN"];
    let editor = ["CODEX_THREAD_ID", "VIM", "VIMRUNTIME"];
    let mut env: Vec<(OsString, Option<PathBuf>)> = names
        .filter(|name| {
            let name = name.to_string_lossy();
            (name.starts_with("TSUMUGI_") && !kept.contains(&&*name)) || editor.contains(&&*name)
        })
        .map(|name| (name.to_owned(), None))
        .collect();
    for (name, dir) in [
        ("ZDOTDIR", "zsh"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
    ] {
        env.push((name.into(), Some(root.join(dir))));
    }
    env
}

/// Cargo's target directory, as `CARGO_TARGET_DIR` sets it: empty is unset.
fn target_dir(configured: Option<&OsStr>) -> PathBuf {
    configured
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| PathBuf::from("target"), PathBuf::from)
}

/// Where the headless executable is built: apart from the desktop one, which
/// a build without its features would otherwise replace.
fn headless_target(configured: Option<&OsStr>) -> PathBuf {
    target_dir(configured).join("headless")
}

/// How many builds of each kind of unit, and incremental caches of each
/// crate, a sweep keeps: enough for the builds the tasks and an editor make
/// of one unit side by side, a check and a build, with and without the
/// desktop's features.
const SWEEP_KEEP: usize = 4;

/// What the gate's Cargo is given as `CARGO_INCREMENTAL`, beside the
/// `configured` one: CI builds disable incremental compilation to save disk,
/// while local development keeps Cargo's incremental cache unless told
/// otherwise.
fn incremental(configured: Option<&OsStr>, ci: bool) -> Option<OsString> {
    match configured {
        Some(set) if !set.is_empty() => None,
        _ if ci => Some("0".into()),
        _ => None,
    }
}

/// Whether `program` is found on `path` as an executable file.
fn on_path(program: &str, path: Option<&OsStr>) -> bool {
    let Some(path) = path else {
        return false;
    };
    std::env::split_paths(path).any(|dir| {
        let candidate = dir.join(program);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            candidate
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        }
        #[cfg(not(unix))]
        {
            candidate.is_file() || (cfg!(windows) && dir.join(format!("{program}.exe")).is_file())
        }
    })
}

/// Whether `args` can run through `cargo nextest run`.
fn nextest_compatible(args: &[String]) -> bool {
    !args
        .iter()
        .any(|arg| arg == "--doc" || arg.starts_with("--test-threads"))
}

/// Cargo with the incremental cache the gate's builds keep.
fn gate_cargo() -> Command {
    let mut command = cargo();
    let ci = std::env::var_os("CI").is_some_and(|v| !v.is_empty());
    if let Some(value) = incremental(std::env::var_os("CARGO_INCREMENTAL").as_deref(), ci) {
        command.env("CARGO_INCREMENTAL", value);
    }
    command
}

/// The hash Cargo gave the unit an entry of `deps/`, `build/`, `examples/` or
/// `.fingerprint/` belongs to: sixteen hex digits after the last dash.
fn unit_hash(entry: &str) -> Option<&str> {
    let stem = entry.split('.').next()?;
    let (_, hash) = stem.rsplit_once('-')?;
    (hash.len() == 16 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .then_some(hash)
}

/// A unit Cargo built, as its fingerprint names it.
#[derive(Debug)]
struct Unit {
    package: String,
    /// What was built of the package: `lib-…`, `test-lib-…`,
    /// `run-build-script-…`, as the fingerprint's own file is named.
    kind: String,
    hash: String,
    built: SystemTime,
}

/// The unit the fingerprint directory `dir` holding `files` stands for.
fn unit_of<'a>(dir: &str, files: impl Iterator<Item = &'a str>, built: SystemTime) -> Option<Unit> {
    let hash = unit_hash(dir)?;
    let package = &dir[..dir.len() - hash.len() - 1];
    let kind = files
        .filter(|f| !f.contains('.') && !f.starts_with("dep-") && !f.starts_with("output-"))
        .min()?;
    Some(Unit {
        package: package.into(),
        kind: kind.into(),
        hash: hash.into(),
        built,
    })
}

/// The hashes of the units older than the `keep` newest of their kind.
fn stale_units(units: &[Unit], keep: usize) -> Vec<&str> {
    let mut kinds: std::collections::BTreeMap<(&str, &str), Vec<&Unit>> = Default::default();
    for unit in units {
        kinds
            .entry((&unit.package, &unit.kind))
            .or_default()
            .push(unit);
    }
    kinds
        .into_values()
        .flat_map(|mut builds| {
            builds.sort_by_key(|u| std::cmp::Reverse(u.built));
            builds.into_iter().skip(keep).map(|u| u.hash.as_str())
        })
        .collect()
}

/// The incremental caches older than the `keep` newest of their crate: their
/// names are the crate's and a hash of rustc's own, past the last dash.
fn stale_caches(caches: &[(String, SystemTime)], keep: usize) -> Vec<&str> {
    let mut crates: std::collections::BTreeMap<&str, Vec<&(String, SystemTime)>> =
        Default::default();
    for cache in caches {
        if let Some((name, _)) = cache.0.rsplit_once('-') {
            crates.entry(name).or_default().push(cache);
        }
    }
    crates
        .into_values()
        .flat_map(|mut caches| {
            caches.sort_by_key(|c| std::cmp::Reverse(c.1));
            caches.into_iter().skip(keep).map(|c| c.0.as_str())
        })
        .collect()
}

/// When `path` or, for a directory, the newest file in it was last written.
fn written(path: &Path) -> SystemTime {
    let own = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .unwrap_or(UNIX_EPOCH);
    std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.metadata().ok()?.modified().ok())
        .fold(own, SystemTime::max)
}

fn names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

fn remove(path: &Path) -> std::io::Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// Takes away from the profile directory `profile` the artifacts of the units
/// older than the `keep` newest of their kind, those no fingerprint owns any
/// more, and the old incremental caches. Cargo keeps every build it made of a
/// unit, one per hash, and the hash changes with the features, the flags and
/// the dependencies a build has; nothing else ever takes them away.
fn sweep_profile(profile: &Path, keep: usize) -> std::io::Result<usize> {
    let fingerprints = profile.join(".fingerprint");
    let units: Vec<Unit> = names(&fingerprints)
        .iter()
        .filter_map(|dir| {
            let path = fingerprints.join(dir);
            let files = names(&path);
            unit_of(dir, files.iter().map(String::as_str), written(&path))
        })
        .collect();
    let stale: std::collections::HashSet<&str> = stale_units(&units, keep).into_iter().collect();
    let kept: std::collections::HashSet<&str> = units
        .iter()
        .map(|u| u.hash.as_str())
        .filter(|h| !stale.contains(h))
        .collect();
    let mut removed = 0;
    for dir in [".fingerprint", "deps", "build", "examples"] {
        let dir = profile.join(dir);
        for entry in names(&dir) {
            if unit_hash(&entry).is_some_and(|h| !kept.contains(h)) {
                remove(&dir.join(&entry))?;
                removed += 1;
            }
        }
    }
    let incremental = profile.join("incremental");
    let caches: Vec<(String, SystemTime)> = names(&incremental)
        .into_iter()
        .map(|name| {
            let at = written(&incremental.join(&name));
            (name, at)
        })
        .collect();
    for cache in stale_caches(&caches, keep) {
        remove(&incremental.join(cache))?;
        removed += 1;
    }
    Ok(removed)
}

/// The profile directories under the target directory `target`: those that
/// hold Cargo's fingerprints, up to a target triple and a target directory of
/// the tasks' own deep.
fn profiles(target: &Path) -> Vec<PathBuf> {
    fn find(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
        if dir.join(".fingerprint").is_dir() {
            found.push(dir.to_path_buf());
            return;
        }
        if depth == 0 {
            return;
        }
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                find(&entry.path(), depth - 1, found);
            }
        }
    }
    let mut found = Vec::new();
    find(target, 3, &mut found);
    found
}

/// Sweeps every profile under the target directory.
fn sweep() -> Result<(), String> {
    let target = target_dir(std::env::var_os("CARGO_TARGET_DIR").as_deref());
    for profile in profiles(&target) {
        let removed = sweep_profile(&profile, SWEEP_KEEP)
            .map_err(|e| format!("{}: {e}", profile.display()))?;
        eprintln!("swept {removed} stale artifacts from {}", profile.display());
    }
    Ok(())
}

/// A directory of this run's own, taken away when it is dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Result<Scratch, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("tsumugi-{label}.{}.{nanos}", std::process::id()));
        std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The Cargo that runs this task, so its tasks build with the same one.
/// Uses `sccache` automatically when installed and `RUSTC_WRAPPER` is unset.
fn cargo() -> Command {
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    if std::env::var_os("RUSTC_WRAPPER").is_none_or(|v| v.is_empty())
        && on_path("sccache", std::env::var_os("PATH").as_deref())
    {
        command.env("RUSTC_WRAPPER", "sccache");
    }
    command
}

/// A script under `assets/`, run by bash, which Git Bash gives Windows too.
fn script(path: &str) -> Command {
    let mut command = Command::new("bash");
    command.arg(path);
    command
}

fn run(command: &mut Command) -> Result<(), String> {
    eprintln!("+ {command:?}");
    let status = command
        .status()
        .map_err(|e| format!("{:?}: {e}", command.get_program()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{:?} failed: {status}", command.get_program()))
    }
}

/// What `command` writes on its standard output, which must succeed.
fn output(command: &mut Command) -> Result<String, String> {
    eprintln!("+ {command:?}");
    let out = command
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| format!("{:?}: {e}", command.get_program()))?;
    if !out.status.success() {
        return Err(format!(
            "{:?} failed: {}",
            command.get_program(),
            out.status
        ));
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

fn only_on(os: Os, task: Task) -> Result<(), String> {
    if Os::current() == os {
        Ok(())
    } else {
        Err(format!("{} runs on {os:?} only", task.name()))
    }
}

fn version(args: &[String]) -> &str {
    args.first().map_or("0.0.0-ci", String::as_str)
}

fn python_tests(dir: &str) -> Result<(), String> {
    run(Command::new("python3").args(["-m", "unittest", "discover", "-s", dir, "-p", "test_*.py"]))
}

fn test_args(args: &[String], use_nextest: bool) -> Vec<&str> {
    if !args.is_empty() {
        return args.iter().map(String::as_str).collect();
    }
    if use_nextest {
        vec!["--workspace", "--no-fail-fast"]
    } else {
        vec![
            "--workspace",
            "--lib",
            "--bins",
            "--tests",
            "--no-fail-fast",
        ]
    }
}

fn python() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

fn parallel_tests(cargo: &Command) -> Result<(), String> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let mut runner = Command::new(python());
    runner
        .args(["-X", "utf8", "crates/xtask/parallel.py"])
        .arg(cores.to_string())
        .arg(cargo.get_program())
        .args(cargo.get_args())
        .stdin(std::process::Stdio::piped());
    for (key, value) in cargo.get_envs() {
        match value {
            Some(value) => runner.env(key, value),
            None => runner.env_remove(key),
        };
    }
    eprintln!("+ {runner:?}");
    let mut child = runner.spawn().map_err(|e| format!("{}: {e}", python()))?;
    // Child::wait closes stdin unless we keep the pipe ourselves.
    let _lifetime = child.stdin.take();
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("workspace tests failed: {status}"))
    }
}

/// The tests, with `nvim` as the Neovim they run in when it is given.
fn test(args: &[String], nvim: Option<&Path>) -> Result<(), String> {
    let root = Scratch::new("tests")?;
    let mut command = gate_cargo();
    let use_nextest =
        nextest_compatible(args) && on_path("cargo-nextest", std::env::var_os("PATH").as_deref());
    if use_nextest {
        command.args(["nextest", "run"]);
    } else {
        command.arg("test");
    }
    command.args(test_args(args, use_nextest));
    let names: Vec<OsString> = std::env::vars_os().map(|(k, _)| k).collect();
    for (name, value) in test_env(names.iter().map(OsString::as_os_str), &root.0) {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    if let Some(nvim) = nvim {
        command.env("TSUMUGI_NVIM", nvim);
    }
    if args.is_empty() && !use_nextest {
        parallel_tests(&command)
    } else {
        run(&mut command)
    }
}

/// The Neovim the app carries, fetched and checked against its pin.
fn carried_neovim() -> Result<PathBuf, String> {
    let dir = output(&mut script("assets/neovim/fetch.sh"))?;
    let bin = Path::new(dir.trim()).join("bin");
    Ok(if cfg!(windows) {
        bin.join("nvim.exe")
    } else {
        bin.join("nvim")
    })
}

fn licenses_sorted() -> Result<String, String> {
    let scratch = Scratch::new("licenses")?;
    let generated = scratch.0.join("licenses.txt");
    run(cargo()
        // The package a release ships, so the tasks' own crate is not listed.
        .args(["about", "generate", "--locked"])
        .args([
            "--manifest-path",
            "crates/tsumugi/Cargo.toml",
            "about.hbs",
            "-o",
        ])
        .arg(&generated))?;
    output(
        Command::new("python3")
            .arg("assets/release/normalize_licenses.py")
            .arg(&generated),
    )
}

fn macos_app() -> PathBuf {
    target_dir(std::env::var_os("CARGO_TARGET_DIR").as_deref()).join("macos/Tsumugi.app")
}

fn build_macos() -> Result<(), String> {
    run(cargo().args(["build", "--release", "--locked", "-p", "tsumugi"]))?;
    run(&mut script("assets/macos/bundle.sh"))?;
    run(Command::new("python3")
        .arg("assets/macos/verify_bundle.py")
        .arg(macos_app()))
}

fn with_cleanup(
    work: impl FnOnce() -> Result<(), String>,
    cleanup: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let result = work();
    match (result, cleanup()) {
        (Ok(()), result) | (result, Ok(())) => result,
        (Err(work), Err(cleanup)) => Err(format!("{work}; {cleanup}")),
    }
}

fn perform(task: Task, args: &[String]) -> Result<(), String> {
    perform_inner(task, args, false)
}

fn perform_inner(task: Task, args: &[String], in_gate: bool) -> Result<(), String> {
    match task {
        Task::Ci => {
            let full = args.iter().any(|arg| arg == "--full")
                || std::env::var_os("CI").is_some_and(|v| !v.is_empty());
            with_cleanup(
                || {
                    for task in gate(Os::current(), full) {
                        eprintln!("== {}", task.name());
                        perform_inner(task, &[], true)?;
                    }
                    Ok(())
                },
                sweep,
            )
        }
        Task::Fmt => run(cargo().args(["fmt", "--all"])),
        Task::FmtCheck => run(cargo().args(["fmt", "--all", "--check"])),
        Task::Lint => run(gate_cargo().args([
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ])),
        Task::Test => with_cleanup(|| test(args, None), sweep),
        Task::TestNeovim => {
            let nvim = match args.first() {
                Some(nvim) => PathBuf::from(nvim),
                None => carried_neovim()?,
            };
            if in_gate {
                test(&[], Some(&nvim))
            } else {
                with_cleanup(|| test(&[], Some(&nvim)), sweep)
            }
        }
        Task::TestHeadless => {
            let target = headless_target(std::env::var_os("CARGO_TARGET_DIR").as_deref());
            run(gate_cargo()
                .env("CARGO_TARGET_DIR", &target)
                .args([
                    "clippy",
                    "-p",
                    "tsumugi",
                    "--all-targets",
                    "--no-default-features",
                ])
                .args(["--", "-D", "warnings"]))?;
            run(gate_cargo()
                .env("CARGO_TARGET_DIR", &target)
                .args(["test", "-p", "tsumugi", "--no-default-features"])
                .args(["--test", "headless"]))
        }
        Task::References => {
            run(cargo().args(["run", "-q", "-p", "tsumugi-core", "--example", "references"]))
        }
        Task::StampCheck => {
            let copy = Scratch::new("stamp")?;
            for file in ["Cargo.toml", "Cargo.lock"] {
                std::fs::copy(file, copy.0.join(file)).map_err(|e| format!("{file}: {e}"))?;
            }
            run(Command::new("perl")
                .args(["assets/release/stamp-version.pl", "0.0.0-ci"])
                .arg(&copy.0))
        }
        Task::Licenses => std::fs::write("THIRD-PARTY-LICENSES.txt", licenses_sorted()?)
            .map_err(|e| e.to_string()),
        Task::LicensesCheck => {
            // Checked where the release builds the app that ships them;
            // elsewhere cargo-about need not be installed.
            if Os::current() != Os::Macos {
                return Ok(());
            }
            let kept =
                std::fs::read_to_string("THIRD-PARTY-LICENSES.txt").map_err(|e| e.to_string())?;
            if kept == licenses_sorted()? {
                Ok(())
            } else {
                Err("THIRD-PARTY-LICENSES.txt is stale; run cargo xtask licenses".into())
            }
        }
        Task::NoticesTest => python_tests("assets/release"),
        Task::BundleTest => python_tests("assets/macos"),
        Task::Run => run(cargo()
            .args(["run", "--locked", "-p", "tsumugi", "--bin", "tsumugi", "--"])
            .args(args)),
        Task::BuildMacos => {
            only_on(Os::Macos, task)?;
            build_macos()
        }
        Task::InstallMacos => {
            only_on(Os::Macos, task)?;
            build_macos()?;
            eprint!("Replace /Applications/Tsumugi.app? [y/N] ");
            let _ = std::io::stderr().flush();
            let mut answer = String::new();
            std::io::stdin()
                .read_line(&mut answer)
                .map_err(|e| e.to_string())?;
            if !matches!(answer.trim(), "y" | "Y" | "yes") {
                return Err("left /Applications/Tsumugi.app as it was".into());
            }
            match std::fs::remove_dir_all("/Applications/Tsumugi.app") {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(e.to_string());
                }
                _ => {}
            }
            run(Command::new("cp")
                .arg("-R")
                .arg(macos_app())
                .arg("/Applications/"))
        }
        // Run outside any Nix shell, as the release does: a build made inside
        // one refers into /nix/store, which the disk image refuses.
        Task::Bundle => {
            only_on(Os::Macos, task)?;
            build_macos()?;
            run(script("assets/macos/dmg.sh").args([version(args), "dist"]))
        }
        Task::MacosMakeIdentity => {
            only_on(Os::Macos, task)?;
            let folder = args.first().ok_or("macos-make-identity takes a folder")?;
            run(script("assets/macos/make-identity.sh").arg(folder))
        }
        Task::MacosImportIdentity => {
            only_on(Os::Macos, task)?;
            run(&mut script("assets/macos/import-identity.sh"))
        }
        Task::InstallLinux => {
            only_on(Os::Linux, task)?;
            run(cargo().args([
                "build",
                "--release",
                "--locked",
                "-p",
                "tsumugi",
                "--bin",
                "tsumugi",
            ]))?;
            run(&mut script("assets/linux/install.sh"))
        }
        Task::BundleLinux => {
            only_on(Os::Linux, task)?;
            run(cargo().args(["build", "--release", "--locked", "-p", "tsumugi"]))?;
            run(script("assets/linux/bundle.sh").args([version(args), "dist"]))
        }
        Task::Cef => {
            only_on(Os::Linux, task)?;
            install_cef()
        }
        Task::SourceArchive => {
            run(script("assets/release/source.sh").args([version(args), "dist"]))
        }
        Task::Sweep => sweep(),
    }
}

/// The folder CEF is kept in, by version: what `CEF_PATH` names, else `cef` in
/// the user's data folder, where the window looks.
fn cef_folder(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let given = |name| var(name).filter(|value| !value.is_empty());
    given("CEF_PATH").map(PathBuf::from).or_else(|| {
        let data = given("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(Path::new(&given("HOME")?).join(".local/share")))?;
        Some(data.join("cef"))
    })
}

/// The CEF version `lock`, the text of Cargo.lock, has `cef-dll-sys` link.
fn cef_version(lock: &str) -> Option<&str> {
    let (_, package) = lock.split_once("name = \"cef-dll-sys\"\nversion = \"")?;
    let (version, _) = package.split_once('"')?;
    Some(version.split_once('+')?.1)
}

/// Have `cef-dll-sys` fetch CEF, and put the program linked to it beside it.
fn install_cef() -> Result<(), String> {
    let folder = cef_folder(|name| std::env::var_os(name)).ok_or("HOME is not set")?;
    let folder = std::path::absolute(folder).map_err(|e| e.to_string())?;
    // A target directory of its own: the build copies all of CEF into it.
    let target = Path::new("target/cef");
    run(cargo()
        .args(["build", "--release", "--locked", "-p", "tsumugi-cef"])
        .args(["--features", "runtime", "--target-dir"])
        .arg(target)
        .env("CEF_PATH", &folder))?;
    let lock = std::fs::read_to_string("Cargo.lock").map_err(|e| e.to_string())?;
    let version = folder.join(cef_version(&lock).ok_or("Cargo.lock names no CEF")?);
    let fetched = version.join(format!("cef_linux_{}", std::env::consts::ARCH));
    let cef = if fetched.is_dir() { fetched } else { folder };
    // Each is written beside the one it replaces, which can be running.
    let replace = |name: &str, write: &mut dyn FnMut(&Path) -> Result<(), String>| {
        let new = cef.join(format!(".{name}.new"));
        write(&new)?;
        std::fs::rename(&new, cef.join(name)).map_err(|e| e.to_string())
    };
    replace("tsumugi-cef", &mut |new| {
        std::fs::copy(target.join("release/tsumugi-cef"), new)
            .map(drop)
            .map_err(|e| e.to_string())
    })?;
    // It comes with more than a gigabyte of symbols.
    replace("libcef.so", &mut |new| {
        run(Command::new("strip")
            .args(["--strip-unneeded", "-o"])
            .arg(new)
            .arg(cef.join("libcef.so")))
    })?;
    let _ = std::fs::remove_file(target.join("release/libcef.so"));
    for name in names(&version) {
        if name.starts_with("cef_binary_") && name.ends_with(".tar.bz2") {
            remove(&version.join(name)).map_err(|e| e.to_string())?;
        }
    }
    println!("installed in {}", cef.display());
    Ok(())
}

fn list() {
    eprintln!("cargo xtask <task> [args]\n");
    for task in Task::ALL {
        eprintln!("  {:<22} {}", task.name(), task.about());
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(name) = args.next() else {
        list();
        return ExitCode::SUCCESS;
    };
    let Some(task) = Task::named(&name) else {
        eprintln!("no task {name:?}\n");
        list();
        return ExitCode::FAILURE;
    };
    // The tasks name their files from the workspace's root, wherever Cargo
    // was run in it.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if let Err(e) = std::env::set_current_dir(&root) {
        eprintln!("xtask: {}: {e}", root.display());
        return ExitCode::FAILURE;
    }
    let args: Vec<String> = args.collect();
    match perform(task, &args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
