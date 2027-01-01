use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::*;

#[test]
fn each_platform_s_gate_runs_its_own_checks() {
    use Task::*;
    let linux = [
        FmtCheck,
        Lint,
        StampCheck,
        NoticesTest,
        BundleTest,
        TestNeovim,
    ];
    let linux_full = [
        FmtCheck,
        Lint,
        StampCheck,
        NoticesTest,
        BundleTest,
        TestNeovim,
        TestHeadless,
    ];
    let macos = [
        FmtCheck,
        Lint,
        StampCheck,
        NoticesTest,
        BundleTest,
        LicensesCheck,
        TestNeovim,
    ];
    let macos_full = [
        FmtCheck,
        Lint,
        StampCheck,
        NoticesTest,
        BundleTest,
        LicensesCheck,
        TestNeovim,
        TestHeadless,
    ];
    let windows = [FmtCheck, Lint, StampCheck, TestNeovim];
    let cases: [(Os, bool, &[Task]); 6] = [
        (Os::Linux, false, &linux),
        (Os::Linux, true, &linux_full),
        (Os::Macos, false, &macos),
        (Os::Macos, true, &macos_full),
        // A work machine runs Unix, so Windows builds no headless executable.
        (Os::Windows, false, &windows),
        (Os::Windows, true, &windows),
    ];
    for (os, full, want) in cases {
        assert_eq!(gate(os, full), want, "{os:?} full={full}");
    }
}

#[test]
fn cleanup_runs_once_after_success_or_failure_and_preserves_errors() {
    use std::cell::Cell;
    for (work, clean, expected) in [
        (Ok(()), Ok(()), Ok(())),
        (Err("test failed"), Ok(()), Err("test failed")),
        (Ok(()), Err("sweep failed"), Err("sweep failed")),
        (
            Err("test failed"),
            Err("sweep failed"),
            Err("test failed; sweep failed"),
        ),
    ] {
        let calls = Cell::new(0);
        let result = with_cleanup(
            || work.map_err(str::to_owned),
            || {
                calls.set(calls.get() + 1);
                clean.map_err(str::to_owned)
            },
        );
        assert_eq!(calls.get(), 1);
        assert_eq!(
            result.as_ref().map_err(String::as_str),
            expected.as_ref().map_err(|e| *e)
        );
    }
}

#[test]
fn the_tests_keep_only_the_variables_they_are_asked_to_run_with() {
    let root = Path::new("/tmp/t");
    let given = [
        "TSUMUGI_NVIM",
        "TSUMUGI_TEST_LAN",
        "TSUMUGI_LOG",
        "TSUMUGI_DEBUG_KEYS",
        "CODEX_THREAD_ID",
        "VIM",
        "VIMRUNTIME",
        "PATH",
        "CI",
    ]
    .map(OsString::from);
    let env = test_env(given.iter().map(OsString::as_os_str), root);
    let removed: Vec<_> = env
        .iter()
        .filter(|(_, v)| v.is_none())
        .map(|(k, _)| k.to_str().unwrap())
        .collect();
    assert_eq!(
        removed,
        [
            "TSUMUGI_LOG",
            "TSUMUGI_DEBUG_KEYS",
            "CODEX_THREAD_ID",
            "VIM",
            "VIMRUNTIME"
        ]
    );
    let set: Vec<_> = env
        .iter()
        .filter_map(|(k, v)| Some((k.to_str().unwrap(), v.clone()?)))
        .collect();
    assert_eq!(
        set,
        [
            ("ZDOTDIR", root.join("zsh")),
            ("XDG_STATE_HOME", root.join("state")),
            ("XDG_CONFIG_HOME", root.join("config")),
            ("XDG_DATA_HOME", root.join("data")),
        ]
    );
}

#[test]
fn the_headless_build_never_lands_on_the_desktop_executable() {
    // (CARGO_TARGET_DIR as set, the desktop's target, the headless one)
    let cases = [
        (None, "target", "target/headless"),
        (Some(""), "target", "target/headless"),
        (
            Some("build artifacts"),
            "build artifacts",
            "build artifacts/headless",
        ),
    ];
    for (configured, desktop, headless) in cases {
        let configured = configured.map(OsString::from);
        assert_eq!(
            target_dir(configured.as_deref()),
            PathBuf::from(desktop),
            "{configured:?}"
        );
        assert_eq!(
            headless_target(configured.as_deref()),
            PathBuf::from(headless),
            "{configured:?}"
        );
    }
}

#[test]
fn a_task_is_named_as_it_is_typed() {
    for task in Task::ALL {
        assert_eq!(Task::named(task.name()), Some(*task));
    }
    assert_eq!(Task::named("nothing"), None);
}

