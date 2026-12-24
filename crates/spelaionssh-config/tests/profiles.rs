//! Network profiles (ADR-017, ROUTE-4): a server's route is the profile its `tunnel` names, a
//! file of `tunnels/` in SpelaionDB's format as it is. Where it is looked for, what it resolves
//! to, every refusal, and an edit that SpelaionDB still reads.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use spelaionssh_config::{
    AuthMethod, BeforeProblem, BeforeText, Config, ConnectionId, ConnectionKey, ConnectionProblem,
    FolderRoot, InvalidConnection, InvalidProfile, PasswordRef, ProfileBefore, ProfileError,
    ProfileProblem, ProfileProxyKind, ProfileResolveError, ProxyKind, ResolveError,
    ResolvedConnection, ResolvedEndpoint, ResolvedHop, ResolvedProxy, RouteProblem, ServerProblem,
    parse_profile, save_personal_profile,
};

fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn personal(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

fn resolve(config: &Config, id: &str) -> Result<ResolvedConnection, ResolveError> {
    config.resolve_with(&personal(id), &|_| None)
}

fn invalid_message(error: ResolveError) -> String {
    match error {
        ResolveError::Invalid { problem, .. } => problem.to_string(),
        other => panic!("expected Invalid, got {other:?}"),
    }
}

/// A server through profile `tunnel`.
fn server_through(root: &Path, id: &str, tunnel: &str) {
    write(
        root,
        &format!("servers/{id}.toml"),
        &format!(
            "schema_version = 1\nhost = \"web-1.internal\"\nuser = \"deploy\"\ntunnel = \"{tunnel}\"\n"
        ),
    );
}

/// `docs/configuration.md`'s `tunnels/bastion-eu.toml`: a proxy, then two hops.
const BASTION_EU: &str = r#"schema_version = 1
connect_timeout = 20

[proxy]
type = "socks5"
host = "proxy.corp.example"
port = 1080

[[hops]]
host = "bastion1.example.com"
user = "${user.name}"
auth = ["agent"]

[[hops]]
host = "bastion2.internal"
user = "${user.name}"
auth = ["agent", "keyboard-interactive"]
"#;

#[test]
fn a_profile_of_a_proxy_and_two_hops_is_the_servers_route() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "user.toml", "[vars]\nname = \"ana\"\n");
    write(dir.path(), "tunnels/bastion-eu.toml", BASTION_EU);
    server_through(dir.path(), "web", "bastion-eu");
    let config = Config::load(dir.path(), &[]);
    assert!(config.problems().is_empty(), "{:?}", config.problems());
    let resolved = resolve(&config, "web").unwrap();
    assert_eq!(
        resolved.route.proxy,
        Some(ResolvedProxy {
            kind: ProxyKind::Socks5,
            host: "proxy.corp.example".into(),
            port: 1080,
            user: None,
            password: None,
        })
    );
    let hop = |host: &str, auth: Vec<AuthMethod>| ResolvedHop {
        host: host.into(),
        port: 22,
        user: "ana".into(),
        auth,
        identity_file: None,
        password: None,
        command: None,
        certificate: None,
    };
    assert_eq!(
        resolved.route.hops,
        [
            hop("bastion1.example.com", vec![AuthMethod::Agent]),
            hop(
                "bastion2.internal",
                vec![AuthMethod::Agent, AuthMethod::KeyboardInteractive]
            ),
        ]
    );
    // The profile's network options apply to the route; the server is the endpoint.
    assert_eq!(resolved.network.connect_timeout, 20);
    assert_eq!(resolved.network.keepalive_interval, Some(15));
    let ResolvedEndpoint::Ssh { server } = resolved.endpoint else {
        panic!("not SSH");
    };
    assert_eq!(server.host, "web-1.internal");
}

