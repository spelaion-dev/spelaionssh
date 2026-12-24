//! `spelaionssh check` (ADR-014, TEAM-9): one fixture per error and per warning, under
//! `fixtures/check/`, each a repository with a `.spelaion/`. The private keys are written at
//! run time instead, so that no file of this repository looks like a leaked key.

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{CheckError, CheckReport, Severity, check_team_folder};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("check")
        .join(name)
}

fn check(name: &str) -> CheckReport {
    check_team_folder(&fixture(name)).unwrap()
}

/// Each finding as `(severity, file under .spelaion/ with `/`, line, start of the message)`.
fn found(report: &CheckReport) -> Vec<(Severity, String, Option<usize>, String)> {
    report
        .findings
        .iter()
        .map(|finding| {
            let file = finding
                .file
                .strip_prefix(&report.folder)
                .unwrap_or(&finding.file)
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            (
                finding.severity,
                file,
                finding.line,
                finding.message.clone(),
            )
        })
        .collect()
}

/// Asserts the findings are exactly `expected`: each `(severity, file, line, part of its
/// message)`, in the report's order (by file and line).
fn assert_found(report: &CheckReport, expected: &[(Severity, &str, Option<usize>, &str)]) {
    let found = found(report);
    assert_eq!(found.len(), expected.len(), "{found:#?}");
    for (finding, (severity, file, line, part)) in found.iter().zip(expected) {
        assert_eq!(
            (&finding.0, finding.1.as_str(), &finding.2),
            (severity, *file, line),
            "{found:#?}"
        );
        assert!(finding.3.contains(part), "`{part}` not in {found:#?}");
        assert!(
            !finding.3.contains("  "),
            "a run of spaces in `{}`: a string broken across lines without a `\\`",
            finding.3
        );
    }
}

use Severity::{Error, Warning};

#[test]
fn a_good_team_folder_has_nothing_to_say() {
    let report = check("good");
    assert_found(&report, &[]);
    assert_eq!((report.servers, report.profiles), (3, 1));
    assert_eq!(report.snippets, 1);
    assert!(!report.fails(true));
}

#[test]
fn a_team_snippet_with_keys_a_button_an_unknown_variable_or_a_control_character_fails() {
    // ADR-031: a team cannot take over a key or pin a button, cannot name a program nor turn
    // agent access on (unknown fields), and its line is one line with no tab and only the
    // snippet's own variables. Each is named at its file and line.
    let report = check("snippets");
    assert_eq!(report.snippets, 8);
    assert_found(
        &report,
        &[
            (
                Error,
                "snippets/agent-access.toml",
                Some(3),
                "unknown field `agents`",
            ),
            (
                Error,
                "snippets/button.toml",
                Some(3),
                "a team folder's snippet cannot have `button`",
            ),
            (
                Error,
                "snippets/keys.toml",
                Some(4),
                "a team folder's snippet cannot have `keys`",
            ),
            (Error, "snippets/line-break.toml", Some(2), "line break"),
            (
                Error,
                "snippets/program.toml",
                Some(3),
                "unknown field `program`",
            ),
            (Error, "snippets/tab.toml", Some(2), "has a tab"),
            (
                Error,
                "snippets/variable.toml",
                Some(3),
                "`${HOME}` is not a snippet's variable",
            ),
        ],
    );
    assert!(report.fails(false));
}

#[test]
fn the_team_folder_itself_may_be_named() {
    let report = check_team_folder(&fixture("good").join(".spelaion")).unwrap();
    assert_found(&report, &[]);
    assert_eq!(report.servers, 3);
}

#[test]
fn a_folder_without_a_team_folder_is_said_so() {
    let root = fixture("good").join(".spelaion").join("servers");
    assert_eq!(
        check_team_folder(&root),
        Err(CheckError::NoTeamFolder { root: root.clone() })
    );
}

#[test]
fn a_server_that_tries_to_turn_agent_access_on_does_not_load() {
    let report = check("unknown-field");
    assert_found(
        &report,
        &[(Error, "servers/web.toml", Some(5), "unknown field `agents`")],
    );
    assert!(report.fails(false));
}