#[test]
fn an_artifact_is_known_by_the_hash_cargo_gave_its_unit() {
    // (entry in deps/, build/ or examples/, the unit's hash)
    let cases = [
        (
            "libtsumugi_host-3fba5dc61e0c6275.rlib",
            Some("3fba5dc61e0c6275"),
        ),
        ("tsumugi_host-3fba5dc61e0c6275.d", Some("3fba5dc61e0c6275")),
        ("hosts-0123456789abcdef", Some("0123456789abcdef")),
        ("liblibc-092e2f7ceea7b0f5.rmeta", Some("092e2f7ceea7b0f5")),
        ("tsumugi.exe", None),
        ("libfoo-short.rlib", None),
        ("libfoo-0123456789ABCDEF.rlib", None),
    ];
    for (entry, hash) in cases {
        assert_eq!(unit_hash(entry), hash, "{entry}");
    }
}

#[test]
fn a_fingerprint_names_its_package_and_the_kind_of_unit() {
    // (the fingerprint's directory, the files in it, its package and kind)
    type Case<'a> = (&'a str, &'a [&'a str], Option<(&'a str, &'a str)>);
    let cases: [Case; 4] = [
        (
            "tsumugi-host-3fba5dc61e0c6275",
            &[
                "dep-lib-tsumugi_host",
                "invoked.timestamp",
                "lib-tsumugi_host",
                "lib-tsumugi_host.json",
            ],
            Some(("tsumugi-host", "lib-tsumugi_host")),
        ),
        (
            "libc-fe69ad08f100413c",
            &[
                "run-build-script-build-script-build",
                "run-build-script-build-script-build.json",
            ],
            Some(("libc", "run-build-script-build-script-build")),
        ),
        (
            "tsumugi-host-0123456789abcdef",
            &[
                "dep-test-lib-tsumugi_host",
                "output-test-lib-tsumugi_host",
                "test-lib-tsumugi_host",
            ],
            Some(("tsumugi-host", "test-lib-tsumugi_host")),
        ),
        ("not-a-unit", &["lib-x"], None),
    ];
    for (dir, files, want) in cases {
        let got = unit_of(dir, files.iter().copied(), UNIX_EPOCH);
        assert_eq!(
            got.as_ref().map(|u| (u.package.as_str(), u.kind.as_str())),
            want,
            "{dir}"
        );
    }
}

#[test]
fn a_sweep_keeps_the_newest_builds_of_each_kind_of_unit() {
    let unit = |package: &str, kind: &str, hash: &str, secs| Unit {
        package: package.into(),
        kind: kind.into(),
        hash: hash.into(),
        built: UNIX_EPOCH + std::time::Duration::from_secs(secs),
    };
    let units = [
        unit("host", "lib-host", "a", 1),
        unit("host", "lib-host", "b", 5),
        unit("host", "lib-host", "c", 3),
        unit("host", "lib-host", "d", 4),
        // Another kind of the same package is counted apart.
        unit("host", "test-lib-host", "e", 0),
        unit("libc", "lib-libc", "f", 0),
    ];
    let mut gone = stale_units(&units, 2);
    gone.sort_unstable();
    assert_eq!(gone, ["a", "c"]);
}

#[test]
fn a_sweep_keeps_the_newest_incremental_caches_of_each_crate() {
    let at = |secs| UNIX_EPOCH + std::time::Duration::from_secs(secs);
    let caches = [
        ("tsumugi_host-3utuit3d4agx0".to_string(), at(1)),
        ("tsumugi_host-0bka84qyr60uu".to_string(), at(3)),
        ("tsumugi_host-3vomvy109aj3b".to_string(), at(2)),
        ("tsumugi_window_egui-2ccle3zzth22a".to_string(), at(0)),
        ("no_hash".to_string(), at(0)),
    ];
    assert_eq!(stale_caches(&caches, 2), ["tsumugi_host-3utuit3d4agx0"]);
}

#[test]
fn the_gate_keeps_incremental_locally_and_disables_it_on_ci_unless_set() {
    // (CARGO_INCREMENTAL as set, CI, what the gate's Cargo is given)
    let cases = [
        (None, false, None),
        (Some(""), false, None),
        (None, true, Some("0")),
        (Some(""), true, Some("0")),
        (Some("1"), true, None),
        (Some("0"), false, None),
    ];
    for (configured, ci, want) in cases {
        let configured = configured.map(OsString::from);
        assert_eq!(
            incremental(configured.as_deref(), ci),
            want.map(OsString::from),
            "{configured:?} ci={ci}"
        );
    }
}

