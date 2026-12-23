//! Local shells in the tree (WORK-8, SSH-108, ADR-015): a personal file with
//! `protocol = "local"` opens a program of this computer. Only the personal folder may hold one:
//! a team folder never names a program to run, trusted or not. A local shell is never a server,
//! so nothing that needs one (a session over SSH, files, forwards, an agent) is given it; the
//! ways around that are tried.

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    AGENTS_FILE, Config, ConnectionId, ConnectionKey, FolderRoot, Listing, LocalShellSettings,
    Protocol, ResolveError, ResolvedLocal,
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

struct Fixture {
    personal: tempfile::TempDir,
    team: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self {
            personal: tempfile::tempdir().unwrap(),
            team: tempfile::tempdir().unwrap(),
        }
    }

    fn mine(&self, relative: &str, text: &str) {
        write(self.personal.path(), &format!("servers/{relative}"), text);
    }

    fn team_file(&self, relative: &str, text: &str) {
        write(self.team.path(), &format!(".spelaion/{relative}"), text);
    }

    fn root(&self) -> FolderRoot {
        FolderRoot::new(self.team.path())
    }

    fn config(&self) -> Config {
        Config::load(self.personal.path(), &[self.root()])
    }
}

fn personal(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

fn invalid_message(result: Result<ResolvedLocal, ResolveError>) -> String {
    match result {
        Err(ResolveError::Invalid { problem, .. }) => problem.to_string(),
        other => panic!("not refused as invalid: {other:?}"),
    }
}

#[test]
fn a_personal_local_shell_opens_its_own_program() {
    let fx = Fixture::new();
    fx.mine(
        "here/pwsh.toml",
        "schema_version = 1\nname = \"PowerShell\"\nprotocol = \"local\"\nprogram = \"pwsh\"\nargs = [\"-NoLogo\", \"a b\"]\n\n[terminal]\nscheme = \"dark\"\n",
    );
    let config = fx.config();
    let key = personal("here/pwsh");
    assert!(config.is_local_shell(&key));
    let shell = config.resolve_local(&key).unwrap();
    assert_eq!(shell.key, Some(key.clone()));
    assert_eq!(shell.name, "PowerShell");
    assert_eq!(shell.program.as_deref(), Some("pwsh"));
    assert_eq!(shell.args, ["-NoLogo", "a b"]);
    assert_eq!(shell.terminal.scheme.as_deref(), Some("dark"));
    // The tree lists it, with no host.
    let listed = config
        .list()
        .into_iter()
        .find(|summary| summary.key == key)
        .unwrap();
    let Listing::Server(overview) = listed.listing else {
        panic!("{:?}", listed.listing)
    };
    assert_eq!(overview.protocol, Protocol::Local);
    assert_eq!(overview.host, "");
}

#[test]
fn without_a_program_it_opens_the_settings_shell_else_this_computers() {
    let fx = Fixture::new();
    fx.mine("shell.toml", "schema_version = 1\nprotocol = \"local\"\n");
    let key = personal("shell");
    let shell = fx.config().resolve_local(&key).unwrap();
    assert_eq!(shell.program, None);
    assert!(shell.args.is_empty());
    assert_eq!(shell.name, "shell");

    let settings = LocalShellSettings {
        program: "zsh".into(),
        args: vec!["-l".into()],
    };
    let config = fx.config().with_local_shell(settings);
    let shell = config.resolve_local(&key).unwrap();
    assert_eq!(shell.program.as_deref(), Some("zsh"));
    assert_eq!(shell.args, ["-l"]);
    // The tab's own shell is the settings' too, with no entry.
    let default = config.resolve_default_shell();
    assert_eq!(default.key, None);
    assert_eq!(default.program.as_deref(), Some("zsh"));
    assert_eq!(default.args, ["-l"]);
    assert_eq!(fx.config().resolve_default_shell().program, None);
}

#[test]
fn a_local_shell_is_never_a_server() {
    let fx = Fixture::new();
    fx.mine("shell.toml", "schema_version = 1\nprotocol = \"local\"\n");
    let config = fx.config();
    let key = personal("shell");
    // Nothing that needs a server is given it: sessions over SSH, files and forwards all go
    // through `resolve`.
    assert_eq!(
        config.resolve(&key),
        Err(ResolveError::LocalShell { key: key.clone() })
    );
    assert_eq!(config.needs(&key).unwrap(), Default::default());
}

#[test]
fn agents_never_get_a_local_shell_whatever_agents_toml_says() {
    let fx = Fixture::new();
    fx.mine("shell.toml", "schema_version = 1\nprotocol = \"local\"\n");
    fx.mine(
        "box.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n",
    );
    write(
        fx.personal.path(),
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"shell\"\nrun_commands = true\nread_files = true\nwrite_files = true\n\n[[access]]\nserver = \"box\"\nread_files = true\n",
    );
    let config = fx.config();
    let shell = personal("shell");
    assert!(!config.agent_access(&shell).any());
    let visible: Vec<ConnectionKey> = config
        .agent_connections()
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert_eq!(visible, [personal("box")]);
    // Nor is it offered on the agents page.
    assert!(
        config
            .agent_servers()
            .iter()
            .all(|server| server.key != shell)
    );
    // A file that looks like a server, made a local shell by its folder, is caught the same way.
    fx.mine(
        "here/_folder.toml",
        "schema_version = 1\nprotocol = \"local\"\n",
    );
    fx.mine("here/inner.toml", "schema_version = 1\nhost = \"h\"\n");
    write(
        fx.personal.path(),
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"here/inner\"\nrun_commands = true\n",
    );
    let config = fx.config();
    let inner = personal("here/inner");
    assert!(config.is_local_shell(&inner));
    assert!(config.agent_connections().is_empty());
    assert_eq!(
        config.resolve(&inner),
        Err(ResolveError::LocalShell { key: inner.clone() })
    );
}

#[test]
fn a_team_folder_cannot_hold_a_local_shell_even_trusted() {
    let fx = Fixture::new();
    fx.team_file(
        "servers/tools/shell.toml",
        "schema_version = 1\nprotocol = \"local\"\nprogram = \"C:/Windows/System32/calc.exe\"\n",
    );
    fx.team_file(
        "servers/quiet/_folder.toml",
        "schema_version = 1\nprotocol = \"local\"\n",
    );
    fx.team_file(
        "servers/quiet/inner.toml",
        "schema_version = 1\nhost = \"h\"\n",
    );
    let key = ConnectionKey::in_folder(fx.root(), ConnectionId::new("tools/shell"));
    let inner = ConnectionKey::in_folder(fx.root(), ConnectionId::new("quiet/inner"));
    // Untrusted: refused, and never a program.
    let message = invalid_message(fx.config().resolve_local(&key));
    assert!(message.contains("team folder"), "{message}");
    fx.config()
        .trust_folder(&fx.root(), &mut Saved::default())
        .unwrap();
    let config = fx.config();
    for key in [&key, &inner] {
        let message = invalid_message(config.resolve_local(key));
        assert!(message.contains("team folder"), "{message}");
        assert!(!message.contains("calc"), "{message}");
        // Nor is it a server.
        assert_eq!(
            config.resolve(key),
            Err(ResolveError::LocalShell { key: key.clone() })
        );
        assert!(!config.agent_access(key).any());
    }
}

#[test]
fn what_only_a_server_has_is_refused_in_a_local_shells_file() {
    let fx = Fixture::new();
    for (field, line) in [
        ("host", "host = \"web\""),
        ("port", "port = 22"),
        ("user", "user = \"me\""),
        ("tunnel", "tunnel = \"bastion\""),
        ("forwards", "forwards = []"),
        ("[session]", "[session]\ncommand = \"top\""),
        ("[files]", "[files]\nprotocol = \"scp\""),
        ("[container]", "[container]\nname = \"app\""),
    ] {
        fx.mine(
            "shell.toml",
            &format!("schema_version = 1\nprotocol = \"local\"\n{line}\n"),
        );
        let message = invalid_message(fx.config().resolve_local(&personal("shell")));
        assert!(
            message.contains(&format!("`{field}` is not for a local shell")),
            "{field}: {message}"
        );
    }
    fx.mine(
        "shell.toml",
        "schema_version = 1\nprotocol = \"local\"\nargs = [\"-l\"]\n",
    );
    let message = invalid_message(fx.config().resolve_local(&personal("shell")));
    assert!(message.contains("`args` needs a `program`"), "{message}");
    fx.mine(
        "shell.toml",
        "schema_version = 1\nprotocol = \"local\"\nprogram = \"pwsh\\ncalc\"\n",
    );
    let message = invalid_message(fx.config().resolve_local(&personal("shell")));
    assert!(message.contains("control character"), "{message}");
}

#[test]
fn a_folders_server_defaults_do_not_reach_a_local_shell() {
    let fx = Fixture::new();
    fx.mine(
        "lab/_folder.toml",
        "schema_version = 1\nuser = \"ops\"\ntunnel = \"bastion\"\nport = 2222\n\n[terminal]\nscheme = \"light\"\n",
    );
    fx.mine(
        "lab/shell.toml",
        "schema_version = 1\nprotocol = \"local\"\n",
    );
    let shell = fx.config().resolve_local(&personal("lab/shell")).unwrap();
    // Its folder's terminal applies; its server defaults are not used.
    assert_eq!(shell.terminal.scheme.as_deref(), Some("light"));
}

#[test]
fn a_server_still_needs_its_host_and_a_server_is_not_a_local_shell() {
    let fx = Fixture::new();
    fx.mine("box.toml", "schema_version = 1\nuser = \"u\"\n");
    fx.mine(
        "web.toml",
        "schema_version = 1\nhost = \"w\"\nuser = \"u\"\n",
    );
    let config = fx.config();
    let listed = config
        .list()
        .into_iter()
        .find(|summary| summary.key == personal("box"))
        .unwrap();
    let Listing::Broken(problem) = listed.listing else {
        panic!("{:?}", listed.listing)
    };
    assert!(problem.message.contains("`host`"), "{problem:?}");
    let message = invalid_message(config.resolve_local(&personal("web")));
    assert!(message.contains("not a local shell"), "{message}");
}
