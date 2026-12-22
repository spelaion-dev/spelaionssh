//! The person's highlighting rules (TERM-14, SSH-306): kept in `ssh/settings.toml`, every one
//! off until turned on, and chosen by a server or a folder of the personal folder. A team
//! folder's choice is never used.

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::Path;

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, HighlightKind, HighlightRule, SettingProblem, Settings,
    SettingsError, Tone, load_settings, open_team_folder, open_team_folders, ready_highlight_rules,
    save_settings, settings_path,
};

use passwords::Saved;

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
}

fn personal(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

fn ids(names: &[&str]) -> Option<Vec<String>> {
    Some(names.iter().map(|&name| name.to_owned()).collect())
}

fn settings_text(root: &Path) -> String {
    fs::read_to_string(settings_path(root)).unwrap()
}

const SERVER: &str = "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n";

#[test]
fn without_a_word_in_the_file_the_ready_rules_are_there_and_off() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "ssh/settings.toml",
        "schema_version = 1\n\n[terminal]\nfont_size = 15\n",
    );
    let rules = load_settings(dir.path()).unwrap().terminal.highlight_rules;
    assert_eq!(rules, ready_highlight_rules());
    assert!(rules.iter().all(|rule| !rule.on));
}

#[test]
fn a_rule_is_saved_and_read_back_and_the_others_keep_their_comments() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "ssh/settings.toml",
        "schema_version = 1\n\n[[terminal.highlight_rules]]\n# the pager's\nid = \"oom\"\n\
         text = \"out of memory\"\nkind = \"word\"\ntone = \"red\"\non = true\n",
    );
    let mut settings = load_settings(dir.path()).unwrap();
    settings.terminal.highlight_rules[0].on = false;
    save_settings(dir.path(), &settings).unwrap();
    let text = settings_text(dir.path());
    assert!(text.contains("# the pager's"), "{text}");
    settings.terminal.highlight_rules.push(HighlightRule {
        id: "ids".into(),
        text: r"\b[0-9a-f]{8}\b".into(),
        kind: HighlightKind::Pattern,
        tone: Tone::Blue,
        on: true,
    });
    save_settings(dir.path(), &settings).unwrap();
    assert_eq!(load_settings(dir.path()).unwrap(), settings);
}

#[test]
fn every_rule_can_be_deleted_and_the_ready_ones_do_not_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    settings.terminal.highlight_rules.clear();
    save_settings(dir.path(), &settings).unwrap();
    let read = load_settings(dir.path()).unwrap();
    assert_eq!(read.terminal.highlight_rules, []);
}

#[test]
fn a_rule_it_cannot_have_is_refused_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    settings.terminal.highlight_rules[1].id = "error".into();
    let error = save_settings(dir.path(), &settings).unwrap_err();
    let SettingsError::Invalid(invalid) = error else {
        panic!("{error}");
    };
    assert_eq!(invalid.field, "terminal.highlight_rules");
    assert_eq!(
        invalid.problem,
        SettingProblem::HighlightId { id: "error".into() }
    );
    assert!(!settings_path(dir.path()).exists());
}

#[test]
fn a_server_uses_its_own_choice_then_its_folders_then_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/apps/_folder.toml",
        "schema_version = 1\n\n[terminal]\nhighlight = [\"error\", \"warn\"]\n",
    );
    write(dir.path(), "servers/apps/web.toml", SERVER);
    for (name, list) in [("own", "[\"mine\"]"), ("none", "[]")] {
        write(
            dir.path(),
            &format!("servers/apps/{name}.toml"),
            &format!("{SERVER}\n[terminal]\nhighlight = {list}\n"),
        );
    }
    write(dir.path(), "servers/plain.toml", SERVER);
    let config = Config::load(dir.path(), &[]);
    assert_eq!(
        config.highlight(&personal("apps/web")),
        ids(&["error", "warn"])
    );
    // A list replaces the folder's (ADR-017), even an empty one.
    assert_eq!(config.highlight(&personal("apps/own")), ids(&["mine"]));
    assert_eq!(config.highlight(&personal("apps/none")), ids(&[]));
    assert_eq!(config.highlight(&personal("plain")), None);
    assert_eq!(config.highlight(&personal("missing")), None);
}

#[test]
fn a_telnet_and_a_local_connection_have_their_choice_too() {
    let dir = tempfile::tempdir().unwrap();
    for (name, protocol) in [("sw", "telnet\"\nhost = \"h"), ("sh", "local")] {
        write(
            dir.path(),
            &format!("servers/{name}.toml"),
            &format!(
                "schema_version = 1\nprotocol = \"{protocol}\"\n\n[terminal]\nhighlight = [\"a\"]\n"
            ),
        );
    }
    let config = Config::load(dir.path(), &[]);
    for name in ["sw", "sh"] {
        assert_eq!(config.highlight(&personal(name)), ids(&["a"]), "{name}");
    }
}

/// A server moved into a team folder keeps its file as it is, so the field is ignored there,
/// not refused: the server still connects, and the person's own rules apply.
#[test]
fn a_team_folders_choice_is_ignored_trusted_or_not() {
    let mine = tempfile::tempdir().unwrap();
    let team = tempfile::tempdir().unwrap();
    write(
        team.path(),
        ".spelaion/servers/_folder.toml",
        "schema_version = 1\n\n[terminal]\nhighlight = [\"error\"]\n",
    );
    write(team.path(), ".spelaion/servers/web.toml", SERVER);
    write(
        team.path(),
        ".spelaion/servers/own.toml",
        &format!("{SERVER}\n[terminal]\nhighlight = []\n"),
    );
    open_team_folder(mine.path(), team.path()).unwrap();
    let load = || Config::load(mine.path(), &open_team_folders(mine.path()).unwrap());
    let root = spelaionssh_config::team_folder_root(team.path()).unwrap();
    let keys =
        ["web", "own"].map(|id| ConnectionKey::in_folder(root.clone(), ConnectionId::new(id)));
    for key in &keys {
        assert_eq!(load().highlight(key), None);
    }
    load().trust_folder(&root, &mut Saved::default()).unwrap();
    for key in &keys {
        load().resolve(key).unwrap();
        assert_eq!(load().highlight(key), None);
    }
}

/// A team folder cannot bring rules at all: `highlight_rules` is the settings', not a server's.
#[test]
fn a_server_file_cannot_write_a_rule() {
    let text = format!("{SERVER}\n[[terminal.highlight_rules]]\nid = \"x\"\n");
    let problem = spelaionssh_config::parse_server(Path::new("web.toml"), &text).unwrap_err();
    assert!(problem.to_string().contains("highlight_rules"), "{problem}");
}
