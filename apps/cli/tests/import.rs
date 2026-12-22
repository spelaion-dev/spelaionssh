//! `spelaionssh import` over the fixtures of `spelaionssh-config` (`tests/fixtures/openssh`,
//! `putty` and `winsshterm`): without `--write` it writes nothing, with it the servers and
//! profiles land in the personal folder, and a second run keeps them.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixture_of(folder: &str, file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("crates")
        .join("spelaionssh-config")
        .join("tests")
        .join("fixtures")
        .join(folder)
        .join(file)
}

fn fixture() -> PathBuf {
    fixture_of("openssh", "config")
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

#[test]
fn import_putty_and_winsshterm_say_what_they_find_and_write_only_when_asked() {
    let personal = tempfile::tempdir().unwrap();
    let reg = fixture_of("putty", "sessions.reg");
    let reg = reg.to_str().unwrap();
    let dry = run(personal.path(), &["import", "putty", reg]);
    assert_eq!(dry.status.code(), Some(0), "{}", text(&dry.stderr));
    let out = text(&dry.stdout);
    assert!(
        out.contains("server putty/web-1 (web1.example.test) via putty/via-bastion"),
        "{out}"
    );
    assert!(
        out.contains(
            "server putty/old-socks (old.example.test) via putty/via-socks4-socks.example.test"
        ),
        "{out}"
    );
    assert!(out.contains("6 servers, 3 network profiles"), "{out}");
    assert!(!out.contains("made-up-proxy-password"), "{out}");
    assert!(!personal.path().join("servers").exists());
    let wrote = run(personal.path(), &["import", "putty", "--write", reg]);
    assert_eq!(wrote.status.code(), Some(0), "{}", text(&wrote.stderr));
    assert!(personal.path().join("servers/putty/web-1.toml").is_file());

    let xml = fixture_of("winsshterm", "connections.xml");
    let xml = xml.to_str().unwrap();
    let dry = run(personal.path(), &["import", "winsshterm", xml]);
    assert_eq!(dry.status.code(), Some(0), "{}", text(&dry.stderr));
    let out = text(&dry.stdout);
    assert!(
        out.contains("server winsshterm/Production/EU/web-eu-1 (web-eu-1.example.test) via winsshterm/via-jump.example.test"),
        "{out}"
    );
    let wrote = run(personal.path(), &["import", "winsshterm", "--write", xml]);
    assert_eq!(wrote.status.code(), Some(0), "{}", text(&wrote.stderr));
    assert!(
        personal
            .path()
            .join("servers/winsshterm/Production/db.toml")
            .is_file()
    );

    // What is not the program's file is refused, and nothing is written.
    let wrong = run(personal.path(), &["import", "winsshterm", reg]);
    assert_eq!(wrong.status.code(), Some(2));
    assert!(
        text(&wrong.stderr).contains("it is not an XML file"),
        "{}",
        text(&wrong.stderr)
    );
}
