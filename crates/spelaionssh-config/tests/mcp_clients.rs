//! Setting the MCP server up in AI clients (SSH-300), over a fixture of each client's file in a
//! folder of the test's own, and against what must never happen: a value of the file shown or
//! said, a byte of it that is not ours changed, a change written that was not the one shown.
//! Every value of the fixtures that must stay hidden holds `hidden-`.

use std::path::{Path, PathBuf};

use spelaionssh_config::{
    AiClient, ChangeLine, ClientChange, ClientFileError, ClientFileShape, ClientHomes, ClientState,
    ClientSystem, ServerCommand, claude_code_command, client_change, client_state, lasting_program,
    manual_configuration, set_up_client,
};

const CLAUDE_CODE: &str = include_str!("fixtures/mcp_clients/claude.json");
const CLAUDE_DESKTOP: &str = include_str!("fixtures/mcp_clients/claude_desktop_config.json");
const CODEX: &str = include_str!("fixtures/mcp_clients/config.toml");

const PROGRAM: &str = r"C:\Users\ana\AppData\Local\SpelaionSSH\spelaionssh-desktop.exe";

struct Person {
    dir: tempfile::TempDir,
    homes: ClientHomes,
}

fn person() -> Person {
    let dir = tempfile::tempdir().unwrap();
    let homes = ClientHomes::under(dir.path(), ClientSystem::Linux);
    Person { dir, homes }
}

/// A person whose `client` has this file. Git may check the fixtures out with either ending.
fn with(client: AiClient, text: &str) -> Person {
    let person = person();
    let file = person.homes.file_of(client);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
    person
}

fn unix(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn ours() -> ServerCommand {
    ServerCommand::new(PROGRAM)
}

impl Person {
    fn file(&self, client: AiClient) -> PathBuf {
        self.homes.file_of(client)
    }

    fn text(&self, client: AiClient) -> String {
        std::fs::read_to_string(self.file(client)).unwrap()
    }

    fn change(&self, client: AiClient) -> ClientChange {
        client_change(client, &self.homes, &ours()).unwrap()
    }

    fn state(&self, client: AiClient) -> ClientState {
        client_state(client, &self.homes, &ours())
    }

    /// Shows the change and writes it. The copy kept.
    fn set_up(&self, client: AiClient) -> Option<PathBuf> {
        let shown = self.change(client).fingerprint;
        let copy = set_up_client(client, &self.homes, &ours(), &shown).unwrap();
        assert!(matches!(self.state(client), ClientState::SetUp));
        copy
    }

    /// Every file under the person's folder.
    fn files(&self) -> Vec<PathBuf> {
        fn under(folder: &Path, files: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    under(&path, files);
                } else {
                    files.push(path);
                }
            }
        }
        let mut files = Vec::new();
        under(self.dir.path(), &mut files);
        files
    }
}

fn shown(change: &ClientChange) -> String {
    change
        .lines
        .iter()
        .map(|line| format!("{line}\n"))
        .collect()
}

fn lines(change: &ClientChange, added: bool) -> Vec<String> {
    change
        .lines
        .iter()
        .filter_map(|line| match line {
            ChangeLine::Added(text) if added => Some(text.trim().to_owned()),
            ChangeLine::Removed(text) if !added => Some(text.trim().to_owned()),
            ChangeLine::Added(_) | ChangeLine::Removed(_) | ChangeLine::Same(_) => None,
            ChangeLine::Gap => None,
        })
        .collect()
}

/// The server's own command as JSON writes it.
fn json_program() -> String {
    serde_json::to_string(PROGRAM).unwrap()
}

#[test]
fn claude_code_gets_our_entry_and_every_other_byte_stays() {
    let before = unix(CLAUDE_CODE);
    let person = with(AiClient::ClaudeCode, &before);
    // A project's own entry of this name is another scope's: not set up for the person.
    assert!(matches!(
        person.state(AiClient::ClaudeCode),
        ClientState::NotSetUp
    ));
    let copy = person.set_up(AiClient::ClaudeCode).unwrap();
    let after = person.text(AiClient::ClaudeCode);
    let added = format!(
        ",\n    \"spelaionssh\": {{\n      \"type\": \"stdio\",\n      \"command\": {},\n      \"args\": [\"mcp\"]\n    }}",
        json_program()
    );
    assert!(after.contains(&added), "{after}");
    assert_eq!(after.replacen(&added, "", 1), before);
    assert_eq!(std::fs::read_to_string(copy).unwrap(), before);
}