#[test]
fn an_agents_file_in_the_team_folder_is_an_error() {
    assert_found(
        &check("agents"),
        &[(
            Error,
            "agents.toml",
            None,
            "agent access is written only in each person's own `ssh/agents.toml`",
        )],
    );
}

/// ADR-035: agents proposing connections is turned on only in each person's own file. A team
/// folder's `agents.toml` saying it is refused at its line, beside the file itself.
#[test]
fn a_team_folder_cannot_turn_on_agents_proposing_connections() {
    assert_found(
        &check("agents-propose"),
        &[
            (
                Error,
                "agents.toml",
                None,
                "agent access is written only in each person's own `ssh/agents.toml`",
            ),
            (
                Error,
                "agents.toml",
                Some(4),
                "agents proposing connections is turned on only in each person's own",
            ),
        ],
    );
}

/// ADR-018: a team folder names tools, never programs. A `tools.toml` in it is an error, and
/// a server that tries to name a program fails on the unknown field; one that only names a
/// tool, with its port, is fine and needs no user (it opens in the tool).
#[test]
fn a_team_folder_cannot_define_a_tool_or_name_a_program() {
    assert_found(
        &check("tools"),
        &[
            (
                Error,
                "servers/win.toml",
                Some(7),
                "unknown field `program`",
            ),
            (
                Error,
                "tools.toml",
                None,
                "a tool, and the program it starts, is written only in each person's own \
                 `ssh/tools.toml` (ADR-018): a team folder names tools, never programs",
            ),
        ],
    );
}

#[test]
fn every_file_that_does_not_load_is_named_with_its_line() {
    // The server below the broken folder file is not checked until it loads: its defaults
    // are unknown.
    assert_found(
        &check("does-not-load"),
        &[
            (
                Error,
                "connection-types.toml",
                Some(3),
                "unknown variant, expected one of `neutral`",
            ),
            (Error, "servers/_folder.toml", Some(2), ""),
            (Error, "tunnels/jump.toml", Some(5), "unknown field `color`"),
        ],
    );
}

#[test]
fn a_profile_that_is_missing_or_serves_spelaiondb_only_is_an_error() {
    // `unused-ssm` and `unused-vpn` serve SpelaionDB, and no server names them: not an error.
    assert_found(
        &check("profiles"),
        &[
            (
                Error,
                "servers/missing.toml",
                Some(4),
                "`tunnel = \"nowhere\"`: there is no network profile of that name",
            ),
            (
                Error,
                "servers/through-kubernetes.toml",
                Some(4),
                "Kubernetes",
            ),
            (Error, "servers/through-ssm.toml", Some(4), "AWS SSM"),
            (
                Error,
                "servers/through-vpn.toml",
                Some(4),
                "the program `tailscale` to run before its route opens",
            ),
        ],
    );
}

#[test]
fn a_malformed_variable_is_found_in_the_file_that_writes_it() {
    // The folder file's `user` reaches both servers: it is said once, at its own line.
    assert_found(
        &check("variables"),
        &[
            (
                Error,
                "servers/_folder.toml",
                Some(2),
                "`user`: `${name}` is not a variable",
            ),
            (
                Error,
                "servers/web.toml",
                Some(2),
                "`host`: `${user.}` has no valid name",
            ),
            (
                Error,
                "tunnels/jump.toml",
                Some(3),
                "`hop 1's host`: a `${` is not closed",
            ),
        ],
    );
}

#[test]
fn an_invalid_secret_reference_is_an_error() {
    assert_found(
        &check("references"),
        &[
            (
                Error,
                "servers/one-password.toml",
                Some(4),
                "never chooses a program to run",
            ),
            (
                Error,
                "servers/other-entry.toml",
                Some(4),
                "a named keychain entry cannot start with",
            ),
            (
                Error,
                "servers/vault.toml",
                Some(4),
                "Vault is not supported",
            ),
        ],
    );
}

#[test]
fn a_password_written_in_a_file_is_an_error_that_never_shows_it() {
    let report = check("password-in-file");
    assert_found(
        &report,
        &[
            (
                Error,
                "servers/web.toml",
                Some(4),
                "a password is never written in a file",
            ),
            (
                Error,
                "tunnels/jump.toml",
                Some(5),
                "a password is never written in a file",
            ),
        ],
    );
    for finding in &report.findings {
        assert!(!finding.to_string().contains("hunter2"), "{finding}");
    }
}

