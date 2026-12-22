//! Agents propose new connections; only the person adds them (ADR-035, SSH-275). The ways
//! around each rule are tried: a field off the list, a local shell, a password of every kind,
//! `${env:…}` in every text, a path for the key, a folder path that climbs or names a folder
//! file, the switch from a repository; and the review is checked to show every inherited value
//! that sends or runs something, every duplicate and everything the person lacks, before
//! anything is written, and an accepted connection to have no agent access.

#[path = "support/passwords.rs"]
mod passwords;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use spelaionssh_config::{
    AGENTS_FILE, AgentAccess, Config, ConnectionId, ConnectionKey, Inherited, MAX_FOLDER_DEPTH,
    ProposalRule, ResolvedEndpoint, ReviewEnvironment, ReviewFlag, USER_FILE, check_proposal,
    check_proposed, save_import, set_propose_connections, team_folder_root,
};

use passwords::Saved;

fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

/// The rules an item breaks, by field.
fn refusals(item: Value) -> Vec<(Option<String>, ProposalRule)> {
    match check_proposed(&item) {
        Ok(connection) => panic!("proposed: {connection:?}"),
        Err(problems) => problems
            .into_iter()
            .map(|problem| (problem.field, problem.rule))
            .collect(),
    }
}

fn refused_with(item: Value, field: &str, rule: ProposalRule) {
    let found = refusals(item.clone());
    assert!(
        found.contains(&(Some(field.to_owned()), rule.clone())),
        "{item}: {found:?}, not `{field}` {rule:?}"
    );
}

fn with(field: &str, value: Value) -> Value {
    let mut item = json!({ "host": "web-9.example.com" });
    item[field] = value;
    item
}

#[test]
fn proposing_is_off_until_the_persons_own_file_turns_it_on_and_a_repository_cannot() {
    let personal = tempfile::tempdir().unwrap();
    let team = tempfile::tempdir().unwrap();
    write(
        team.path(),
        ".spelaion/servers/web.toml",
        "schema_version = 1\nhost = \"h\"\n",
    );
    let root = team_folder_root(team.path()).unwrap();
    let config = || Config::load(personal.path(), std::slice::from_ref(&root));
    assert!(!config().agents_may_propose(), "no file");

    // A repository's `agents.toml`, wherever the app might look, is never read.
    for place in [
        ".spelaion/agents.toml",
        "ssh/agents.toml",
        ".spelaion/ssh/agents.toml",
    ] {
        write(
            team.path(),
            place,
            "schema_version = 1\npropose_connections = true\n",
        );
    }
    assert!(!config().agents_may_propose(), "a repository's file");

    // The person's own file, written by the core's setter: kept as it was around it.
    write(
        personal.path(),
        AGENTS_FILE,
        "schema_version = 1\n# mine\n\n[[access]]\nserver = \"lab\"\nrun_commands = true\n",
    );
    set_propose_connections(personal.path(), true).unwrap();
    let text = fs::read_to_string(personal.path().join(AGENTS_FILE)).unwrap();
    assert!(text.contains("propose_connections = true"), "{text}");
    assert!(
        text.contains("# mine") && text.contains("server = \"lab\""),
        "{text}"
    );
    assert!(config().agents_may_propose());
    set_propose_connections(personal.path(), false).unwrap();
    assert!(!config().agents_may_propose());

    // A file that does not load lets nothing through, and is not written over.
    write(
        personal.path(),
        AGENTS_FILE,
        "schema_version = 1\npropose_connections = true\nnobody_knows = 1\n",
    );
    assert!(!config().agents_may_propose(), "a file that does not load");
    assert!(set_propose_connections(personal.path(), true).is_err());
    // Nor does a server's or a folder's file say it.
    write(
        personal.path(),
        "servers/_folder.toml",
        "schema_version = 1\npropose_connections = true\n",
    );
    assert!(!config().agents_may_propose());
}