#[test]
fn spelaiondbs_own_profiles_load_and_a_server_refuses_what_it_does_not_speak() {
    let dir = tempfile::tempdir().unwrap();
    let fixtures =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/spelaiondb/tunnels");
    for entry in fs::read_dir(&fixtures).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        fs::create_dir_all(dir.path().join("tunnels")).unwrap();
        fs::copy(entry.path(), dir.path().join("tunnels").join(&name)).unwrap();
        server_through(
            dir.path(),
            name.trim_end_matches(".toml"),
            name.trim_end_matches(".toml"),
        );
    }
    write(
        dir.path(),
        "user.toml",
        "[vars]\nssh_user = \"ana\"\naws_profile = \"prod\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    assert!(config.problems().is_empty(), "{:?}", config.problems());
    assert_eq!(resolve(&config, "jump").unwrap().route.hops[0].user, "ops");
    assert_eq!(
        resolve(&config, "with-variable").unwrap().route.hops[0].user,
        "ana"
    );
    let socks4 = resolve(&config, "socks4").unwrap().route.proxy.unwrap();
    assert_eq!(
        socks4,
        ResolvedProxy {
            kind: ProxyKind::Socks4,
            host: "proxy.corp".into(),
            port: 1080,
            user: Some("ops".into()),
            password: None,
        }
    );
    for (id, expected) in [
        ("ssm", "AWS SSM (`[ssm]`)"),
        ("ssh-over-ssm", "AWS SSM (`[ssm]`)"),
        ("cluster", "Kubernetes port-forward (`[kubernetes]`)"),
    ] {
        let message = invalid_message(resolve(&config, id).unwrap_err());
        assert!(message.contains(expected), "{id}: {message}");
        assert!(
            message.contains("a server cannot use it"),
            "{id}: {message}"
        );
    }
    // A program before the route: not run here, so nothing goes through it as if it had none. Its
    // `${user.me}`, which nobody gave, is not asked for: it is no part of what is used.
    for (id, program) in [
        ("vpn", "tailscale"),
        (
            "vpn-then-bastion",
            "C:/Program Files/Tailscale/tailscale.exe",
        ),
    ] {
        match resolve(&config, id) {
            Err(ResolveError::Invalid {
                problem: InvalidConnection::Problems { problems, .. },
                ..
            }) => assert!(
                matches!(
                    problems.as_slice(),
                    [ConnectionProblem {
                        problem: ServerProblem::Route {
                            problem: RouteProblem::ProgramBefore { program: said },
                            ..
                        },
                        ..
                    }] if said == program
                ),
                "{id}: {problems:?}"
            ),
            other => panic!("{id}: {other:?}"),
        }
        let message = invalid_message(resolve(&config, id).unwrap_err());
        assert!(
            message.contains(&format!(
                "the program `{program}` to run before its route opens"
            )) && message.contains("a server cannot use it")
                && !message.contains("operator"),
            "{id}: {message}"
        );
        // Nor is its own test, which opens the route.
        match config.resolve_personal_profile_with(id, &|_| None) {
            Err(ProfileResolveError::Invalid {
                problem: InvalidProfile::Route { problems, .. },
            }) => assert_eq!(
                problems,
                [RouteProblem::ProgramBefore {
                    program: program.into()
                }]
            ),
            other => panic!("{id}: {other:?}"),
        }
    }
}

/// What else is wrong with the profile is said with it, and a value it needs is still asked: its
/// `[before]` hides nothing, and nothing hides it.
#[test]
fn a_program_before_the_route_is_said_with_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "tunnels/vpn.toml",
        "schema_version = 1\n[before]\nprogram = \"vpn\"\n[[hops]]\nhost = \"b\"\nport = 0\nuser = \"${user.name}\"\n",
    );
    server_through(dir.path(), "web", "vpn");
    let config = Config::load(dir.path(), &[]);
    assert!(matches!(
        resolve(&config, "web"),
        Err(ResolveError::MissingVariables { names }) if names == ["user.name"]
    ));
    write(dir.path(), "user.toml", "[vars]\nname = \"ana\"\n");
    let config = Config::load(dir.path(), &[]);
    let message = invalid_message(resolve(&config, "web").unwrap_err());
    assert!(
        message.contains("the program `vpn`") && message.contains("hop 1's port is 0"),
        "{message}"
    );
}