#[test]
fn an_entry_of_ours_changes_only_its_command_and_arguments() {
    let before = unix(CLAUDE_DESKTOP);
    let person = with(AiClient::ClaudeDesktop, &before);
    assert!(matches!(
        person.state(AiClient::ClaudeDesktop),
        ClientState::OtherCommand
    ));
    let change = person.change(AiClient::ClaudeDesktop);
    assert_eq!(
        lines(&change, false),
        [
            r#""args": ["old", "mcp"],"#,
            r#""command": "C:\\old\\spelaionssh-desktop.exe""#
        ]
    );
    person.set_up(AiClient::ClaudeDesktop);
    let wanted = before
        .replace(r#"["old", "mcp"]"#, r#"["mcp"]"#)
        .replace(r#""C:\\old\\spelaionssh-desktop.exe""#, &json_program());
    assert_eq!(person.text(AiClient::ClaudeDesktop), wanted);
}

#[test]
fn codex_gets_our_table_and_every_other_byte_stays() {
    let before = unix(CODEX);
    let person = with(AiClient::Codex, &before);
    person.set_up(AiClient::Codex);
    assert_eq!(
        person.text(AiClient::Codex),
        format!("{before}\n[mcp_servers.spelaionssh]\ncommand = '{PROGRAM}'\nargs = [\"mcp\"]\n")
    );
}

#[test]
fn a_table_of_ours_in_codex_keeps_its_other_fields_comments_and_order() {
    let before = "[mcp_servers.spelaionssh] # note\nenabled = false # off for now\ncommand = \"/old/app\"  # moved\nenv = { A = \"b\" }\n\n[tui]\nx = 1\n";
    let person = with(AiClient::Codex, before);
    person.set_up(AiClient::Codex);
    assert_eq!(
        person.text(AiClient::Codex),
        before
            .replace("\"/old/app\"", &format!("'{PROGRAM}'"))
            .replace("enabled = ", "args = [\"mcp\"]\nenabled = ")
    );
    // The same entry written on one line.
    let before = "[mcp_servers]\nspelaionssh = { args = [\"mcp\"], startup_timeout_sec = 9 } # n\n";
    let person = with(AiClient::Codex, before);
    person.set_up(AiClient::Codex);
    assert_eq!(
        person.text(AiClient::Codex),
        before.replace("{ args", &format!("{{ command = '{PROGRAM}', args"))
    );
}

#[test]
fn line_endings_and_a_byte_order_mark_stay() {
    for (client, text) in [
        (AiClient::ClaudeCode, CLAUDE_CODE),
        (AiClient::ClaudeDesktop, CLAUDE_DESKTOP),
        (AiClient::Codex, CODEX),
    ] {
        let windows = format!("\u{feff}{}", unix(text).replace('\n', "\r\n"));
        let person = with(client, &windows);
        person.set_up(client);
        let after = person.text(client);
        assert!(after.starts_with('\u{feff}') && !after[3..].contains('\u{feff}'));
        assert_eq!(after.matches('\n').count(), after.matches("\r\n").count());
    }
}

#[test]
fn a_client_with_no_file_gets_one_with_only_our_entry() {
    for client in AiClient::ALL {
        for empty in [None, Some(""), Some("\n")] {
            let person = match empty {
                None => person(),
                Some(text) => with(client, text),
            };
            match (person.state(client), empty) {
                (ClientState::NoFile, None) | (ClientState::NotSetUp, Some(_)) => {}
                (state, _) => panic!("{client:?} {empty:?}: {state:?}"),
            }
            let change = person.change(client);
            assert_eq!(change.creates, empty.is_none());
            assert!(lines(&change, false).iter().all(String::is_empty));
            assert_eq!(person.set_up(client).is_some(), empty.is_some());
            assert_eq!(person.text(client), manual_configuration(client, &ours()));
        }
    }
}

#[test]
fn files_written_on_one_line_or_with_nothing_in_them_are_set_up() {
    for (client, before) in [
        (AiClient::ClaudeCode, "{}"),
        (AiClient::ClaudeCode, "{ }"),
        (AiClient::ClaudeCode, "{\n}\n"),
        (AiClient::ClaudeCode, r#"{"a":[{"b":"}"}],"mcpServers":{}}"#),
        (
            AiClient::ClaudeDesktop,
            r#"{"a":1,"mcpServers":{"x":{"command":"y"}},"z":"\\\"{"}"#,
        ),
        (
            AiClient::ClaudeDesktop,
            r#"{"mcpServers":{"spelaionssh":{}}}"#,
        ),
        (
            AiClient::ClaudeDesktop,
            r#"{"mcpServers":{"spelaionssh":{"args":["mcp"]}}}"#,
        ),
        // A parser keeps the last of two members of one name.
        (
            AiClient::ClaudeDesktop,
            r#"{"mcpServers":{"a":{}},"mcpServers":{"b":{"command":"c"}}}"#,
        ),
        (AiClient::Codex, "a = 1"),
        (AiClient::Codex, "# only a comment"),
        (AiClient::Codex, "[mcp_servers]\n"),
        (AiClient::Codex, "mcp_servers.other.command = 'x'\n"),
        (
            AiClient::Codex,
            "[mcp_servers.\"spelaionssh\"]\nurl_note = 'x'\n",
        ),
    ] {
        let person = with(client, before);
        person.set_up(client);
    }
}

#[test]
fn the_change_shown_has_no_value_but_our_own() {
    for (client, text) in [
        (AiClient::ClaudeCode, CLAUDE_CODE),
        (AiClient::ClaudeDesktop, CLAUDE_DESKTOP),
        (AiClient::Codex, CODEX),
    ] {
        // The same file on one line too, where every line is next to the change.
        let mut texts = vec![unix(text)];
        if client != AiClient::Codex {
            texts.push(unix(text).replace(['\n', '\t'], " "));
        }
        for text in texts {
            let person = with(client, &text);
            let change = person.change(client);
            let shown = shown(&change);
            assert!(shown.contains("spelaionssh-desktop.exe"), "{shown}");
            assert!(!shown.contains("hidden-"), "{shown}");
            assert!(!format!("{change:?}").contains("hidden-"));
            assert!(!shown.contains("OTHER_TOKEN"), "{shown}");
        }
    }
}

#[test]
fn every_value_and_comment_near_our_table_in_codex_is_hidden() {
    let before = "x = '''\nhidden-1\n''' # hidden-2\ny = [\"hidden-3\", { z = \"hidden-4\" }]\n[[t]]\nk.'q#'.w = 0x1dde # hidden-5\n[mcp_servers.spelaionssh]\ncommand = \"old\"\nenv = { T = \"hidden-6\" }\n[mcp_servers.spelaionssh.env_http_headers]\nT = \"hidden-7\"\nd = 2026-12-22 # hidden-8\n";
    let person = with(AiClient::Codex, before);
    let shown = shown(&person.change(AiClient::Codex));
    assert!(shown.contains("- command = \"old\"\n"), "{shown}");
    assert!(shown.contains("  env = …\n"), "{shown}");
    for hidden in ["hidden-", "0x1dde", "2026"] {
        assert!(!shown.contains(hidden), "{hidden}: {shown}");
    }
}

#[test]
fn a_file_that_is_not_right_is_never_written_and_what_is_said_quotes_nothing_of_it() {
    for (client, text, at) in [
        (
            AiClient::ClaudeCode,
            "{\n  \"a\": \"hidden-1\"\n  \"hidden-2\": 1\n}",
            Some(3),
        ),
        // JSON with comments, which the Claude clients do not take.
        (
            AiClient::ClaudeDesktop,
            "{\n  // hidden-1\n  \"a\": 1\n}",
            Some(2),
        ),
        (
            AiClient::ClaudeDesktop,
            "{\"mcpServers\": {\"spelaionssh\": {\"command\": \"hidden-1\"}}",
            Some(1),
        ),
        (AiClient::Codex, "a = 1\nb = hidden-1\n", Some(2)),
        (AiClient::Codex, "[hidden-1]\n[hidden-1]\n", Some(2)),
        (AiClient::ClaudeCode, "[\"hidden-1\"]", None),
        (AiClient::ClaudeCode, "{\"mcpServers\": \"hidden-1\"}", None),
        (
            AiClient::ClaudeCode,
            "{\"mcpServers\": {\"spelaionssh\": \"hidden-1\"}}",
            None,
        ),
        (
            AiClient::ClaudeCode,
            "{\"mcpServers\": {\"spelaionssh\": {\"url\": \"hidden-1\"}}}",
            None,
        ),
        (
            AiClient::ClaudeCode,
            "{\"mcpServers\": {\"spelaionssh\": {\"type\": \"hidden-1\"}}}",
            None,
        ),
        (AiClient::Codex, "mcp_servers = [\"hidden-1\"]\n", None),
        (
            AiClient::Codex,
            "[mcp_servers.spelaionssh]\nurl = \"hidden-1\"\n",
            None,
        ),
    ] {
        let person = with(client, text);
        let ClientState::Unreadable(error) = person.state(client) else {
            panic!("{client:?} takes {text}");
        };
        match (&error, at) {
            (ClientFileError::DoesNotParse { line, .. }, Some(at)) => assert_eq!(*line, at),
            (ClientFileError::Shape { .. }, None) => {}
            other => panic!("{text}: {other:?}"),
        }
        assert_never_written(&person, client, text);
    }
}

/// A file read well whose servers are written in a way no entry is added to.
#[test]
fn a_file_of_a_shape_not_known_is_left_as_it_is() {
    for text in [
        "mcp_servers = { other = { command = \"hidden-1\" } }\n",
        "mcp_servers.spelaionssh.enabled = true\n",
        "[mcp_servers.spelaionssh.env]\nT = \"hidden-1\"\n",
    ] {
        let person = with(AiClient::Codex, text);
        assert_never_written(&person, AiClient::Codex, text);
    }
}

fn assert_never_written(person: &Person, client: AiClient, text: &str) {
    let refused = client_change(client, &person.homes, &ours()).unwrap_err();
    let written = set_up_client(client, &person.homes, &ours(), "").unwrap_err();
    for error in [refused, written] {
        assert!(
            matches!(
                error,
                ClientFileError::DoesNotParse { .. } | ClientFileError::Shape { .. }
            ),
            "{error:?}"
        );
        let said = format!("{error} {error:?}");
        assert!(!said.contains("hidden-"), "{said}");
    }
    assert_eq!(person.text(client), text);
    assert_eq!(person.files().len(), 1, "{:?}", person.files());
}

#[test]
fn text_that_is_not_utf_8_is_left_alone() {
    let person = with(AiClient::ClaudeCode, "");
    let file = person.file(AiClient::ClaudeCode);
    std::fs::write(&file, b"{\"a\": \"\xff\"}").unwrap();
    let error = client_change(AiClient::ClaudeCode, &person.homes, &ours()).unwrap_err();
    assert!(matches!(error, ClientFileError::NotText { .. }));
}

#[test]
fn a_change_that_was_not_the_one_shown_is_not_written() {
    for (client, text, other) in [
        (AiClient::ClaudeCode, CLAUDE_CODE, "{\"numStartups\": 42}"),
        (AiClient::ClaudeDesktop, CLAUDE_DESKTOP, "{}"),
        (AiClient::Codex, CODEX, "model = 'x'\n"),
    ] {
        let person = with(client, text);
        let shown = person.change(client).fingerprint;
        // The file changed since.
        std::fs::write(person.file(client), other).unwrap();
        let refused = |command: &ServerCommand, fingerprint: &str| {
            let error = set_up_client(client, &person.homes, command, fingerprint).unwrap_err();
            assert!(matches!(error, ClientFileError::Changed { .. }), "{error}");
            assert_eq!(person.text(client), other);
            assert_eq!(person.files().len(), 1);
        };
        refused(&ours(), &shown);
        // It went away.
        std::fs::remove_file(person.file(client)).unwrap();
        assert!(set_up_client(client, &person.homes, &ours(), &shown).is_err());
        assert!(!person.file(client).exists());
        std::fs::write(person.file(client), other).unwrap();
        // The program is not the one shown, or nothing was shown.
        let shown = person.change(client).fingerprint;
        refused(&ServerCommand::new("/another/program"), &shown);
        refused(&ours(), "");
    }
}

#[test]
fn setting_up_twice_writes_nothing_and_keeps_no_second_copy() {
    let person = with(AiClient::ClaudeDesktop, "{}");
    assert!(person.set_up(AiClient::ClaudeDesktop).is_some());
    let change = person.change(AiClient::ClaudeDesktop);
    assert!(change.lines.is_empty());
    assert_eq!(person.set_up(AiClient::ClaudeDesktop), None);
    assert_eq!(person.files().len(), 2);
}

#[test]
fn each_copy_kept_has_a_name_of_its_own() {
    let person = with(AiClient::ClaudeCode, "{}");
    let mut copies = Vec::new();
    for n in 0..3 {
        std::fs::write(person.file(AiClient::ClaudeCode), format!("{{\"n\": {n}}}")).unwrap();
        copies.push(person.set_up(AiClient::ClaudeCode).unwrap());
    }
    for (n, copy) in copies.iter().enumerate() {
        let name = copy.file_name().unwrap().to_str().unwrap();
        assert!(
            name.starts_with(".claude.json.spelaionssh-backup-20"),
            "{name}"
        );
        assert_eq!(
            std::fs::read_to_string(copy).unwrap(),
            format!("{{\"n\": {n}}}")
        );
    }
}

#[cfg(unix)]
#[test]
fn what_is_written_stays_the_persons_alone_and_a_link_stays_a_link() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    // A new file.
    let person = person();
    person.set_up(AiClient::Codex);
    assert_eq!(mode(&person.file(AiClient::Codex)), 0o600);
    // One that is there keeps its mode, and its copy is the owner's alone.
    let person = with(AiClient::ClaudeCode, "{}");
    let file = person.file(AiClient::ClaudeCode);
    let real = person.dir.path().join("dotfiles.json");
    std::fs::rename(&file, &real).unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o644)).unwrap();
    symlink(&real, &file).unwrap();
    let copy = person.set_up(AiClient::ClaudeCode).unwrap();
    assert!(file.symlink_metadata().unwrap().is_symlink());
    assert_eq!((mode(&real), mode(&copy)), (0o644, 0o600));
}