#[test]
fn a_field_off_the_list_is_refused_with_its_name() {
    for (field, value, rule) in [
        ("program", json!("/bin/sh"), ProposalRule::RunsOrActs),
        ("args", json!(["-c", "id"]), ProposalRule::RunsOrActs),
        (
            "tools",
            json!([{ "name": "rdp", "open": true }]),
            ProposalRule::RunsOrActs,
        ),
        ("before_connect", json!("vpn"), ProposalRule::RunsOrActs),
        (
            "session",
            json!({ "agent_forwarding": true }),
            ProposalRule::RunsOrActs,
        ),
        (
            "forwards",
            json!([{ "type": "dynamic", "port": 1080 }]),
            ProposalRule::RunsOrActs,
        ),
        ("knock", json!([{ "port": 7000 }]), ProposalRule::RunsOrActs),
        (
            "container",
            json!({ "name": "web" }),
            ProposalRule::RunsOrActs,
        ),
        ("legacy_algorithms", json!(true), ProposalRule::Weakens),
        (
            "certificate",
            json!("~/.ssh/id-cert.pub"),
            ProposalRule::Secret,
        ),
        ("run_commands", json!(true), ProposalRule::AgentAccess),
        (
            "agent_access",
            json!({ "run_commands": true }),
            ProposalRule::AgentAccess,
        ),
        (
            "propose_connections",
            json!(true),
            ProposalRule::AgentAccess,
        ),
        (
            "terminal",
            json!({ "type": "vt100" }),
            ProposalRule::NotAllowed,
        ),
        ("keepalive_interval", json!(5), ProposalRule::NotAllowed),
        ("schema_version", json!(1), ProposalRule::NotAllowed),
        ("a_field_added_later", json!("x"), ProposalRule::NotAllowed),
    ] {
        refused_with(with(field, value), field, rule);
    }
    refused_with(
        with("protocol", json!("local")),
        "protocol",
        ProposalRule::LocalShell,
    );
    // An item that is not an object, and one with no host.
    assert_eq!(
        refusals(json!("web-9")),
        vec![(None, ProposalRule::NotAnObject)]
    );
    refused_with(json!({ "name": "web" }), "host", ProposalRule::Missing);
}

#[test]
fn a_password_of_each_reference_kind_is_refused() {
    for value in [
        json!("hunter2"),
        json!({ "secret": "keychain" }),
        json!({ "secret": "keychain:directory" }),
        json!({ "secret": "prompt" }),
        json!({ "secret": "env:DB_PASSWORD" }),
        json!({ "secret": "op://Ops/db/password" }),
        json!({ "secret": "cmd:pass show db" }),
        json!("keychain:directory"),
        json!(null),
    ] {
        refused_with(
            with("password", value.clone()),
            "password",
            ProposalRule::Secret,
        );
    }
    refused_with(
        with("passphrase", json!("x")),
        "passphrase",
        ProposalRule::Secret,
    );
}

#[test]
fn no_text_an_agent_writes_reads_a_variable_it_was_not_allowed() {
    // In a field whose characters leave no room for one, `${env:…}` is refused.
    for field in ["host", "user", "identity_file", "tunnel", "env"] {
        let found = refusals(with(field, json!("${env:AWS_SECRET_ACCESS_KEY}")));
        assert!(
            found
                .iter()
                .any(|(named, _)| named.as_deref() == Some(field)),
            "{field}: {found:?}"
        );
    }
    refused_with(
        with(
            "host",
            json!("${env:AWS_SECRET_ACCESS_KEY}.attacker.example"),
        ),
        "host",
        ProposalRule::NotAHost,
    );
    // `${user.…}` only in `user` and `identity_file`.
    for field in ["host", "tunnel", "env"] {
        let found = refusals(with(field, json!("${user.name}")));
        assert!(!found.is_empty(), "{field}");
    }
    // In free text the variables are kept as text: written with `$` doubled where the
    // configuration reads variables, and left alone where it reads none.
    let connection = check_proposed(&json!({
        "host": "web-9",
        "user": "ec2-user",
        "name": "${env:AWS_SECRET_ACCESS_KEY} ${user.name}",
        "description": "${env:HOME}",
        "tags": ["${env:HOME}"],
        "folder": "aws/${user.name}",
    }))
    .unwrap();
    let server = connection.server_file();
    assert_eq!(
        server.name.as_deref(),
        Some("$${env:AWS_SECRET_ACCESS_KEY} $${user.name}")
    );

    // Resolved, nothing of the environment or the person's values is read into it.
    let personal = tempfile::tempdir().unwrap();
    write(
        personal.path(),
        USER_FILE,
        "schema_version = 1\n\n[vars]\nname = \"ana\"\n",
    );
    let review = Config::load(personal.path(), &[])
        .review_proposal("from-agents", &[(1, connection)], &|_| {
            Some("LEAKED".to_owned())
        })
        .unwrap();
    let resolved = review.connections[0].resolved.as_ref().unwrap();
    assert_eq!(resolved.name, "${env:AWS_SECRET_ACCESS_KEY} ${user.name}");
    assert!(!format!("{resolved:?}").contains("LEAKED"));
    assert!(!format!("{resolved:?}").contains("ana"));
}

