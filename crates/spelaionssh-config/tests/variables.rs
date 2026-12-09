//! Per-person variables (ADR-017): `${user.<name>}` from `user.toml`, `${env:<NAME>}`, `$$`;
//! the missing ones together, before anything else; and `user.toml` edited as SpelaionDB's.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, Listing, ProblemKind, ResolveError, ResolvedConnection,
    ResolvedEndpoint, USER_FILE, UserFileError, set_user_variables,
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

fn invalid_message(error: ResolveError) -> String {
    match error {
        ResolveError::Invalid { problem, .. } => problem.to_string(),
        other => panic!("expected Invalid, got {other:?}"),
    }
}

/// An environment with only `pairs`; asking for anything else is a failure of the test.
fn environment(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    move |name| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    }
}

fn no_environment(name: &str) -> Option<String> {
    panic!("${{env:{name}}} was read");
}

fn resolve(config: &Config, id: &str) -> Result<ResolvedConnection, ResolveError> {
    config.resolve_with(&personal(id), &environment(&[("REGION", "eu")]))
}

fn ssh(resolved: &ResolvedConnection) -> &spelaionssh_config::ResolvedHop {
    match &resolved.endpoint {
        ResolvedEndpoint::Ssh { server } => server,
        ResolvedEndpoint::Telnet { .. } => panic!("not SSH"),
    }
}

const USER: &str = "schema_version = 1\n\n[vars]\nname = \"ana\"\nhost = \"web-1\"\nkey = \"/keys/ana\"\nterm = \"vt220\"\ncharset = \"iso-8859-1\"\napp = \"app\"\nlang = \"C.UTF-8\"\nregion = \"eu\"\nlabel = \"Web\"\n";

#[test]
fn a_variable_is_replaced_in_each_field() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), USER_FILE, USER);
    write(
        dir.path(),
        "servers/web.toml",
        r#"schema_version = 1
name = "${user.label} (${env:REGION})"
host = "${user.host}.${user.region}.internal"
user = "${user.name}"
identity_file = "${user.key}"
port = 2222

[terminal]
type = "${user.term}"
encoding = "${user.charset}"

[session]
command = "sudo -iu ${user.app}"
start_directory = "/srv/${user.app}"
env = { LANG = "${user.lang}", COST = "$$5" }
"#,
    );
    let config = Config::load(dir.path(), &[]);
    let resolved = resolve(&config, "web").unwrap();
    assert_eq!(resolved.name, "Web (eu)");
    let server = ssh(&resolved);
    assert_eq!(server.host, "web-1.eu.internal");
    assert_eq!(server.user, "ana");
    assert_eq!(
        server.identity_file.as_deref(),
        Some(Path::new("/keys/ana"))
    );
    assert_eq!(resolved.terminal.term_type, "vt220");
    assert_eq!(resolved.terminal.encoding, "iso-8859-1");
    assert_eq!(resolved.session.command.as_deref(), Some("sudo -iu app"));
    assert_eq!(
        resolved.session.start_directory.as_deref(),
        Some("/srv/app")
    );
    assert_eq!(
        resolved.session.env,
        [("LANG", "C.UTF-8"), ("COST", "$5")].map(|(k, v)| (k.to_owned(), v.to_owned()))
    );

    // `env` and `tunnel` are replaced too, before what reads them refuses (SSH-116, SSH-33).
    write(
        dir.path(),
        "servers/typed.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\nenv = \"${user.region}-prod\"\ntunnel = \"bastion-${env:REGION}\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let message = invalid_message(resolve(&config, "typed").unwrap_err());
    assert!(message.contains("`env = \"eu-prod\"`"), "{message}");
    assert!(message.contains("`tunnel = \"bastion-eu\"`"), "{message}");

    // And in a folder file's values.
    write(
        dir.path(),
        "servers/prod/_folder.toml",
        "schema_version = 1\nuser = \"${user.name}\"\n[session]\nenv = { REGION = \"${env:REGION}\" }\n",
    );
    write(
        dir.path(),
        "servers/prod/db.toml",
        "schema_version = 1\nhost = \"db\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let resolved = resolve(&config, "prod/db").unwrap();
    assert_eq!(ssh(&resolved).user, "ana");
    assert_eq!(
        resolved.session.env,
        [("REGION".to_owned(), "eu".to_owned())]
    );
}

#[test]
fn the_tree_shows_values_as_written() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), USER_FILE, USER);
    write(
        dir.path(),
        "servers/web.toml",
        "schema_version = 1\nhost = \"${user.host}\"\nuser = \"${user.name}\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let Listing::Server(overview) = &config.list()[0].listing else {
        panic!("broken");
    };
    assert_eq!(overview.host, "${user.host}");
    let inherited = config.inherited(&personal("web")).unwrap();
    assert_eq!(inherited.server().user.as_deref(), Some("${user.name}"));
}

