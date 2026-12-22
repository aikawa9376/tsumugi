//! The tests outside the crate, and those of the crates that use it, are kept
//! from the user's delegation database as the crate's own are.

use std::path::Path;
use std::process::Command;

use tsumugi_host::delegation::store::Store;

const DATABASE: &str = "TSUMUGI_TEST_AMBIENT_DATABASE";

#[test]
fn an_integration_test_cannot_open_the_users_delegation_database() {
    let home = tempfile::tempdir().unwrap();
    let path = home
        .path()
        .join(".local/state/tsumugi/delegation/state.sqlite3");
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "live_state::ambient_database_fixture"])
        .args(["--ignored", "--nocapture"])
        .env("HOME", home.path())
        .env_remove("XDG_STATE_HOME")
        .env_remove("TSUMUGI_DELEGATION_ROOT")
        .env(DATABASE, &path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(!path.exists(), "refused before it is made");
}

#[test]
#[ignore = "run in a subprocess with a fake home"]
#[should_panic(expected = "tests must open delegation stores in temporary directories")]
fn ambient_database_fixture() {
    let path = std::env::var_os(DATABASE).unwrap();
    let _ = Store::open(Path::new(&path));
}