#[test]
fn a_profile_is_found_personal_first_then_in_the_one_team_folder_that_has_it() {
    let personal_dir = tempfile::tempdir().unwrap();
    let team_a = tempfile::tempdir().unwrap();
    let team_b = tempfile::tempdir().unwrap();
    let hop =
        |host: &str| format!("schema_version = 1\n[[hops]]\nhost = \"{host}\"\nuser = \"u\"\n");
    write(
        personal_dir.path(),
        "tunnels/mine.toml",
        &hop("personal-hop"),
    );
    // A team's profile of the same name does not win over the personal one.
    write(
        team_a.path(),
        ".spelaion/tunnels/mine.toml",
        &hop("team-hop"),
    );
    write(
        team_a.path(),
        ".spelaion/tunnels/only-a.toml",
        &hop("a-hop"),
    );
    write(team_a.path(), ".spelaion/tunnels/both.toml", &hop("a-hop"));
    write(team_b.path(), ".spelaion/tunnels/both.toml", &hop("b-hop"));
    for (id, tunnel) in [
        ("mine", "mine"),
        ("only-a", "only-a"),
        ("both", "both"),
        ("none", "none"),
    ] {
        server_through(personal_dir.path(), id, tunnel);
    }
    let a = FolderRoot::new(team_a.path());
    let b = FolderRoot::new(team_b.path());
    let config = Config::load(personal_dir.path(), &[a.clone(), b.clone()]);

    assert_eq!(
        resolve(&config, "mine").unwrap().route.hops[0].host,
        "personal-hop"
    );
    // Found in one team folder, which is not trusted yet: nothing of it is used.
    let message = invalid_message(resolve(&config, "only-a").unwrap_err());
    assert!(message.contains(&a.to_string()), "{message}");
    assert!(message.contains("not trusted yet"), "{message}");
    // Several: refused, never one picked.
    let message = invalid_message(resolve(&config, "both").unwrap_err());
    assert!(message.contains("several open team folders"), "{message}");
    assert!(
        message.contains(&a.to_string()) && message.contains(&b.to_string()),
        "{message}"
    );
    let message = invalid_message(resolve(&config, "none").unwrap_err());
    assert!(
        message.contains("there is no network profile of that name"),
        "{message}"
    );
    // A team folder's own server waits for trust, as everything of the folder does.
    write(
        team_a.path(),
        ".spelaion/servers/web.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\ntunnel = \"only-a\"\n",
    );
    let config = Config::load(personal_dir.path(), std::slice::from_ref(&a));
    assert_eq!(
        config.resolve_with(
            &ConnectionKey::in_folder(a.clone(), ConnectionId::new("web")),
            &|_| None
        ),
        Err(ResolveError::Untrusted { folder: a })
    );
}

