//! `spelaionssh check` as a CI runs it: its exit code and what it prints, over the fixtures of
//! `spelaionssh-config` (`tests/fixtures/check/`).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("crates")
        .join("spelaionssh-config")
        .join("tests")
        .join("fixtures")
        .join("check")
        .join(name)
}

/// Runs the binary with a personal folder whose every file is broken: `check` never reads it,
/// so nothing of it may change the result.
fn run(arguments: &[&str]) -> Output {
    let personal = spelaionssh_testing::folder();
    for file in ["user.toml", "connection-types.toml"] {
        std::fs::write(personal.path().join(file), "this is = = not toml").unwrap();
    }
    std::fs::create_dir_all(personal.path().join("ssh")).unwrap();
    std::fs::write(
        personal.path().join("ssh").join("trusted-folders.toml"),
        "[[[",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_spelaionssh"))
        .args(arguments)
        .env("SPELAION_USER_DIR", personal.path())
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\\', "/")
}

#[test]
fn a_good_folder_passes_even_strictly() {
    for arguments in [&["check"][..], &["check", "--strict"][..]] {
        let mut arguments = arguments.to_vec();
        let root = fixture("good");
        arguments.push(root.to_str().unwrap());
        let output = run(&arguments);
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stdout));
        assert!(
            text(&output.stdout)
                .contains("checked 3 servers, 1 network profile, 0 clusters and 1 snippet"),
            "{}",
            text(&output.stdout)
        );
    }
}

#[test]
fn an_error_exits_with_1_and_names_the_file_and_line() {
    let root = fixture("unknown-field");
    let output = run(&["check", root.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    let stdout = text(&output.stdout);
    assert!(
        stdout.contains(".spelaion/servers/web.toml:5:2: error: unknown field `agents`"),
        "{stdout}"
    );
    assert!(
        stdout.contains("1 error, 0 warnings; the check fails"),
        "{stdout}"
    );
}

#[test]
fn a_warning_fails_only_with_strict() {
    let root = fixture("known-hosts");
    let output = run(&["check", root.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0));
    let stdout = text(&output.stdout);
    assert!(
        stdout.contains(".spelaion/known_hosts:2:1: warning:"),
        "{stdout}"
    );
    assert!(stdout.contains("the check passes"), "{stdout}");

    let output = run(&["check", "--strict", root.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        text(&output.stdout).contains("the check fails (--strict)"),
        "{}",
        text(&output.stdout)
    );
}

#[test]
fn legacy_algorithms_turned_on_warns_and_passes() {
    let root = fixture("legacy");
    let output = run(&["check", root.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0));
    let stdout = text(&output.stdout);
    assert!(
        stdout.contains(
            ".spelaion/servers/router.toml:4:1: warning: `legacy_algorithms = true` weakens the connection"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains("0 errors, 2 warnings; the check passes"),
        "{stdout}"
    );
}

#[test]
fn no_secret_is_printed() {
    for name in ["password-in-file", "password-in-cmd"] {
        let root = fixture(name);
        let output = run(&["check", root.to_str().unwrap()]);
        assert_eq!(output.status.code(), Some(1));
        let all = text(&output.stdout) + &text(&output.stderr);
        assert!(!all.contains("hunter2"), "{all}");
    }
}

#[test]
fn what_cannot_be_checked_exits_with_2() {
    let output = run(&["check", env!("CARGO_MANIFEST_DIR")]);
    assert_eq!(output.status.code(), Some(2));
    assert!(text(&output.stderr).contains("has no team folder"));

    let output = run(&["check", "--fix"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(text(&output.stderr).contains("`--fix` is not an option"));
}
