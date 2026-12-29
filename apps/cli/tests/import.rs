//! `spelaionssh import` over the fixtures of `spelaionssh-config` (`tests/fixtures/openssh`,
//! `putty` and `winsshterm`): without `--write` it writes nothing. With it, the binary goes to
//! the system's real keychain for each new server's path (ADR-040), so the fixtures are written
//! by the unit tests, over one in memory, and here only a server of a name nobody has.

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
fn import_openssh_says_what_it_finds_and_writes_nothing() {
    let personal = spelaionssh_testing::folder();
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

    let missing = run(personal.path(), &["import", "openssh", "no-such-file"]);
    assert_eq!(missing.status.code(), Some(2));
}

#[test]
fn import_writes_into_the_personal_folder_when_asked_and_keeps_what_is_there() {
    let personal = spelaionssh_testing::folder();
    // The temporary folder's name is of this run alone, and so is the server's path.
    let unique = personal.path().file_name().unwrap().to_string_lossy();
    let unique: String = unique.chars().filter(char::is_ascii_alphanumeric).collect();
    let name = format!("spelaionssh-test-{}-{unique}", std::process::id()).to_lowercase();
    let config = personal.path().join("config");
    std::fs::write(&config, format!("Host {name}\n  HostName {name}.test\n")).unwrap();
    let config = config.to_str().unwrap();

    let wrote = run(personal.path(), &["import", "openssh", "--write", config]);
    assert_eq!(wrote.status.code(), Some(0), "{}", text(&wrote.stderr));
    assert_eq!(text(&wrote.stdout).matches("written: ").count(), 1);
    let file = personal.path().join(format!("servers/openssh/{name}.toml"));
    assert!(file.is_file(), "{}", text(&wrote.stdout));

    let again = run(personal.path(), &["import", "openssh", "--write", config]);
    assert_eq!(again.status.code(), Some(0));
    let kept = text(&again.stdout).matches("kept, already there: ").count();
    assert_eq!(kept, 1);
}

#[test]
fn import_putty_and_winsshterm_say_what_they_find_and_write_nothing() {
    let personal = spelaionssh_testing::folder();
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

    let xml = fixture_of("winsshterm", "connections.xml");
    let xml = xml.to_str().unwrap();
    let dry = run(personal.path(), &["import", "winsshterm", xml]);
    assert_eq!(dry.status.code(), Some(0), "{}", text(&dry.stderr));
    let out = text(&dry.stdout);
    assert!(
        out.contains("server winsshterm/Production/EU/web-eu-1 (web-eu-1.example.test) via winsshterm/via-jump.example.test"),
        "{out}"
    );
    assert!(!personal.path().join("servers").exists());

    // What is not the program's file is refused, and nothing is written.
    let wrong = run(personal.path(), &["import", "winsshterm", reg]);
    assert_eq!(wrong.status.code(), Some(2));
    assert!(
        text(&wrong.stderr).contains("it is not an XML file"),
        "{}",
        text(&wrong.stderr)
    );
}
