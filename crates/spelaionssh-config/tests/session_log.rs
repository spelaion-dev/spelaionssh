//! The session log (TERM-8) as the configuration resolves it: off unless the settings or a
//! server's or folder's `[session] log` turns it on, the server's own word first; always in
//! the person's folder, with the person's name pattern, whatever the server or its team folder
//! say; and the settings' values checked.

use std::fs;
use std::path::Path;

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, DEFAULT_LOG_DIR, LogFormat, QuickTarget, SessionLog,
    SessionLogSettings, Settings, parse_settings,
};

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
}

fn log_of(config: &Config, id: &str) -> Option<SessionLog> {
    config
        .resolve_with(&ConnectionKey::personal(ConnectionId::new(id)), &|_| None)
        .unwrap()
        .log
}

#[test]
fn the_log_is_off_unless_the_settings_or_a_server_turn_it_on() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ssh = "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n";
    write(root, "servers/plain.toml", ssh);
    write(
        root,
        "servers/on.toml",
        &format!("{ssh}[session]\nlog = true\n"),
    );
    write(
        root,
        "servers/off.toml",
        &format!("{ssh}[session]\nlog = false\n"),
    );
    write(
        root,
        "servers/lab/_folder.toml",
        "schema_version = 1\n[session]\nlog = true\n",
    );
    write(root, "servers/lab/inherits.toml", ssh);
    write(
        root,
        "servers/lab/says-no.toml",
        &format!("{ssh}[session]\nlog = false\n"),
    );
    write(
        root,
        "servers/switch.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"10.0.0.1\"\n",
    );

    // The settings' defaults: off, except where a file turns it on.
    let config = Config::load(root, &[]);
    let on: Vec<(&str, bool)> = [
        "plain",
        "on",
        "off",
        "lab/inherits",
        "lab/says-no",
        "switch",
    ]
    .into_iter()
    .map(|id| (id, log_of(&config, id).is_some()))
    .collect();
    assert_eq!(
        on,
        [
            ("plain", false),
            ("on", true),
            ("off", false),
            ("lab/inherits", true),
            ("lab/says-no", false),
            ("switch", false),
        ]
    );
    // Where it goes: `ssh/logs` of the personal folder, with the default name.
    assert_eq!(
        log_of(&config, "on"),
        Some(SessionLog {
            directory: root.join(DEFAULT_LOG_DIR),
            file_name: "{name}_{date}_{time}.log".into(),
            format: LogFormat::Text,
        })
    );

    // Every session: a server that says `false` still keeps it off; a Telnet device logs too.
    let elsewhere = tempfile::tempdir().unwrap();
    let config = Config::load(root, &[]).with_session_log(SessionLogSettings {
        every_session: true,
        directory: elsewhere.path().display().to_string(),
        file_name: "{host}.txt".into(),
        format: LogFormat::Raw,
    });
    let on: Vec<(&str, bool)> = [
        "plain",
        "on",
        "off",
        "lab/inherits",
        "lab/says-no",
        "switch",
    ]
    .into_iter()
    .map(|id| (id, log_of(&config, id).is_some()))
    .collect();
    assert_eq!(
        on,
        [
            ("plain", true),
            ("on", true),
            ("off", false),
            ("lab/inherits", true),
            ("lab/says-no", false),
            ("switch", true),
        ]
    );
    let log = log_of(&config, "switch").unwrap();
    assert_eq!(log.directory, elsewhere.path());
    assert_eq!(log.format, LogFormat::Raw);
}

#[test]
fn a_server_cannot_choose_where_its_log_goes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // Fields a server might try: none is one, so the file does not load.
    write(
        root,
        "servers/sneaky.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n[session]\nlog = true\nlog_file = \"../../x\"\n",
    );
    let config = Config::load(root, &[]);
    let problems = config.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].message.contains("unknown field `log_file`"),
        "{problems:?}"
    );

    // Its name and host are made safe in the file's name: it stays in the folder.
    write(
        root,
        "servers/named.toml",
        "schema_version = 1\nname = \"../../etc/x\"\nhost = \"..\\\\h\"\nuser = \"u\"\n[session]\nlog = true\n",
    );
    let config = Config::load(root, &[]).with_session_log(SessionLogSettings {
        file_name: "{name}-{host}.log".into(),
        ..SessionLogSettings::default()
    });
    let resolved = config
        .resolve_with(
            &ConnectionKey::personal(ConnectionId::new("named")),
            &|_| None,
        )
        .unwrap();
    let log = resolved.log.unwrap();
    let file = log.file(&resolved.name, "..\\h", "2026-12-03", "10-00-00");
    assert_eq!(file.parent(), Some(root.join(DEFAULT_LOG_DIR).as_path()));
}

#[test]
fn the_settings_refuse_a_log_name_with_folders_and_a_relative_folder() {
    let parsed = |text: &str| parse_settings(Path::new("settings.toml"), text);
    let ok: Settings = parsed("schema_version = 1\n[session_log]\nevery_session = true\nfile_name = \"{host}-{date}.log\"\nformat = \"raw\"\n").unwrap();
    assert!(ok.session_log.every_session);
    assert_eq!(ok.session_log.format, LogFormat::Raw);
    for (text, expected) in [
        (
            "[session_log]\nfile_name = \"../{name}.log\"\n",
            "it is always a file of the log folder",
        ),
        (
            "[session_log]\nfile_name = \"{password}.log\"\n",
            "`{password}` is not one of",
        ),
        (
            "[session_log]\ndirectory = \"logs\"\n",
            "the folder is a full path",
        ),
    ] {
        let problem = parsed(&format!("schema_version = 1\n{text}")).unwrap_err();
        assert!(problem.message.contains(expected), "{problem}");
    }
}

#[test]
fn a_quick_connection_logs_when_every_session_does() {
    let dir = tempfile::tempdir().unwrap();
    let target = QuickTarget::parse("ana@10.0.0.9:2222").unwrap();
    let config = Config::load(dir.path(), &[]);
    assert_eq!(config.resolve_quick(&target).log, None);
    let config = config.with_session_log(SessionLogSettings {
        every_session: true,
        ..SessionLogSettings::default()
    });
    let resolved = config.resolve_quick(&target);
    let log = resolved.log.expect("logged");
    let file = log.file(&resolved.name, "10.0.0.9", "2026-12-03", "10-00-00");
    assert_eq!(
        file.parent(),
        Some(dir.path().join(DEFAULT_LOG_DIR).as_path())
    );
}