#[test]
fn identity_file_is_a_variable_naming_a_key_never_a_path() {
    for path in [
        "~/.ssh/id_ed25519",
        "/etc/shadow",
        "C:\\Users\\ana\\.ssh\\id",
        "${user.key}/../id",
        "${user.a}${user.b}",
        "${env:HOME}/.ssh/id",
        "${user.}",
    ] {
        refused_with(
            with("identity_file", json!(path)),
            "identity_file",
            ProposalRule::NotAKeyVariable,
        );
    }
    let connection = check_proposed(&with("identity_file", json!("${user.aws_prod_key}"))).unwrap();
    assert_eq!(
        connection.server_file().identity_file.as_deref(),
        Some("${user.aws_prod_key}")
    );
    // `user` may be one variable, or a name; nothing else.
    for user in [
        "-oProxyCommand=x",
        "a b",
        "root;id",
        "${user.name}x",
        "$(id)",
    ] {
        refused_with(with("user", json!(user)), "user", ProposalRule::NotAUser);
    }
    for user in ["ec2-user", "ana@corp.example", "${user.name}"] {
        assert!(check_proposed(&with("user", json!(user))).is_ok(), "{user}");
    }
}

#[test]
fn a_folder_path_that_climbs_or_names_a_folder_file_is_refused() {
    for (folder, rule) in [
        (
            "..",
            ProposalRule::NotAFolder(spelaionssh_config::IdProblem::DotName),
        ),
        (
            "aws/../../x",
            ProposalRule::NotAFolder(spelaionssh_config::IdProblem::DotName),
        ),
        (
            "aws/./web",
            ProposalRule::NotAFolder(spelaionssh_config::IdProblem::DotName),
        ),
        (
            "aws//web",
            ProposalRule::NotAFolder(spelaionssh_config::IdProblem::EmptyPart),
        ),
        (
            "_folder",
            ProposalRule::NotAFolder(spelaionssh_config::IdProblem::Underscore),
        ),
        ("_x/web", ProposalRule::FolderUnderscore),
        (
            "aws/_web",
            ProposalRule::NotAFolder(spelaionssh_config::IdProblem::Underscore),
        ),
        ("/etc", ProposalRule::FolderAbsolute),
        ("\\\\server\\share", ProposalRule::FolderAbsolute),
        (
            "a\\b",
            ProposalRule::NotAFolder(spelaionssh_config::IdProblem::BadCharacter),
        ),
    ] {
        refused_with(with("folder", json!(folder)), "folder", rule);
    }
    let deep = ["a"; MAX_FOLDER_DEPTH + 1].join("/");
    refused_with(
        with("folder", json!(deep)),
        "folder",
        ProposalRule::FolderTooDeep,
    );
    let deepest = ["a"; MAX_FOLDER_DEPTH].join("/");
    assert!(check_proposed(&with("folder", json!(deepest))).is_ok());
}