#[test]
fn every_refusal_says_why_and_names_the_profile() {
    let dir = tempfile::tempdir().unwrap();
    let cases: &[(&str, &str, &str)] = &[
        (
            "newer",
            "schema_version = 2\n[[hops]]\nhost = \"h\"\nuser = \"u\"\n",
            "newer version",
        ),
        (
            "unknown-field",
            "schema_version = 1\n[[hops]]\nhost = \"h\"\nuser = \"u\"\nforward_agent = true\n",
            "unknown field `forward_agent`",
        ),
        ("empty", "schema_version = 1\n", "at least one hop"),
        (
            "proxy-password-without-user",
            "schema_version = 1\n[proxy]\ntype = \"http\"\nhost = \"p\"\nport = 3128\npassword = { secret = \"keychain\" }\n",
            "goes with a user",
        ),
        (
            "proxy-and-command",
            "schema_version = 1\n[proxy]\ntype = \"socks5\"\nhost = \"p\"\nport = 1080\n[[hops]]\nhost = \"h\"\nuser = \"u\"\ncommand = \"ssh -W %h:%p jump\"\n",
            "cannot go through the proxy",
        ),
        (
            "proxy-type",
            "schema_version = 1\n[proxy]\ntype = \"https\"\nhost = \"p\"\nport = 1080\n",
            "unknown variant, expected",
        ),
        (
            "socks4-with-a-password",
            "schema_version = 1\n[proxy]\ntype = \"socks4\"\nhost = \"p\"\nport = 1080\nuser = \"u\"\npassword = { secret = \"prompt\" }\n",
            "a SOCKS4 proxy has no password",
        ),
        (
            "timeout",
            "schema_version = 1\nconnect_timeout = 0\n[[hops]]\nhost = \"h\"\nuser = \"u\"\n",
            "connect_timeout",
        ),
        (
            "keepalive",
            "schema_version = 1\nkeepalive_interval = 86401\n[[hops]]\nhost = \"h\"\nuser = \"u\"\n",
            "keepalive_interval",
        ),
        (
            "kubernetes-with-hops",
            "schema_version = 1\n[[hops]]\nhost = \"b\"\nuser = \"u\"\n[kubernetes]\nresource = \"svc/orders\"\n",
            "Kubernetes profile",
        ),
        (
            "ssm-and-proxy",
            "schema_version = 1\n[ssm]\ntarget = \"i-1\"\n[proxy]\ntype = \"socks5\"\nhost = \"p\"\nport = 1080\n",
            "AWS SSM and a [proxy]",
        ),
        (
            "password-as-text",
            "schema_version = 1\n[[hops]]\nhost = \"h\"\nuser = \"u\"\npassword = \"hunter2\"\n",
            "never written in a file",
        ),
        (
            "proxy-as-an-address",
            "schema_version = 1\nproxy = \"http://me:hunter2@p:3128\"\n",
            "invalid type: string, expected",
        ),
        (
            "hop-as-an-address",
            "schema_version = 1\nhops = [\"u:hunter2@h\"]\n",
            "invalid type: string, expected",
        ),
    ];
    for (name, text, _) in cases {
        write(dir.path(), &format!("tunnels/{name}.toml"), text);
        server_through(dir.path(), name, name);
    }
    let config = Config::load(dir.path(), &[]);
    let problems = config.problems();
    for (name, _, expected) in cases {
        let problem = problems
            .iter()
            .find(|problem| problem.file.ends_with(format!("{name}.toml")))
            .unwrap_or_else(|| panic!("{name}: {problems:?}"));
        assert!(problem.message.contains(expected), "{name}: {problem}");
        let shown = format!("{problem} {problem:?}");
        assert!(!shown.contains("hunter2"), "{name}: {shown}");
        // The server is held back, naming the profile's file.
        let message = invalid_message(resolve(&config, name).unwrap_err());
        assert!(
            message.contains(&format!("{name}.toml")),
            "{name}: {message}"
        );
        assert!(!message.contains("hunter2"), "{name}: {message}");
    }

    // What loads but a server cannot use: a password reference (SSH-83), a command after the
    // first hop.
    for (name, text, expected) in [
        (
            "hop-password",
            "schema_version = 1\n[[hops]]\nhost = \"h\"\nuser = \"u\"\nauth = [\"password\"]\npassword = { secret = \"keychain:repo:/another/repo/db/password\" }\n",
            "those are other entries' names",
        ),
        (
            "late-command",
            "schema_version = 1\n[[hops]]\nhost = \"a\"\nuser = \"u\"\n[[hops]]\nhost = \"b\"\nuser = \"u\"\ncommand = \"nc %h %p\"\n",
            "only the first hop can be reached by a command",
        ),
        (
            "no-auth",
            "schema_version = 1\n[[hops]]\nhost = \"a\"\nuser = \"u\"\nauth = []\n",
            "lists no way to authenticate",
        ),
    ] {
        write(dir.path(), &format!("tunnels/{name}.toml"), text);
        server_through(dir.path(), name, name);
        let config = Config::load(dir.path(), &[]);
        let message = invalid_message(resolve(&config, name).unwrap_err());
        assert!(message.contains(expected), "{name}: {message}");
    }
}

