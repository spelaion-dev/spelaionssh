//! `spelaionssh import openssh` over the fixture of `spelaionssh-config`
//! (`tests/fixtures/openssh/config`): without `--write` it writes nothing, with it the servers
//! and profiles land in the personal folder, and a second run keeps them.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("crates")
        .join("spelaionssh-config")
        .join("tests")
        .join("fixtures")
        .join("openssh")
        .join("config")
}

fn run(personal: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_spelaionssh"))
        .args(arguments)
        .env("SPELAION_USER_DIR", personal)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\\', "/")
}

#[test]
fn import_openssh_says_what_it_finds_and_writes_only_when_asked() {
    let personal = tempfile::tempdir().unwrap();
    let config = fixture();
    let config = config.to_str().unwrap();

    let dry = run(personal.path(), &["import", "openssh", config]);
    assert_eq!(dry.status.code(), Some(0), "{}", text(&dry.stderr));
    let out = text(&dry.stdout);
    assert!(
        out.contains("server openssh/web-1 (web-1.prod.internal) via openssh/via-inner-jump"),
        "{out}"
    );
    assert!(
        out.contains("network profile openssh/via-inner-jump (bastion.example.com → 10.0.0.5)"),
        "{out}"
    );
    assert!(
        out.contains("not imported: line 44: a Match block is not imported"),
        "{out}"
    );
    assert!(
        out.contains("6 servers, 3 network profiles, 9 things not imported"),
        "{out}"
    );
    assert!(out.contains("nothing written"), "{out}");
    assert!(!personal.path().join("servers").exists());

    let wrote = run(personal.path(), &["import", "openssh", "--write", config]);
    assert_eq!(wrote.status.code(), Some(0), "{}", text(&wrote.stderr));
    assert_eq!(text(&wrote.stdout).matches("written: ").count(), 9);
    assert!(personal.path().join("servers/openssh/db.toml").is_file());

    let again = run(personal.path(), &["import", "openssh", "--write", config]);
    assert_eq!(again.status.code(), Some(0));
    assert_eq!(
        text(&again.stdout).matches("kept, already there: ").count(),
        9
    );

    let missing = run(personal.path(), &["import", "openssh", "no-such-file"]);
    assert_eq!(missing.status.code(), Some(2));
}