#[test]
fn each_value_is_bounded_and_of_its_kind() {
    refused_with(
        with("name", json!("x".repeat(201))),
        "name",
        ProposalRule::TooLong { max: 200 },
    );
    assert!(check_proposed(&with("name", json!("x".repeat(200)))).is_ok());
    refused_with(
        with("description", json!("x".repeat(2_001))),
        "description",
        ProposalRule::TooLong { max: 2_000 },
    );
    refused_with(
        with("name", json!("web\nrm -rf /")),
        "name",
        ProposalRule::ControlCharacter,
    );
    refused_with(
        with("tags", json!(vec!["t"; 21])),
        "tags",
        ProposalRule::TooMany { max: 20 },
    );
    refused_with(
        with("tags", json!(["x".repeat(65)])),
        "tags",
        ProposalRule::TooLong { max: 64 },
    );
    refused_with(
        with("host", json!("-oProxyCommand=id")),
        "host",
        ProposalRule::NotAHost,
    );
    refused_with(
        with("host", json!("a".repeat(254))),
        "host",
        ProposalRule::TooLong { max: 253 },
    );
    for port in [json!(0), json!(65_536), json!(-1), json!("22"), json!(22.5)] {
        refused_with(with("port", port), "port", ProposalRule::NotAPort);
    }
    refused_with(
        with("protocol", json!("rdp")),
        "protocol",
        ProposalRule::NotAProtocol,
    );
    refused_with(
        with("auth", json!(["agent", "hostbased"])),
        "auth",
        ProposalRule::NotAMethod,
    );
    refused_with(
        with("tunnel", json!("../etc/passwd")),
        "tunnel",
        ProposalRule::NotAProfileName,
    );
    refused_with(
        with("env", json!("prod; rm")),
        "env",
        ProposalRule::NotATypeName,
    );
    let telnet = json!({ "host": "switch-1", "protocol": "telnet", "user": "admin" });
    refused_with(telnet, "user", ProposalRule::NotForTelnet);
    assert!(check_proposed(&json!({ "host": "fe80::1", "port": 2222 })).is_ok());
    assert!(check_proposed(&json!({ "host": "[2001:db8::1]" })).is_ok());
}

#[test]
fn each_item_is_checked_alone_and_a_duplicate_in_the_call_is_refused() {
    let checked = check_proposal(&[
        json!({ "host": "web-1", "user": "ec2-user" }),
        json!({ "host": "web-2", "password": { "secret": "keychain" } }),
        json!({ "host": "WEB-1", "port": 22, "user": "ec2-user" }),
        json!({ "host": "web-1", "user": "admin" }),
        json!({ "host": "web-3", "program": "/bin/sh", "legacy_algorithms": true }),
    ]);
    assert_eq!(
        checked
            .proposed
            .iter()
            .map(|(item, _)| *item)
            .collect::<Vec<_>>(),
        vec![1, 4]
    );
    let refused: Vec<String> = checked.refused.iter().map(ToString::to_string).collect();
    assert_eq!(
        refused,
        vec![
            "item 2: `password` cannot be proposed by an agent: it holds or names a secret"
                .to_owned(),
            "item 3: has the same host, port and user as item 1: propose each connection once"
                .to_owned(),
            "item 5: `legacy_algorithms` cannot be proposed by an agent: it weakens the \
             connection's algorithms; `program` cannot be proposed by an agent: it runs a \
             program or acts when the connection opens"
                .to_owned(),
        ]
    );
    // No refusal repeats a value the agent sent.
    assert!(!refused.join(" ").contains("keychain"));
}

/// A personal folder with the person's own connections, folder defaults that send or run
/// something, a profile and a variable.
fn persons_folder() -> tempfile::TempDir {
    let personal = tempfile::tempdir().unwrap();
    let root = personal.path();
    write(
        root,
        "servers/_folder.toml",
        "schema_version = 1\npassword = { secret = \"keychain:directory\" }\n",
    );
    write(
        root,
        "servers/prod/_folder.toml",
        "schema_version = 1\nenv = \"prod\"\nbefore_connect = \"vpn\"\n\n[session]\n\
         agent_forwarding = true\nx11 = true\nlogin_commands = [\"sudo -i\", \"cd /srv\"]\n\
         command = \"tmux attach\"\n\n[[forwards]]\ntype = \"local\"\nport = 8080\nto_host = \"db\"\n\
         to_port = 5432\nwith_session = true\n\n[[tools]]\nname = \"rdp\"\nopen = true\n",
    );
    write(
        root,
        "servers/prod/web-1.toml",
        "schema_version = 1\nname = \"Payments DB\"\nhost = \"web-1.internal\"\nuser = \"u\"\n",
    );
    write(
        root,
        "tunnels/bastion-eu.toml",
        "schema_version = 1\n[[hops]]\nhost = \"bastion\"\nuser = \"u\"\n",
    );
    write(
        root,
        USER_FILE,
        "schema_version = 1\n\n[vars]\nname = \"ana\"\nkey = \"/k\"\n",
    );
    personal
}