#[test]
#[cfg(unix)]
fn optional_tools_need_an_execute_bit_on_path() {
    use std::os::unix::fs::PermissionsExt;

    let root = Scratch::new("path").unwrap();
    let tool = root.0.join("sccache");
    let path = Some(root.0.as_os_str());
    std::fs::write(&tool, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(!on_path("sccache", path));
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(on_path("sccache", path));
}

#[test]
fn nextest_is_skipped_only_for_incompatible_arguments() {
    assert!(nextest_compatible(&[]));
    assert!(nextest_compatible(&["-p".into(), "tsumugi-core".into()]));
    assert!(!nextest_compatible(&["--doc".into()]));
    assert!(!nextest_compatible(&["--test-threads=1".into()]));
}

#[test]
fn a_sweep_takes_away_only_the_artifacts_of_stale_units() {
    let root = Scratch::new("sweep-test").unwrap();
    let profile = root.0.join("target/debug");
    // Directory timestamps are included too; put both file times in the future.
    let old = SystemTime::now() + std::time::Duration::from_secs(60);
    let new = old + std::time::Duration::from_secs(60);
    let touch = |path: &Path, at| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create(path).unwrap();
        file.set_modified(at).unwrap();
    };
    for (hash, at) in [("aaaaaaaaaaaaaaaa", old), ("bbbbbbbbbbbbbbbb", new)] {
        touch(
            &profile.join(format!(".fingerprint/host-{hash}/lib-host")),
            at,
        );
        touch(&profile.join(format!("deps/libhost-{hash}.rlib")), at);
        touch(&profile.join(format!("build/host-{hash}/output")), at);
    }
    touch(&profile.join("deps/libother-cccccccccccccccc.rlib"), old);
    touch(&profile.join("tsumugi"), old);
    sweep_profile(&profile, 1).unwrap();
    let mut left: Vec<String> = ["deps", "build", ".fingerprint", "."]
        .iter()
        .flat_map(|dir| std::fs::read_dir(profile.join(dir)).unwrap())
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            ".fingerprint",
            "build",
            "deps",
            "host-bbbbbbbbbbbbbbbb",
            "host-bbbbbbbbbbbbbbbb",
            "libhost-bbbbbbbbbbbbbbbb.rlib",
            "tsumugi",
        ]
    );
}

#[test]
fn a_sweep_finds_each_profile_under_the_target_directory() {
    let root = Scratch::new("sweep-find").unwrap();
    for dir in [
        "debug/.fingerprint",
        "release/.fingerprint",
        "headless/debug/.fingerprint",
        "aarch64-linux-android/release/.fingerprint",
        "debug/deps/nested/.fingerprint",
        "neovim/bin",
    ] {
        std::fs::create_dir_all(root.0.join(dir)).unwrap();
    }
    let mut found: Vec<PathBuf> = profiles(&root.0)
        .into_iter()
        .map(|p| p.strip_prefix(&root.0).unwrap().to_path_buf())
        .collect();
    found.sort();
    assert_eq!(
        found,
        [
            "aarch64-linux-android/release",
            "debug",
            "headless/debug",
            "release"
        ]
        .map(PathBuf::from)
    );
}

#[test]
fn cef_is_kept_where_the_window_looks_for_it() {
    let folder = |vars: &[(&str, &str)]| {
        cef_folder(|name| {
            let (_, value) = vars.iter().find(|(var, _)| *var == name)?;
            Some(OsString::from(value))
        })
    };
    let home = ("HOME", "/home/me");
    assert_eq!(folder(&[home]), Some("/home/me/.local/share/cef".into()));
    let data = ("XDG_DATA_HOME", "/data");
    assert_eq!(folder(&[home, data]), Some("/data/cef".into()));
    let given = ("CEF_PATH", "/opt/cef");
    assert_eq!(folder(&[home, data, given]), Some("/opt/cef".into()));
    assert_eq!(
        folder(&[home, ("CEF_PATH", "")]),
        Some("/home/me/.local/share/cef".into())
    );
    assert_eq!(folder(&[]), None);
}

#[test]
fn the_cef_installed_is_the_one_the_lockfile_links() {
    let lock = "[[package]]\nname = \"cef-dll-sys\"\nversion = \"158.1.1+158.0.7\"\n";
    assert_eq!(cef_version(lock), Some("158.0.7"));
    assert_eq!(cef_version("[[package]]\nname = \"cef\"\n"), None);
    assert!(cef_version(include_str!("../../../Cargo.lock")).is_some());
}

#[test]
fn default_test_targets_skip_empty_doctests() {
    assert_eq!(
        test_args(&[], false),
        [
            "--workspace",
            "--lib",
            "--bins",
            "--tests",
            "--no-fail-fast"
        ]
    );
    assert_eq!(test_args(&[], true), ["--workspace", "--no-fail-fast"]);
    assert_eq!(test_args(&["--doc".into()], false), ["--doc"]);
    for nextest in [false, true] {
        assert_eq!(
            test_args(&["-p".into(), "xtask".into()], nextest),
            ["-p", "xtask"]
        );
    }
}

#[test]
fn parallel_test_runner() {
    run(Command::new(python())
        .args(["-B", "-m", "unittest", "test_parallel"])
        .current_dir(env!("CARGO_MANIFEST_DIR")))
    .unwrap();
}