#[test]
fn a_profiles_variables_are_asked_with_the_servers_together() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "tunnels/jump.toml",
        "schema_version = 1\n[proxy]\ntype = \"http\"\nhost = \"${user.proxy}\"\nport = 3128\n[[hops]]\nhost = \"bastion\"\nuser = \"${user.name}\"\nidentity_file = \"${user.key}\"\n",
    );
    write(
        dir.path(),
        "servers/web.toml",
        "schema_version = 1\nhost = \"${user.host}\"\nuser = \"${user.name}\"\ntunnel = \"jump\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    assert_eq!(
        resolve(&config, "web").unwrap_err(),
        ResolveError::MissingVariables {
            names: vec![
                "user.host".into(),
                "user.name".into(),
                "user.proxy".into(),
                "user.key".into(),
            ]
        }
    );
    // A `tunnel` whose own variable is missing: that one is asked, and the profile is looked
    // up once it is known.
    write(
        dir.path(),
        "servers/web.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\ntunnel = \"${user.route}\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    assert_eq!(
        resolve(&config, "web").unwrap_err(),
        ResolveError::MissingVariables {
            names: vec!["user.route".into()]
        }
    );
    write(
        dir.path(),
        "user.toml",
        "[vars]\nroute = \"jump\"\nproxy = \"proxy.corp\"\nname = \"ana\"\nkey = \"keys/ana\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let resolved = resolve(&config, "web").unwrap();
    assert_eq!(resolved.route.proxy.unwrap().host, "proxy.corp");
    let hop = &resolved.route.hops[0];
    assert_eq!(hop.user, "ana");
    // A relative path in a personal profile hangs from the personal folder.
    assert_eq!(
        hop.identity_file.as_deref(),
        Some(dir.path().join("keys/ana").as_path())
    );
}

#[test]
fn a_command_is_used_as_written_and_never_holds_a_replaced_variable() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "tunnels/via-command.toml",
        "schema_version = 1\n[[hops]]\nhost = \"h\"\nuser = \"u\"\ncommand = \"ssh -W %h:%p ${user.jump}\"\n",
    );
    server_through(dir.path(), "web", "via-command");
    let config = Config::load(dir.path(), &[]);
    // `${user.jump}` is not asked for: a variable never chooses a program to run.
    let resolved = resolve(&config, "web").unwrap();
    assert_eq!(
        resolved.route.hops[0].command.as_deref(),
        Some("ssh -W %h:%p ${user.jump}")
    );
}

#[test]
fn an_empty_tunnel_or_none_is_no_profile() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "tunnels/jump.toml",
        "schema_version = 1\n[[hops]]\nhost = \"b\"\nuser = \"u\"\n",
    );
    write(
        dir.path(),
        "servers/_folder.toml",
        "schema_version = 1\ntunnel = \"jump\"\n",
    );
    write(
        dir.path(),
        "servers/direct.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\ntunnel = \"\"\nconnect_timeout = 7\n",
    );
    write(
        dir.path(),
        "servers/through.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\nconnect_timeout = 7\n",
    );
    let config = Config::load(dir.path(), &[]);
    let direct = resolve(&config, "direct").unwrap();
    assert!(direct.route.hops.is_empty() && direct.route.proxy.is_none());
    // Without a profile, the server's own network options.
    assert_eq!(direct.network.connect_timeout, 7);
    let through = resolve(&config, "through").unwrap();
    assert_eq!(through.route.hops[0].host, "b");
    // With one, the profile's: its hops share one connection's options.
    assert_eq!(through.network.connect_timeout, 15);
}

#[test]
fn a_knock_sequence_with_a_profile_that_starts_with_a_proxy_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "tunnels/proxied.toml",
        "schema_version = 1\n[proxy]\ntype = \"socks5\"\nhost = \"p\"\nport = 1080\n[[hops]]\nhost = \"b\"\nuser = \"u\"\n",
    );
    write(
        dir.path(),
        "tunnels/direct.toml",
        "schema_version = 1\n[[hops]]\nhost = \"b\"\nuser = \"u\"\n",
    );
    for (id, tunnel) in [("proxied", "proxied"), ("direct", "direct")] {
        write(
            dir.path(),
            &format!("servers/{id}.toml"),
            &format!(
                "schema_version = 1\nhost = \"h\"\nuser = \"u\"\ntunnel = \"{tunnel}\"\nknock = [{{ port = 7000 }}]\n"
            ),
        );
    }
    let config = Config::load(dir.path(), &[]);
    let message = invalid_message(resolve(&config, "proxied").unwrap_err());
    assert!(message.contains("starts with a proxy"), "{message}");
    // Through hops alone, the knocks go to the first hop.
    assert!(resolve(&config, "direct").unwrap().knock.is_some());
}