#[test]
fn every_missing_value_is_named_together_before_anything_else() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        USER_FILE,
        "schema_version = 1\n[vars]\nname = \"ana\"\nblank = \"  \"\n",
    );
    write(
        dir.path(),
        "servers/lab/_folder.toml",
        "schema_version = 1\n[session]\nenv = { A = \"${user.from_folder}\" }\n",
    );
    // Missing values in several fields, one of them twice, an empty one, a malformed variable
    // and an unset environment variable, and a port that is not valid: only the missing
    // values are returned, all of them, in the order of the fields.
    write(
        dir.path(),
        "servers/lab/web.toml",
        r#"schema_version = 1
host = "${user.host}"
user = "${user.name}-${user.suffix}"
identity_file = "${user.host}"
port = 0

[terminal]
type = "${user.blank}"
encoding = "${broken"

[session]
command = "${env:NOT_SET}"
"#,
    );
    let config = Config::load(dir.path(), &[]);
    let error = config
        .resolve_with(&personal("lab/web"), &environment(&[]))
        .unwrap_err();
    assert_eq!(
        error,
        ResolveError::MissingVariables {
            names: vec![
                "user.host".into(),
                "user.suffix".into(),
                "user.blank".into(),
                "user.from_folder".into(),
            ]
        }
    );
    assert_eq!(
        error.to_string(),
        "these values are missing: user.host, user.suffix, user.blank, user.from_folder"
    );

    // Given, the next refusal is the rest, together.
    let mut values = BTreeMap::new();
    for name in ["host", "suffix", "blank", "from_folder"] {
        values.insert(name.to_owned(), format!("v-{name}"));
    }
    set_user_variables(dir.path(), &values).unwrap();
    let config = Config::load(dir.path(), &[]);
    let message = invalid_message(
        config
            .resolve_with(&personal("lab/web"), &environment(&[]))
            .unwrap_err(),
    );
    for part in [
        "`terminal.encoding`: a `${` is not closed",
        "`session.command` names `${env:NOT_SET}`, and the app's environment has no NOT_SET",
    ] {
        assert!(message.contains(part), "{part} in {message}");
    }
}

#[test]
fn a_malformed_variable_is_invalid_and_names_its_field() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), USER_FILE, USER);
    for (id, value, expected) in [
        ("unclosed", "${user.name", "is not closed"),
        ("unknown", "${name}", "is not a variable"),
        ("empty", "${user.}", "no valid name"),
        ("spaced", "${user.a b}", "no valid name"),
        ("env-empty", "${env:}", "no valid name"),
    ] {
        write(
            dir.path(),
            &format!("servers/{id}.toml"),
            &format!("schema_version = 1\nhost = \"h\"\nuser = \"{value}\"\n"),
        );
        let config = Config::load(dir.path(), &[]);
        let message = invalid_message(resolve(&config, id).unwrap_err());
        assert!(message.contains("`user`: "), "{id}: {message}");
        assert!(message.contains(expected), "{id}: {message}");
    }
}

#[test]
fn an_environment_variable_comes_from_the_apps_environment() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/web.toml",
        "schema_version = 1\nhost = \"web.${env:REGION}\"\nuser = \"${env:LOGIN}\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let resolved = config
        .resolve_with(
            &personal("web"),
            &environment(&[("REGION", "eu"), ("LOGIN", "ana")]),
        )
        .unwrap();
    assert_eq!(
        (ssh(&resolved).host.as_str(), ssh(&resolved).user.as_str()),
        ("web.eu", "ana")
    );
    // Unset or empty, it is not a per-person value to ask for: the server is invalid.
    for pairs in [
        &[("REGION", "eu")][..],
        &[("REGION", "eu"), ("LOGIN", "")][..],
    ] {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let lookup = move |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        };
        let message = invalid_message(config.resolve_with(&personal("web"), &lookup).unwrap_err());
        assert!(message.contains("has no LOGIN"), "{message}");
    }
}