#[test]
fn each_client_keeps_its_file_where_its_documentation_says() {
    let root = Path::new("home");
    let file = |client, system| ClientHomes::under(root, system).file_of(client);
    use ClientSystem::{Linux, MacOs, Windows};
    for system in [Windows, MacOs, Linux] {
        assert_eq!(
            file(AiClient::ClaudeCode, system),
            root.join(".claude.json")
        );
        assert_eq!(
            file(AiClient::Codex, system),
            root.join(".codex").join("config.toml")
        );
    }
    let desktop = |parts: &[&str]| {
        let folder: PathBuf = root.join(parts.iter().collect::<PathBuf>());
        folder.join("claude_desktop_config.json")
    };
    assert_eq!(
        file(AiClient::ClaudeDesktop, Windows),
        desktop(&["AppData", "Roaming", "Claude"])
    );
    assert_eq!(
        file(AiClient::ClaudeDesktop, MacOs),
        desktop(&["Library", "Application Support", "Claude"])
    );
    assert_eq!(
        file(AiClient::ClaudeDesktop, Linux),
        desktop(&[".config", "Claude"])
    );
    // What the clients' own variables say.
    let homes = ClientHomes {
        codex_home: Some("codex".into()),
        claude_config_dir: Some("claude".into()),
        xdg_config: Some("xdg".into()),
        ..ClientHomes::under(root, Linux)
    };
    assert_eq!(
        homes.file_of(AiClient::Codex),
        Path::new("codex").join("config.toml")
    );
    assert_eq!(
        homes.file_of(AiClient::ClaudeCode),
        Path::new("claude").join(".claude.json")
    );
    assert_eq!(
        homes.file_of(AiClient::ClaudeDesktop),
        Path::new("xdg")
            .join("Claude")
            .join("claude_desktop_config.json")
    );
}