#[test]
fn a_profile_that_servers_name_is_not_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let team = tempfile::tempdir().unwrap();
    let hop = "schema_version = 1\n[[hops]]\nhost = \"b\"\nuser = \"u\"\n";
    let file = write(dir.path(), "tunnels/jump.toml", hop);
    write(dir.path(), "tunnels/unused.toml", hop);
    write(
        dir.path(),
        "servers/prod/_folder.toml",
        "schema_version = 1\ntunnel = \"jump\"\n",
    );
    write(
        dir.path(),
        "servers/prod/web.toml",
        "schema_version = 1\nhost = \"h\"\n",
    );
    // A team server that falls back to the personal profile counts too; one whose folder has
    // its own does not.
    write(
        team.path(),
        ".spelaion/servers/db.toml",
        "schema_version = 1\nhost = \"h\"\ntunnel = \"jump\"\n",
    );
    let root = FolderRoot::new(team.path());
    let config = Config::load(dir.path(), std::slice::from_ref(&root));
    let error = config.delete_personal_profile("jump").unwrap_err();
    let ProfileError::InUse { servers, .. } = &error else {
        panic!("{error}");
    };
    assert_eq!(servers.len(), 2, "{servers:?}");
    let message = error.to_string();
    assert!(message.contains("~/prod/web"), "{message}");
    assert!(message.contains("db (in"), "{message}");
    assert!(file.exists());

    write(team.path(), ".spelaion/tunnels/jump.toml", hop);
    let config = Config::load(dir.path(), std::slice::from_ref(&root));
    assert_eq!(
        config.servers_naming_profile("jump"),
        [personal("prod/web")]
    );

    assert_eq!(
        config.delete_personal_profile("unused").unwrap(),
        dir.path().join("tunnels").join("unused.toml")
    );
    assert!(matches!(
        config.delete_personal_profile("unused"),
        Err(ProfileError::NotFound { .. })
    ));
    assert!(matches!(
        config.delete_personal_profile("../escape"),
        Err(ProfileError::InvalidName { .. })
    ));
}

/// SpelaionDB's `TunnelFile` and the rest (`crates/spelaion-config/src/model.rs`, commit
/// `5ad624b`), copied as they are: it refuses a field it does not know, so a profile written
/// here must still load in it.
mod spelaiondb {
    use super::*;

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    pub struct TunnelFile {
        pub schema_version: u32,
        #[serde(default)]
        pub keepalive_interval: Option<u32>,
        #[serde(default)]
        pub keepalive_count: Option<u32>,
        #[serde(default)]
        pub connect_timeout: Option<u32>,
        #[serde(default)]
        pub proxy: Option<ProxyConfig>,
        #[serde(default)]
        pub ssm: Option<BTreeMap<String, String>>,
        #[serde(default)]
        pub kubernetes: Option<BTreeMap<String, String>>,
        #[serde(default)]
        pub before: Option<BeforeConfig>,
        #[serde(default)]
        pub hops: Vec<HopConfig>,
    }