#[test]
fn a_value_is_replaced_once_and_never_read_again_as_a_variable() {
    let dir = tempfile::tempdir().unwrap();
    // A value that looks like a variable is sent as it is: the environment is never asked.
    write(
        dir.path(),
        USER_FILE,
        "[vars]\nname = \"${env:SECRET}\"\ndollar = \"$$\"\n",
    );
    write(
        dir.path(),
        "servers/web.toml",
        "schema_version = 1\nhost = \"h$\"\nuser = \"${user.name}${user.dollar}\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let resolved = config
        .resolve_with(&personal("web"), &no_environment)
        .unwrap();
    assert_eq!(ssh(&resolved).user, "${env:SECRET}$$");
    // A `$` not followed by `{` or `$` is itself, as SpelaionDB reads it.
    assert_eq!(ssh(&resolved).host, "h$");
}

#[test]
fn a_variable_never_chooses_what_a_secret_reference_names() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), USER_FILE, USER);
    // A reference is read as written: its variables are not replaced, so not even missing, and
    // a command is never chosen by a value of `user.toml` or the environment.
    for (id, reference, command) in [
        ("missing", "cmd:${user.not_given}", "${user.not_given}"),
        ("given", "cmd:${user.app}", "${user.app}"),
    ] {
        write(
            dir.path(),
            &format!("servers/{id}.toml"),
            &format!(
                "schema_version = 1\nhost = \"h\"\nuser = \"u\"\npassword = {{ secret = \"{reference}\" }}\n"
            ),
        );
        let config = Config::load(dir.path(), &[]);
        let resolved = config
            .resolve_with(&personal(id), &no_environment)
            .unwrap_or_else(|error| panic!("{id}: {error}"));
        let ResolvedEndpoint::Ssh { server } = resolved.endpoint else {
            panic!("not SSH");
        };
        assert_eq!(
            server.password,
            Some(spelaionssh_config::SecretRef::Command {
                command: command.into()
            }),
            "{id}"
        );
    }
    // And a variable is not a reference at all.
    write(
        dir.path(),
        "servers/env.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\npassword = { secret = \"${env:REGION}\" }\n",
    );
    let config = Config::load(dir.path(), &[]);
    let message = invalid_message(
        config
            .resolve_with(&personal("env"), &no_environment)
            .unwrap_err(),
    );
    assert!(message.contains("not a secret reference"), "{message}");
}

#[test]
fn a_user_toml_that_does_not_load_holds_back_only_what_names_a_user_value() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/needs.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"${user.name}\"\n",
    );
    write(
        dir.path(),
        "servers/plain.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n",
    );
    for (text, kind) in [
        ("[vars]\nname = 5\n", ProblemKind::Invalid),
        ("vars = \"ana\"\n", ProblemKind::Invalid),
        ("[vars\n", ProblemKind::Invalid),
        (
            "schema_version = 2\n[vars]\nname = \"ana\"\n",
            ProblemKind::NewerVersion { found: 2 },
        ),
    ] {
        let user = write(dir.path(), USER_FILE, text);
        let config = Config::load(dir.path(), &[]);
        assert_eq!(config.user_variables(), None, "{text}");
        let problems = config.problems();
        assert_eq!(problems.len(), 1, "{text}: {problems:?}");
        assert_eq!(problems[0].file, user);
        assert_eq!(problems[0].kind, kind, "{text}");
        // Never asked as missing (writing it would lose the file): the file is named.
        let message = invalid_message(resolve(&config, "needs").unwrap_err());
        assert!(message.contains(USER_FILE), "{text}: {message}");
        assert!(resolve(&config, "plain").is_ok(), "{text}");
        // And nothing is written over it.
        let values = BTreeMap::from([("name".to_owned(), "ana".to_owned())]);
        assert!(
            matches!(
                set_user_variables(dir.path(), &values),
                Err(UserFileError::Refused(_))
            ),
            "{text}"
        );
        assert_eq!(fs::read_to_string(&user).unwrap(), text);
    }
    // A value that is not text is named, never repeated.
    write(dir.path(), USER_FILE, "[vars]\nname = 4815162342\n");
    let problems = Config::load(dir.path(), &[]).problems();
    let shown = format!("{problems:?}");
    assert!(!shown.contains("4815162342"), "{shown}");
}

