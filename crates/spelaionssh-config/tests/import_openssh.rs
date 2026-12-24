//! Import from OpenSSH's `config` (CONN-7, SSH-69): a fixture with jumps through jumps,
//! patterns, a Match block, an Include and keywords the app has no field for gives the expected
//! servers, network profiles and report; written to a personal folder, every server resolves,
//! and writing it again replaces nothing.

#[path = "support/passwords.rs"]
mod passwords;

use std::path::Path;

use spelaionssh_config::{
    AuthMethod, Config, ConnectionId, ConnectionKey, IdProblem, JumpProblem, NoteReason,
    OpensshBlock, PathProblem, ResolvedEndpoint, USER_FILE, import_openssh, save_import,
};

use passwords::Saved;

const CONFIG: &str = include_str!("fixtures/openssh/config");

fn personal(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

/// A host's name and its jump server's are read back as the file has them, `$` included.
#[test]
fn a_dollar_in_a_hosts_name_or_its_jump_reads_back_as_the_file_has_it() {
    let config = "Host a$${x}\n  HostName h.example.test\n  User ana\n  ProxyJump ops@gw$${x}\n";
    let import = import_openssh(config, "openssh");
    let root = tempfile::tempdir().unwrap();
    let written = save_import(root.path(), &import, &mut Saved::default());
    assert!(written.failed.is_empty(), "{:?}", written.failed);
    let resolved = Config::load(root.path(), &[])
        .resolve(&personal(import.servers[0].id.as_str()))
        .expect("resolves");
    assert_eq!(resolved.name, "a$${x}");
    assert_eq!(resolved.route.hops[0].host, "gw$${x}");
}

const AGENT_THEN_QUESTIONS: [AuthMethod; 3] = [
    AuthMethod::Agent,
    AuthMethod::KeyboardInteractive,
    AuthMethod::Password,
];

#[test]
fn a_config_with_jumps_and_patterns_imports_to_the_expected_tree_and_report() {
    let import = import_openssh(CONFIG, "openssh");

    // The tree: one server per host the file names, never one for a pattern; the host reached
    // through a ProxyCommand is left out.
    let ids: Vec<&str> = import.servers.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "openssh/bastion",
            "openssh/inner-jump",
            "openssh/web-1",
            "openssh/web-2",
            "openssh/db",
            "openssh/direct",
        ]
    );
    let server = |id: &str| {
        &import
            .servers
            .iter()
            .find(|s| s.id.as_str() == id)
            .unwrap()
            .server
    };

    let bastion = server("openssh/bastion");
    assert_eq!(bastion.host, "bastion.example.com");
    assert_eq!(bastion.user.as_deref(), Some("ops"));
    assert_eq!(bastion.identity_file.as_deref(), Some("~/.ssh/id_bastion"));
    assert_eq!(
        bastion.auth.as_deref(),
        Some(
            &[
                AuthMethod::Agent,
                AuthMethod::Key,
                AuthMethod::KeyboardInteractive,
                AuthMethod::Password
            ][..]
        )
    );
    // Defaults before any Host and in `Host *` reach every host.
    assert_eq!(bastion.keepalive_interval, Some(30));
    assert_eq!(bastion.keepalive_count, Some(5));
    assert_eq!(bastion.session.as_ref().unwrap().x11, Some(false));
    assert_eq!(bastion.tunnel, None);

    // `%h` is the host's own name; no User is the person's name from user.toml.
    let web = server("openssh/web-1");
    assert_eq!(web.host, "web-1.prod.internal");
    assert_eq!(web.user.as_deref(), Some("${user.name}"));
    assert_eq!(web.auth.as_deref(), Some(&AGENT_THEN_QUESTIONS[..]));
    assert_eq!(web.tunnel.as_deref(), Some("openssh/via-inner-jump"));
    assert_eq!(server("openssh/web-2").host, "web-2.prod.internal");
    assert_eq!(
        server("openssh/web-2").tunnel,
        web.tunnel,
        "the same jumps share one profile"
    );
    assert_eq!(
        server("openssh/inner-jump").tunnel.as_deref(),
        Some("openssh/via-bastion")
    );

    let db = server("openssh/db");
    assert_eq!(db.host, "db.example.com", "`HostName=` read");
    assert_eq!(db.port, Some(2222));
    assert_eq!(db.user.as_deref(), Some("db admin"), "a quoted value");
    assert_eq!(db.identity_file.as_deref(), Some("~/.ssh/id_db"), "%d is ~");
    assert_eq!(db.certificate.as_deref(), Some("~/.ssh/id_db-cert.pub"));
    assert_eq!(
        db.auth.as_deref(),
        Some(
            &[
                AuthMethod::Key,
                AuthMethod::KeyboardInteractive,
                AuthMethod::Password
            ][..]
        ),
        "IdentityAgent none: no agent"
    );
    assert_eq!(db.session.as_ref().unwrap().agent_forwarding, Some(true));
    assert_eq!(
        db.tunnel.as_deref(),
        Some("openssh/via-ana-bastion.example.com-2200-inner-jump")
    );

    let direct = server("openssh/direct");
    assert_eq!(direct.tunnel.as_deref(), Some(""), "ProxyJump none");
    assert_eq!(direct.port, None, "a port that is not one is left to 22");

    // The profiles: the jumps of a jump come first.
    let profile = |name: &str| {
        import
            .profiles
            .iter()
            .find(|p| p.name == name)
            .unwrap_or_else(|| panic!("{name}"))
            .profile
            .way_to_open()
            .unwrap()
    };
    assert_eq!(import.profiles.len(), 3);
    let hosts = |name: &str| -> Vec<(String, Option<u16>, String)> {
        profile(name)
            .hops
            .iter()
            .map(|hop| (hop.host.clone(), hop.port, hop.user.clone()))
            .collect()
    };
    let bastion_hop = ("bastion.example.com".to_owned(), None, "ops".to_owned());
    let inner_hop = ("10.0.0.5".to_owned(), None, "${user.name}".to_owned());
    assert_eq!(
        hosts("openssh/via-bastion"),
        std::slice::from_ref(&bastion_hop)
    );
    assert_eq!(
        hosts("openssh/via-inner-jump"),
        [bastion_hop.clone(), inner_hop.clone()]
    );
    assert_eq!(
        hosts("openssh/via-ana-bastion.example.com-2200-inner-jump"),
        [
            (
                "bastion.example.com".to_owned(),
                Some(2200),
                "ana".to_owned()
            ),
            bastion_hop,
            inner_hop
        ]
    );
    assert_eq!(
        profile("openssh/via-bastion").hops[0]
            .identity_file
            .as_deref(),
        Some("~/.ssh/id_bastion")
    );
    // No hop ever gets a program to run.
    assert!(
        import
            .profiles
            .iter()
            .flat_map(|p| p.profile.way_to_open().unwrap().hops)
            .all(|hop| hop.command.is_none())
    );

    // The report: everything not imported, with its line, in the file's order.
    let report: Vec<String> = import.notes.iter().map(ToString::to_string).collect();
    let expected = [
        "line 4: `Include ~/.ssh/config.d/*` is not followed",
        "line 24 (db): `IdentityFile ~/.ssh/id_other`: only the first IdentityFile is imported",
        "line 32 (legacy): not imported: it is reached through `ProxyCommand nc %h %p`",
        "line 33: `Ciphers aes128-cbc` (Host legacy) is not imported",
        "line 34: `LocalForward 8080 localhost:80` (Host legacy) is not imported",
        "line 38 (direct): `Port 70000` is not a port",
        "line 41: `Host *.prod.internal !web-2.prod.internal` matches none of the hosts",
        "line 44: a Match block is not imported",
        "line 48: `Compression yes` (Host *) is not imported",
    ];
    assert_eq!(report.len(), expected.len(), "{report:#?}");
    for (line, start) in report.iter().zip(expected) {
        assert!(line.starts_with(start), "{line:?} does not start {start:?}");
    }
}