#[test]
fn a_password_inside_a_command_is_an_error_that_never_shows_it() {
    let report = check("password-in-cmd");
    assert_found(
        &report,
        &[(
            Error,
            "servers/web.toml",
            Some(4),
            "never chooses a program to run",
        )],
    );
    for finding in &report.findings {
        assert!(!finding.to_string().contains("hunter2"), "{finding}");
    }
}

#[test]
fn a_broken_known_hosts_line_is_a_warning_that_strict_makes_an_error() {
    let report = check("known-hosts");
    assert_found(
        &report,
        &[
            (Warning, "known_hosts", Some(2), "it has no key"),
            (
                Warning,
                "known_hosts",
                Some(3),
                "its key is a `ssh-ed25519` key, and the line says `ssh-rsa`",
            ),
        ],
    );
    assert!(!report.fails(false));
    assert!(report.fails(true));
}

#[test]
fn a_guarded_server_that_forwards_the_agent_is_a_warning() {
    // `production` is `prod`, guarded; `ops` is guarded by the team's own file, and the folder
    // file that turns forwarding on is the one named; `dev` is not guarded.
    let report = check("forwarding");
    assert_found(
        &report,
        &[
            (
                Warning,
                "servers/ops/_folder.toml",
                Some(3),
                "on a server of the guarded type `ops`",
            ),
            (
                Warning,
                "servers/prod.toml",
                Some(7),
                "on a server of the guarded type `prod`",
            ),
        ],
    );
    assert!(!report.fails(false));
    assert!(report.fails(true));
}

#[test]
fn legacy_algorithms_turned_on_is_a_warning_at_the_line_that_turns_it_on() {
    // The folder file reaches both switches and is named once, at its own line; `false` says
    // nothing.
    let report = check("legacy");
    assert_found(
        &report,
        &[
            (
                Warning,
                "servers/old/_folder.toml",
                Some(3),
                "`legacy_algorithms = true` weakens the connection",
            ),
            (
                Warning,
                "servers/router.toml",
                Some(4),
                "`legacy_algorithms = true` weakens the connection",
            ),
        ],
    );
    assert!(!report.fails(false));
    assert!(report.fails(true));
}

/// A private key's first line, put together so that this file does not hold one.
fn begin(kind: &str) -> String {
    format!("-----BEGIN {kind}PRIVATE KEY-----")
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn a_private_key_anywhere_in_the_team_folder_is_an_error() {
    let repository = tempfile::tempdir().unwrap();
    let root = repository.path();
    write(
        root,
        ".spelaion/servers/web.toml",
        "schema_version = 1\nhost = \"web.internal\"\nuser = \"deploy\"\n\
         identity_file = \"deploy/id_ed25519\"\n",
    );
    write(
        root,
        ".spelaion/keys/team",
        &format!(
            "{}\nAAAA\n-----END OPENSSH PRIVATE KEY-----\n",
            begin("OPENSSH ")
        ),
    );
    write(
        root,
        ".spelaion/.hidden/old.pem",
        &format!("note\n  {}\nAAAA\n", begin("RSA ")),
    );
    write(
        root,
        ".spelaion/putty.ppk",
        "PuTTY-User-Key-File-3: ssh-ed25519\nEncryption: none\n",
    );
    // Outside the team folder, named by a server: it is found through the server.
    write(
        root,
        "deploy/id_ed25519",
        &format!("{}\nAAAA\n", begin("OPENSSH ")),
    );
    // A public key is not a secret.
    write(root, ".spelaion/keys/team.pub", "ssh-ed25519 AAAA team\n");

    let report = check_team_folder(root).unwrap();
    assert_found(
        &report,
        &[
            (Error, ".hidden/old.pem", Some(2), "a private key"),
            (Error, "keys/team", Some(1), "a private key"),
            (Error, "putty.ppk", Some(1), "a private key"),
            (
                Error,
                "servers/web.toml",
                Some(4),
                "`identity_file` names a private key inside the repository",
            ),
        ],
    );
    for finding in &report.findings {
        assert!(!finding.to_string().contains("AAAA"), "{finding}");
    }
}