/// SpelaionDB's `UserFile` (`crates/spelaion-config/src/model.rs`, at its commit `b45fb1a`):
/// it refuses a field it does not know, so a file written here must still load in it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct SpelaionDbUserFile {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    vars: BTreeMap<String, String>,
    #[serde(default)]
    tunnels: SpelaionDbTunnels,
    #[serde(default)]
    masking: SpelaionDbMasking,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct SpelaionDbTunnels {
    port_min: Option<u16>,
    port_max: Option<u16>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct SpelaionDbMasking {
    #[serde(default)]
    always: Vec<String>,
}

/// A `user.toml` as SpelaionDB writes and people edit it: comments, its own tables.
const SPELAIONDB_USER: &str = r#"# My values for the team's files.
schema_version = 1

[vars]
db_user = "pablo"   # the database login
region = "eu"

# Tunnels take ports from this range.
[tunnels]
port_min = 40000
port_max = 40100

[masking]
always = ["*.email", "*.ssn"]
"#;

fn spelaiondb_loads(text: &str) -> SpelaionDbUserFile {
    toml::from_str(text).unwrap_or_else(|error| panic!("SpelaionDB refuses it: {error}\n{text}"))
}

#[test]
fn setting_a_value_changes_only_its_line() {
    let dir = tempfile::tempdir().unwrap();
    let file = write(dir.path(), USER_FILE, SPELAIONDB_USER);
    spelaiondb_loads(SPELAIONDB_USER);

    // A changed value: that line, its comment kept.
    let values = BTreeMap::from([("db_user".to_owned(), " ana ".to_owned())]);
    assert_eq!(set_user_variables(dir.path(), &values).unwrap(), file);
    let after = fs::read_to_string(&file).unwrap();
    assert_eq!(
        after,
        SPELAIONDB_USER.replace("db_user = \"pablo\"", "db_user = \"ana\"")
    );
    assert_eq!(spelaiondb_loads(&after).vars["db_user"], "ana");

    // A new value: one line more, in `[vars]`, the rest as it was.
    let values = BTreeMap::from([("name".to_owned(), "ana".to_owned())]);
    set_user_variables(dir.path(), &values).unwrap();
    let added = fs::read_to_string(&file).unwrap();
    let before: Vec<&str> = after.lines().collect();
    let mut lines: Vec<&str> = added.lines().collect();
    let at = lines.iter().position(|l| *l == "name = \"ana\"").unwrap();
    assert!(at < lines.iter().position(|l| *l == "[tunnels]").unwrap());
    lines.remove(at);
    assert_eq!(lines, before);
    let loaded = spelaiondb_loads(&added);
    assert_eq!(loaded.vars.len(), 3);

    // The same value again: the file is not touched.
    set_user_variables(dir.path(), &values).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), added);

    // And this program reads what it wrote.
    let config = Config::load(dir.path(), &[]);
    assert_eq!(
        config
            .user_variables()
            .unwrap()
            .get("name")
            .map(String::as_str),
        Some("ana")
    );
}

#[test]
fn a_new_user_toml_is_one_spelaiondb_loads() {
    let dir = tempfile::tempdir().unwrap();
    let personal_dir = dir.path().join("spelaion");
    let values = BTreeMap::from([
        ("name".to_owned(), "ana".to_owned()),
        ("deploy_key".to_owned(), "~/.ssh/deploy_ed25519".to_owned()),
    ]);
    let file = set_user_variables(&personal_dir, &values).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(
        text,
        "schema_version = 1\n\n[vars]\ndeploy_key = \"~/.ssh/deploy_ed25519\"\nname = \"ana\"\n"
    );
    let loaded = spelaiondb_loads(&text);
    assert_eq!(loaded.schema_version, 1);
    assert_eq!(loaded.vars, values);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn an_inline_vars_table_is_edited_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let file = write(
        dir.path(),
        USER_FILE,
        "vars = { name = \"pablo\" }\n\n[tunnels]\nport_min = 1\nport_max = 2\n",
    );
    let values = BTreeMap::from([("region".to_owned(), "eu".to_owned())]);
    set_user_variables(dir.path(), &values).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.starts_with("vars = { name = \"pablo\", region = \"eu\" }\n"),
        "{text}"
    );
    spelaiondb_loads(&text);
}

#[test]
fn a_name_or_value_that_cannot_be_written_is_refused_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let file = write(dir.path(), USER_FILE, SPELAIONDB_USER);
    for (name, value) in [
        ("bad name", "x"),
        ("a/b", "x"),
        ("", "x"),
        ("ñame", "x"),
        ("name", ""),
        ("name", "   "),
    ] {
        let values = BTreeMap::from([(name.to_owned(), value.to_owned())]);
        let error = set_user_variables(dir.path(), &values).unwrap_err();
        assert!(
            matches!(
                error,
                UserFileError::InvalidName { .. } | UserFileError::EmptyValue { .. }
            ),
            "{name:?} = {value:?}: {error}"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), SPELAIONDB_USER);
    }
}