#[test]
fn an_import_written_to_the_personal_folder_resolves_and_is_never_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join(USER_FILE),
        "schema_version = 1\n\n[vars]\nname = \"ana\"\n",
    )
    .unwrap();
    let import = import_openssh(CONFIG, "openssh");
    let written = save_import(root, &import, &mut Saved::default());
    assert!(written.failed.is_empty(), "{:?}", written.failed);
    assert!(written.kept.is_empty());
    assert_eq!(written.written.len(), 9, "{:?}", written.written);
    assert!(root.join("servers/openssh/db.toml").is_file());
    assert!(root.join("tunnels/openssh/via-inner-jump.toml").is_file());

    let config = Config::load(root, &[]);
    for imported in &import.servers {
        config
            .resolve(&personal(imported.id.as_str()))
            .unwrap_or_else(|error| panic!("{}: {error:?}", imported.id.as_str()));
    }
    let web = config.resolve(&personal("openssh/web-1")).unwrap();
    let ResolvedEndpoint::Ssh { server } = &web.endpoint else {
        panic!("SSH");
    };
    assert_eq!(server.user, "ana", "${{user.name}} from user.toml");
    let hops: Vec<(&str, &str)> = web
        .route
        .hops
        .iter()
        .map(|hop| (hop.host.as_str(), hop.user.as_str()))
        .collect();
    assert_eq!(hops, [("bastion.example.com", "ops"), ("10.0.0.5", "ana")]);

    // Again: what is there is kept, never replaced, even when the person changed it.
    std::fs::write(
        root.join("servers/openssh/db.toml"),
        "schema_version = 1\nhost = \"changed\"\nuser = \"u\"\n",
    )
    .unwrap();
    let again = save_import(root, &import, &mut Saved::default());
    assert!(again.written.is_empty(), "{:?}", again.written);
    assert_eq!(again.kept.len(), 9);
    let text = std::fs::read_to_string(root.join("servers/openssh/db.toml")).unwrap();
    assert!(text.contains("changed"));
}