#[test]
fn the_packaged_claude_desktop_has_its_own_file() {
    let dir = tempfile::tempdir().unwrap();
    let homes = ClientHomes::under(dir.path(), ClientSystem::Windows);
    let packages = homes.local_app_data.clone().unwrap().join("Packages");
    std::fs::create_dir_all(packages.join("Other_1").join("LocalCache")).unwrap();
    std::fs::create_dir_all(packages.join("Claude_abc")).unwrap();
    // Not until that version has made its folder.
    assert!(
        homes
            .file_of(AiClient::ClaudeDesktop)
            .starts_with(homes.app_data.clone().unwrap())
    );
    let own = packages
        .join("Claude_abc")
        .join("LocalCache")
        .join("Roaming")
        .join("Claude");
    std::fs::create_dir_all(&own).unwrap();
    assert_eq!(
        homes.file_of(AiClient::ClaudeDesktop),
        own.join("claude_desktop_config.json")
    );
}

#[test]
fn the_command_is_a_path_that_lasts_or_none() {
    let dir = tempfile::tempdir().unwrap();
    let make = |parts: &str| {
        let path = parts
            .split('/')
            .fold(dir.path().to_path_buf(), |path, part| path.join(part));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "").unwrap();
        path
    };
    let text = |path: &Path| Some(path.to_str().unwrap().to_owned());
    let installed = make("bin/spelaionssh-desktop");
    assert_eq!(lasting_program(&installed, None, None), text(&installed));
    // An AppImage: its own file, never the folder it is mounted in.
    let image = make("SpelaionSSH.AppImage");
    let mounted = make("mount/usr/bin/spelaionssh-desktop");
    let mount = dir.path().join("mount");
    assert_eq!(
        lasting_program(&mounted, Some(&image), Some(&mount)),
        text(&image)
    );
    assert_eq!(lasting_program(&mounted, None, Some(&mount)), None);
    let gone = dir.path().join("gone.AppImage");
    assert_eq!(lasting_program(&mounted, Some(&gone), Some(&mount)), None);
    // Installed, and started by another program's AppImage: that one is not written.
    assert_eq!(
        lasting_program(&installed, Some(&image), Some(&mount)),
        text(&installed)
    );
    // macOS runs a downloaded app from a random folder.
    let moved = make("AppTranslocation/1F/d/SpelaionSSH.app/Contents/MacOS/spelaionssh-desktop");
    assert_eq!(lasting_program(&moved, None, None), None);
    // Replaced by an update while it runs (Linux).
    let mut replaced = installed.clone().into_os_string();
    replaced.push(" (deleted)");
    assert_eq!(
        lasting_program(Path::new(&replaced), None, None),
        text(&installed)
    );
    assert_eq!(lasting_program(&gone, None, None), None);
    assert_eq!(lasting_program(Path::new("spelaionssh"), None, None), None);
}