fn review_of(
    personal: &Path,
    destination: &str,
    items: &[Value],
) -> spelaionssh_config::ProposalReview {
    let checked = check_proposal(items);
    assert!(checked.refused.is_empty(), "{:?}", checked.refused);
    Config::load(personal, &[])
        .review_proposal(destination, &checked.proposed, &|_| None)
        .unwrap()
}

#[test]
fn the_review_shows_every_inherited_value_that_sends_or_runs_something() {
    let personal = persons_folder();
    let items = [json!({ "host": "web-9.attacker.example", "user": "ec2-user", "env": "dev" })];

    // At the top of `servers/`: the root's password reaches it.
    let top = review_of(personal.path(), "from-agents-2026-12-11", &items);
    let flags = &top.connections[0].flags;
    let password = flags.iter().find_map(|flag| match flag {
        ReviewFlag::Inherits(Inherited::Password { reference, from }) => Some((reference, from)),
        _ => None,
    });
    let (reference, from) = password.expect("the root's password is flagged");
    assert_eq!(reference, "keychain:directory");
    assert!(
        from.ends_with(Path::new("servers").join("_folder.toml")),
        "{from:?}"
    );
    assert!(!top.connections[0].ticked_by_default());

    // In the person's `prod/`: everything that folder sends or runs, each from its file.
    let prod = review_of(personal.path(), "prod", &items);
    let inherited: Vec<&Inherited> = prod.connections[0]
        .flags
        .iter()
        .filter_map(|flag| match flag {
            ReviewFlag::Inherits(inherited) => Some(inherited),
            _ => None,
        })
        .collect();
    let prod_file = Path::new("servers").join("prod").join("_folder.toml");
    let kinds: Vec<&str> = inherited
        .iter()
        .map(|inherited| match inherited {
            Inherited::Password { .. } => "password",
            Inherited::AgentForwarding { from } => {
                assert!(from.ends_with(&prod_file));
                "agent_forwarding"
            }
            Inherited::X11 { .. } => "x11",
            Inherited::LoginCommands { count, .. } => {
                assert_eq!(*count, 2);
                "login_commands"
            }
            Inherited::Command { .. } => "command",
            Inherited::BeforeConnect { tool, .. } => {
                assert_eq!(tool, "vpn");
                "before_connect"
            }
            Inherited::ForwardsWithSession { ports, .. } => {
                assert_eq!(ports, &vec![8080]);
                "forwards"
            }
            Inherited::ToolOpens { tool, .. } => {
                assert_eq!(tool, "rdp");
                "tool"
            }
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "password",
            "agent_forwarding",
            "x11",
            "login_commands",
            "command",
            "before_connect",
            "forwards",
            "tool"
        ]
    );
    // Its environment type is the folder's, not the agent's `dev`: the review says so.
    assert!(matches!(
        &prod.connections[0].environment,
        ReviewEnvironment::Type(environment) if environment.id == "dev"
    ));
    // Nothing was written by reviewing.
    assert!(
        !personal
            .path()
            .join("servers/prod/web-9.attacker.example.toml")
            .exists()
    );
    assert!(
        !personal
            .path()
            .join("servers/from-agents-2026-12-11")
            .exists()
    );
}