#[test]
fn jumps_in_a_circle_and_hostile_names_are_reported_not_imported() {
    let text = "Host a\n  ProxyJump b\n\nHost b\n  ProxyJump a\n\nHost ../escape\n  HostName x\n\n\
                Host con\n  HostName y\n\nHost ok\n  HostName $HOME.example\n  User \"unclosed\n";
    let import = import_openssh(text, "openssh");
    let ids: Vec<&str> = import.servers.iter().map(|s| s.id.as_str()).collect();
    // `../escape` becomes a plain name inside the folder; `con` is a name Windows reserves.
    assert_eq!(ids, ["openssh/escape", "openssh/ok"]);
    let report: Vec<String> = import.notes.iter().map(ToString::to_string).collect();
    let has = |part: &str| report.iter().any(|line| line.contains(part));
    assert!(
        has("(a): not imported: `ProxyJump b` cannot be"),
        "{report:#?}"
    );
    assert!(has("go round in a circle"), "{report:#?}");
    assert!(has("imported as `openssh/escape`"), "{report:#?}");
    assert!(has("(con): not imported"), "{report:#?}");
    assert!(has("line 15: a quote is not closed"), "{report:#?}");
    // A `$` of the file is a `$`, never a variable.
    let ok = &import.servers[1].server;
    assert_eq!(ok.host, "$$HOME.example");
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(USER_FILE),
        "schema_version = 1\n\n[vars]\nname = \"ana\"\n",
    )
    .unwrap();
    save_import(dir.path(), &import, &mut Saved::default());
    let resolved = Config::load(dir.path(), &[])
        .resolve(&personal("openssh/ok"))
        .unwrap();
    let ResolvedEndpoint::Ssh { server } = resolved.endpoint else {
        panic!("SSH");
    };
    assert_eq!(server.host, "$HOME.example");
    assert!(
        Path::new(dir.path())
            .join("servers/openssh/escape.toml")
            .is_file()
    );
}

#[test]
fn the_report_s_reasons_are_values_with_the_file_s_words_as_written() {
    let import = import_openssh(
        "Compression yes\n\
         Host web\n  ProxyCommand nc %h %p\n\
         Host db\n  IdentityFile ${HOME}/k\n  ProxyJump a,b@\n\
         Host con\n\
         Host *.x !y.x\n  LocalCommand echo hi\n",
        "openssh",
    );
    let reasons: Vec<(Option<usize>, Option<&str>, &NoteReason)> = import
        .notes
        .iter()
        .map(|note| (note.line, note.host.as_deref(), &note.reason))
        .collect();
    let has = |line: usize, host: Option<&str>, reason: NoteReason| {
        assert!(
            reasons.contains(&(Some(line), host, &reason)),
            "{reason:?} at line {line}: {reasons:#?}"
        );
    };
    has(
        1,
        None,
        NoteReason::NoField {
            written: "Compression yes".into(),
            block: OpensshBlock::Global,
        },
    );
    has(
        3,
        Some("web"),
        NoteReason::ProxyCommand {
            command: "nc %h %p".into(),
        },
    );
    has(
        5,
        Some("db"),
        NoteReason::Path {
            keyword: "IdentityFile".into(),
            value: "${HOME}/k".into(),
            problem: PathProblem::EnvironmentVariable,
        },
    );
    has(
        6,
        Some("db"),
        NoteReason::ProxyJump {
            value: "a,b@".into(),
            problem: JumpProblem::NotAJump { spec: "b@".into() },
        },
    );
    has(
        7,
        Some("con"),
        NoteReason::InvalidId {
            id: "openssh/con".into(),
            problem: IdProblem::Reserved,
        },
    );
    has(
        8,
        None,
        NoteReason::NoHostMatched {
            patterns: "*.x !y.x".into(),
        },
    );
    // The command line keeps its English.
    assert_eq!(
        import.notes[0].to_string(),
        "line 1: `Compression yes` (before any Host) is not imported: the app has no field for it"
    );
}