#[test]
fn what_is_copied_by_hand_sets_the_client_up() {
    for client in AiClient::ALL {
        let person = with(client, &manual_configuration(client, &ours()));
        assert!(matches!(person.state(client), ClientState::SetUp));
    }
    let spaces = ServerCommand::new("/opt/it's here/app");
    assert_eq!(
        claude_code_command(&spaces, ClientSystem::Linux),
        r"claude mcp add --scope user spelaionssh -- '/opt/it'\''s here/app' mcp"
    );
    assert_eq!(
        claude_code_command(
            &ServerCommand::new(r"C:\Program Files\S\a.exe"),
            ClientSystem::Windows
        ),
        r#"claude mcp add --scope user spelaionssh -- "C:\Program Files\S\a.exe" mcp"#
    );
    assert_eq!(
        claude_code_command(&ours(), ClientSystem::Windows),
        format!("claude mcp add --scope user spelaionssh -- {PROGRAM} mcp")
    );
}

/// Beside the person's own configuration, what agents may use stays as it was: nothing.
#[test]
fn setting_a_client_up_gives_agents_nothing() {
    let person = person();
    let personal = person.dir.path().join("personal");
    std::fs::create_dir_all(personal.join("servers")).unwrap();
    std::fs::write(
        personal.join("servers").join("web.toml"),
        "schema_version = 1\nname = \"web\"\nhost = \"web.example.com\"\n",
    )
    .unwrap();
    let before = person.files();
    for client in AiClient::ALL {
        person.set_up(client);
    }
    let new: Vec<_> = person
        .files()
        .into_iter()
        .filter(|file| !before.contains(file))
        .collect();
    assert_eq!(new.len(), AiClient::ALL.len(), "{new:?}");
    assert!(new.iter().all(|file| !file.starts_with(&personal)));
}

/// An entry that is not a program to start is said as what it is.
#[test]
fn a_server_reached_by_address_under_our_name_is_not_ours() {
    let person = with(
        AiClient::ClaudeCode,
        r#"{"mcpServers": {"spelaionssh": {"type": "http", "url": "https://example.com"}}}"#,
    );
    let ClientState::Unreadable(ClientFileError::Shape { shape, .. }) =
        person.state(AiClient::ClaudeCode)
    else {
        panic!("it was taken as ours");
    };
    assert_eq!(shape, ClientFileShape::AnotherEntry);
}