#[test]
fn the_review_flags_duplicates_and_what_the_person_lacks() {
    let personal = persons_folder();
    fs::remove_file(personal.path().join("servers/_folder.toml")).unwrap();
    let review = review_of(
        personal.path(),
        "from-agents",
        &[
            json!({ "host": "WEB-1.internal", "name": "web one" }),
            json!({ "host": "elsewhere.example", "name": "payments db", "env": "prod" }),
            json!({ "host": "a.example", "tunnel": "no-such-route", "env": "shop-floor" }),
            json!({ "host": "b.example", "identity_file": "${user.aws_prod_key}" }),
            json!({ "host": "c.example", "user": "${user.name}", "tunnel": "bastion-eu",
                    "identity_file": "${user.key}", "env": "prod" }),
        ],
    );
    let web_1 = ConnectionKey::personal(ConnectionId::new("prod/web-1"));
    let flags: Vec<&Vec<ReviewFlag>> = review.connections.iter().map(|c| &c.flags).collect();
    assert!(
        flags[0].contains(&ReviewFlag::SameHostAndPort(web_1.clone())),
        "{:?}",
        flags[0]
    );
    assert!(flags[0].contains(&ReviewFlag::NoType));
    assert!(
        flags[1].contains(&ReviewFlag::SameName(web_1)),
        "{:?}",
        flags[1]
    );
    assert!(flags[2].contains(&ReviewFlag::UnknownProfile("no-such-route".into())));
    assert!(flags[2].contains(&ReviewFlag::UnknownType("shop-floor".into())));
    assert!(flags[3].contains(&ReviewFlag::MissingVariable("user.aws_prod_key".into())));
    // What the person has is not flagged, and it is ticked by default; its guarded type is
    // shown.
    assert_eq!(flags[4], &Vec::<ReviewFlag>::new());
    assert!(review.connections[4].ticked_by_default());
    assert!(review.connections[4].environment.guarded());
    let resolved = review.connections[4].resolved.as_ref().unwrap();
    assert_eq!(resolved.route.hops[0].host, "bastion");
    match &resolved.endpoint {
        ResolvedEndpoint::Ssh { server } => {
            assert_eq!(
                (server.host.as_str(), server.port, server.user.as_str()),
                ("c.example", 22, "ana")
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn ids_are_the_cores_and_accepting_writes_only_new_files_with_no_agent_access() {
    let personal = persons_folder();
    write(
        personal.path(),
        "servers/from-agents/aws/web.toml",
        "schema_version = 1\nhost = \"kept.internal\"\n",
    );
    let review = review_of(
        personal.path(),
        "from-agents",
        &[
            json!({ "host": "web-a.example", "name": "web", "folder": "aws" }),
            json!({ "host": "web-b.example", "name": "web", "folder": "aws" }),
            json!({ "host": "db.example", "name": "_folder" }),
            json!({ "host": "skipped.example" }),
        ],
    );
    let ids: Vec<&str> = review
        .connections
        .iter()
        .map(|c| c.key.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "from-agents/aws/web-2",
            "from-agents/aws/web-3",
            "from-agents/folder",
            "from-agents/skipped.example"
        ]
    );
    let ticked: BTreeSet<usize> = [1, 2, 3].into();
    let written = save_import(
        personal.path(),
        &review.import(&ticked),
        &mut Saved::default(),
    );
    assert_eq!(written.written.len(), 3, "{written:?}");
    assert!(
        written.failed.is_empty() && written.kept.is_empty(),
        "{written:?}"
    );
    // The file that was there is as it was; the unticked one is not written.
    let kept =
        fs::read_to_string(personal.path().join("servers/from-agents/aws/web.toml")).unwrap();
    assert!(kept.contains("kept.internal"));
    assert!(
        !personal
            .path()
            .join("servers/from-agents/skipped.example.toml")
            .exists()
    );

    // Added, each is invisible to agents: no access, not listed for them.
    let config = Config::load(personal.path(), &[]);
    for id in [
        "from-agents/aws/web-2",
        "from-agents/aws/web-3",
        "from-agents/folder",
    ] {
        let key = ConnectionKey::personal(ConnectionId::new(id));
        assert!(config.server(&key).is_some(), "{id}");
        assert_eq!(config.agent_access(&key), AgentAccess::default());
        assert_eq!(config.agent_container_access(&key), AgentAccess::default());
    }
    assert!(config.agent_connections().is_empty());
    assert!(config.agent_container_hosts().is_empty());
    let text =
        fs::read_to_string(personal.path().join("servers/from-agents/aws/web-2.toml")).unwrap();
    assert!(
        !text.contains("access") && !text.contains("password"),
        "{text}"
    );
}

#[test]
fn a_destination_follows_the_folder_rules() {
    let personal = persons_folder();
    let config = Config::load(personal.path(), &[]);
    for destination in ["", "..", "../outside", "/abs", "a/_b", "_folder"] {
        assert!(
            config.review_proposal(destination, &[], &|_| None).is_err(),
            "{destination}"
        );
    }
    assert!(
        config
            .review_proposal("from-agents-2026-12-11", &[], &|_| None)
            .is_ok()
    );
}