    /// Its `BeforeConfig`, commit `73dc4d56`.
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    pub struct BeforeConfig {
        pub program: String,
        #[serde(default)]
        pub args: Vec<String>,
        #[serde(default)]
        pub timeout: Option<u32>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    pub struct ProxyConfig {
        #[serde(rename = "type")]
        pub kind: String,
        pub host: String,
        pub port: u16,
        #[serde(default)]
        pub user: Option<String>,
        #[serde(default)]
        pub password: Option<SecretSpec>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    pub struct HopConfig {
        pub host: String,
        #[serde(default)]
        pub port: Option<u16>,
        pub user: String,
        #[serde(default)]
        pub auth: Vec<String>,
        #[serde(default)]
        pub identity_file: Option<String>,
        #[serde(default)]
        pub password: Option<SecretSpec>,
        #[serde(default)]
        pub command: Option<String>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    pub struct SecretSpec {
        pub secret: String,
    }

    pub fn loads(text: &str) -> TunnelFile {
        toml::from_str(text)
            .unwrap_or_else(|error| panic!("SpelaionDB refuses it: {error}\n{text}"))
    }
}

#[test]
fn an_edited_profile_changes_only_its_lines_and_still_loads_in_spelaiondb() {
    let dir = tempfile::tempdir().unwrap();
    let original = format!("# The EU bastions, shared with the database team.\n{BASTION_EU}");
    let file = write(dir.path(), "tunnels/bastion-eu.toml", &original);
    spelaiondb::loads(&original);

    // A changed port on the second hop: that line is added, nothing else moves.
    let mut profile = parse_profile(&file, &original).unwrap();
    let mut way = profile.way_as_written();
    way.hops[1].port = Some(2222);
    profile.set_way(way);
    profile.connect_timeout = Some(30);
    save_personal_profile(dir.path(), "bastion-eu", &profile).unwrap();
    let after = fs::read_to_string(&file).unwrap();
    assert!(after.starts_with("# The EU bastions"), "{after}");
    assert!(after.contains("connect_timeout = 30\n"), "{after}");
    assert!(!after.contains("connect_timeout = 20"), "{after}");
    let loaded = spelaiondb::loads(&after);
    assert_eq!(loaded.hops[1].port, Some(2222));
    assert_eq!(loaded.hops[0].port, None);
    assert_eq!(parse_profile(&file, &after).unwrap(), profile);
    let before_lines: Vec<&str> = original.lines().collect();
    let after_lines: Vec<&str> = after.lines().collect();
    assert_eq!(after_lines.len(), before_lines.len() + 1, "{after}");

    // Saved again unchanged: the file is not touched.
    save_personal_profile(dir.path(), "bastion-eu", &profile).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), after);

    // A new profile is one SpelaionDB loads, with a password reference written inline.
    let mut new = parse_profile(&file, &after).unwrap();
    let mut way = new.way_as_written();
    way.hops[0].password = Some(spelaionssh_config::PasswordRef::new("keychain"));
    way.hops[0].auth = vec![AuthMethod::Password];
    new.set_way(way);
    let new_file = save_personal_profile(dir.path(), "eu/other", &new).unwrap();
    let text = fs::read_to_string(&new_file).unwrap();
    assert!(
        text.contains("password = { secret = \"keychain\" }"),
        "{text}"
    );
    assert!(text.contains("[[hops]]"), "{text}");
    spelaiondb::loads(&text);
    assert_eq!(parse_profile(&new_file, &text).unwrap(), new);

    // Its proxy made SOCKS4: that line changes, the user id is added, and it still loads there.
    let mut socks4 = profile.clone();
    let mut way = socks4.way_as_written();
    let proxy = way.proxy.as_mut().unwrap();
    proxy.kind = ProfileProxyKind::Socks4;
    proxy.user = Some("ops".into());
    socks4.set_way(way.clone());
    save_personal_profile(dir.path(), "bastion-eu", &socks4).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(
        text,
        after
            .replace("type = \"socks5\"", "type = \"socks4\"")
            .replace("port = 1080\n", "port = 1080\nuser = \"ops\"\n")
    );
    assert_eq!(spelaiondb::loads(&text).proxy.unwrap().kind, "socks4");
    // With a password it is refused, as SpelaionDB refuses it, and the file stays as it was.
    way.proxy.as_mut().unwrap().password = Some(PasswordRef::new("keychain"));
    socks4.set_way(way);
    assert!(matches!(
        save_personal_profile(dir.path(), "bastion-eu", &socks4),
        Err(ProfileError::Invalid(ProfileProblem::Socks4Password))
    ));
    assert_eq!(fs::read_to_string(&file).unwrap(), text);

    // A file that does not load is never rewritten.
    let broken = write(
        dir.path(),
        "tunnels/broken.toml",
        "schema_version = 1\n[[hops]\n",
    );
    assert!(matches!(
        save_personal_profile(dir.path(), "broken", &profile),
        Err(ProfileError::Refused(_))
    ));
    assert_eq!(
        fs::read_to_string(&broken).unwrap(),
        "schema_version = 1\n[[hops]\n"
    );
}

/// The editor has no field for a profile's program: an edit of the rest keeps it, with its
/// comments, and the file still loads in SpelaionDB.
#[test]
fn an_edited_profile_keeps_the_program_it_needs_first() {
    let dir = tempfile::tempdir().unwrap();
    let original = include_str!("fixtures/spelaiondb/tunnels/vpn-then-bastion.toml");
    let file = write(dir.path(), "tunnels/vpn.toml", original);
    let mut profile = parse_profile(&file, original).unwrap();
    let mut way = profile.way_as_written();
    way.hops[0].host = "bastion2".into();
    profile.set_way(way);
    save_personal_profile(dir.path(), "vpn", &profile).unwrap();
    let after = fs::read_to_string(&file).unwrap();
    assert_eq!(
        after,
        original.replace("host = \"bastion\"", "host = \"bastion2\"") + "auth = [\"agent\"]\n"
    );
    let before = spelaiondb::loads(&after).before.unwrap();
    assert_eq!(before.args, ["up", "--accept-routes"]);

    // One that would not load is refused with its reason, which the window words.
    for (wrong, why) in [
        (
            ProfileBefore {
                program: "./vpn".into(),
                ..ProfileBefore::default()
            },
            BeforeProblem::Relative,
        ),
        (
            ProfileBefore {
                program: "vpn".into(),
                args: vec!["a\nb".into()],
                timeout: None,
            },
            BeforeProblem::HiddenCharacters {
                text: BeforeText::Args,
            },
        ),
        (
            ProfileBefore {
                program: "vpn".into(),
                args: vec!["${env:HOME}".into()],
                timeout: None,
            },
            BeforeProblem::OtherVariable {
                text: BeforeText::Args,
            },
        ),
        (
            ProfileBefore {
                program: "vpn".into(),
                args: Vec::new(),
                timeout: Some(601),
            },
            BeforeProblem::Timeout { max: 600 },
        ),
    ] {
        profile.before = Some(wrong);
        match save_personal_profile(dir.path(), "vpn", &profile) {
            Err(ProfileError::Invalid(ProfileProblem::Before(problem))) => assert_eq!(problem, why),
            other => panic!("{why:?}: {other:?}"),
        }
        assert_eq!(fs::read_to_string(&file).unwrap(), after);
    }
}

#[test]
fn the_editor_lists_the_personal_profiles_and_tests_one_as_a_route_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "tunnels/bastion-eu.toml", BASTION_EU);
    write(
        dir.path(),
        "tunnels/eu/broken.toml",
        "schema_version = 1\nhops = 3\n",
    );
    let config = Config::load(dir.path(), &[]);

    let listed = config.personal_profiles();
    let names: Vec<&str> = listed.iter().map(|profile| profile.name.as_str()).collect();
    assert_eq!(names, ["bastion-eu", "eu/broken"]);
    assert!(listed[0].state.is_ok());
    assert!(
        listed[1].state.is_err(),
        "a profile that does not load says so"
    );
    let bastion = config.personal_profile("bastion-eu").unwrap();
    assert_eq!(bastion.way_to_open().unwrap().hops.len(), 2);
    assert!(config.personal_profile("eu/broken").is_none());

    // Every missing variable together, before anything else.
    match config.resolve_personal_profile_with("bastion-eu", &|_| None) {
        Err(ProfileResolveError::MissingVariables { names }) => assert_eq!(names, ["user.name"]),
        other => panic!("expected the missing variable, got {other:?}"),
    }
    write(dir.path(), "user.toml", "[vars]\nname = \"ana\"\n");
    let config = Config::load(dir.path(), &[]);
    let (route, network) = config
        .resolve_personal_profile_with("bastion-eu", &|_| None)
        .unwrap();
    assert_eq!(route.proxy.unwrap().host, "proxy.corp.example");
    let users: Vec<&str> = route.hops.iter().map(|hop| hop.user.as_str()).collect();
    assert_eq!(users, ["ana", "ana"]);
    assert_eq!(network.connect_timeout, 20);

    assert!(matches!(
        config.resolve_personal_profile_with("nowhere", &|_| None),
        Err(ProfileResolveError::NotFound { .. })
    ));
    assert!(matches!(
        config.resolve_personal_profile_with("eu/broken", &|_| None),
        Err(ProfileResolveError::Invalid { .. })
    ));
}
