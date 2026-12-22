//! Environment types (ADR-017): a server's `env` resolved into `Environment` from the
//! built-in types and the shared `connection-types.toml`, and what asks first.

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    BuiltInType, CONNECTION_TYPES_FILE, Config, ConnectionId, ConnectionKey, Environment,
    EnvironmentName, FolderRoot, ProblemKind, ResolveError, ResolvedConnection, Tone,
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

fn personal(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

fn invalid_message(error: ResolveError) -> String {
    match error {
        ResolveError::Invalid { problem, .. } => problem.to_string(),
        other => panic!("expected Invalid, got {other:?}"),
    }
}

/// A personal server `id` whose `env` is `label`.
fn typed(root: &Path, id: &str, label: &str) {
    write(
        root,
        &format!("servers/{id}.toml"),
        &format!("schema_version = 1\nhost = \"h\"\nuser = \"u\"\nenv = \"{label}\"\n"),
    );
}

fn resolve(config: &Config, id: &str) -> Result<ResolvedConnection, ResolveError> {
    config.resolve_with(&personal(id), &|_| None)
}

fn environment(config: &Config, id: &str) -> Environment {
    resolve(config, id)
        .unwrap_or_else(|error| panic!("{id}: {error}"))
        .environment
        .unwrap_or_else(|| panic!("{id}: no environment"))
}

#[test]
fn the_built_in_types_resolve_with_no_file() {
    let dir = tempfile::tempdir().unwrap();
    for (id, label) in [
        ("dev", "dev"),
        ("test", "test"),
        ("prod", "prod"),
        ("alias", "production"),
        ("cased", " Prod "),
    ] {
        typed(dir.path(), id, label);
    }
    write(
        dir.path(),
        "servers/untyped.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let expect = |id: &str, kind: BuiltInType, tone: Tone, guarded: bool| Environment {
        id: id.into(),
        name: EnvironmentName::BuiltIn { id: kind },
        tone,
        guarded,
    };
    assert_eq!(
        environment(&config, "dev"),
        expect("dev", BuiltInType::Dev, Tone::Green, false)
    );
    assert_eq!(
        environment(&config, "test"),
        expect("test", BuiltInType::Test, Tone::Amber, false)
    );
    for id in ["prod", "alias", "cased"] {
        assert_eq!(
            environment(&config, id),
            expect("prod", BuiltInType::Prod, Tone::Red, true),
            "{id}"
        );
        assert!(resolve(&config, id).unwrap().guarded(), "{id}");
    }
    assert!(!resolve(&config, "dev").unwrap().guarded());
    let untyped = resolve(&config, "untyped").unwrap();
    assert_eq!(untyped.environment, None);
    assert!(!untyped.guarded());
}

#[test]
fn a_personal_file_renames_a_type_and_adds_others() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        CONNECTION_TYPES_FILE,
        "schema_version = 1\n\n[types.prod]\nname = \"Prod EU\"\ntone = \"amber\"\n\n[types.staging]\nname = \"Staging\"\ntone = \"blue\"\n\n[types.payments]\nconfirm_execution = true\n\n[types.ledger]\nconfirm_data_changes = true\ntone = \"red\"\n",
    );
    for (id, label) in [
        ("prod", "prod"),
        ("staging", "staging"),
        ("payments", "Payments"),
        ("ledger", "ledger"),
    ] {
        typed(dir.path(), id, label);
    }
    let config = Config::load(dir.path(), &[]);
    assert!(config.problems().is_empty(), "{:?}", config.problems());

    // Renamed and recolored, Production still asks first: its safeguard is built in.
    let prod = environment(&config, "prod");
    assert_eq!(
        (prod.name.english(), prod.tone, prod.guarded),
        ("Prod EU", Tone::Amber, true)
    );
    // Added, with no safeguard: shown, and asks nothing, whatever its color.
    let staging = environment(&config, "staging");
    assert_eq!(
        (
            staging.id.as_str(),
            staging.name.english(),
            staging.tone,
            staging.guarded
        ),
        ("staging", "Staging", Tone::Blue, false)
    );
    // A type that asks before running, or before changing data, is guarded; with no name its
    // name is its id, and with no tone it is neutral.
    let payments = resolve(&config, "payments").unwrap();
    assert!(payments.guarded());
    let payments = payments.environment.unwrap();
    assert_eq!(
        (payments.name.english(), payments.tone),
        ("payments", Tone::Neutral)
    );
    assert!(resolve(&config, "ledger").unwrap().guarded());
}

#[test]
fn a_safeguard_is_never_turned_off() {
    let dir = tempfile::tempdir().unwrap();
    // `false` is the same as not writing it, and a waiver is SpelaionDB's editor's only.
    write(
        dir.path(),
        CONNECTION_TYPES_FILE,
        "[types.prod]\nconfirm_data_changes = false\nconfirm_execution = false\nwaive_confirm_data_changes = true\ntone = \"green\"\n",
    );
    typed(dir.path(), "prod", "prod");
    let config = Config::load(dir.path(), &[]);
    let prod = environment(&config, "prod");
    assert_eq!((prod.tone, prod.guarded), (Tone::Green, true));
}

#[test]
fn an_unknown_type_is_refused_by_name() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        CONNECTION_TYPES_FILE,
        "[types.staging]\nname = \"Staging\"\n",
    );
    typed(dir.path(), "web", "prodlike");
    let config = Config::load(dir.path(), &[]);
    let message = invalid_message(resolve(&config, "web").unwrap_err());
    assert!(
        message.contains("`env = \"prodlike\"` names no environment type"),
        "{message}"
    );
    assert!(
        message.contains("`dev`, `test`, `prod`, `staging`"),
        "{message}"
    );
}

#[test]
fn a_types_file_that_does_not_load_holds_back_every_typed_server() {
    let dir = tempfile::tempdir().unwrap();
    typed(dir.path(), "typed", "dev");
    write(
        dir.path(),
        "servers/untyped.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n",
    );
    for (text, kind) in [
        ("[types.staging\n", ProblemKind::Invalid),
        ("[types.x]\ncolor = \"red\"\n", ProblemKind::Invalid),
        ("[types.x]\ntone = \"purple\"\n", ProblemKind::Invalid),
        ("[types.production]\n", ProblemKind::Invalid),
        ("[types.\"Bad Id\"]\n", ProblemKind::Invalid),
        (
            "schema_version = 2\n[types.x]\n",
            ProblemKind::NewerVersion { found: 2 },
        ),
    ] {
        let file = write(dir.path(), CONNECTION_TYPES_FILE, text);
        let config = Config::load(dir.path(), &[]);
        let problems = config.problems();
        assert_eq!(problems.len(), 1, "{text}: {problems:?}");
        assert_eq!(
            (&problems[0].file, problems[0].kind),
            (&file, kind),
            "{text}"
        );
        // Even a built-in type: the file may add a safeguard to it.
        let message = invalid_message(resolve(&config, "typed").unwrap_err());
        assert!(message.contains(CONNECTION_TYPES_FILE), "{text}: {message}");
        assert!(
            message.contains("; a server with a type waits until the file loads"),
            "{text}: {message}"
        );
        assert!(resolve(&config, "untyped").is_ok(), "{text}");
    }
}

#[test]
fn a_team_folders_types_are_ignored_until_it_is_trusted() {
    let personal_dir = tempfile::tempdir().unwrap();
    let team_dir = tempfile::tempdir().unwrap();
    write(
        team_dir.path(),
        &format!(".spelaion/{CONNECTION_TYPES_FILE}"),
        "schema_version = 1\n[types.staging]\nname = \"Team staging\"\nconfirm_execution = true\n[types.dev]\nconfirm_data_changes = true\n[types.broken\n",
    );
    write(
        team_dir.path(),
        ".spelaion/servers/web.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\nenv = \"staging\"\n",
    );
    typed(personal_dir.path(), "staging", "staging");
    typed(personal_dir.path(), "dev", "dev");
    let team = FolderRoot::new(team_dir.path());
    let config = Config::load(personal_dir.path(), std::slice::from_ref(&team));

    // The team's own server waits for trust, as everything of the folder does.
    let team_key = ConnectionKey::in_folder(team.clone(), ConnectionId::new("web"));
    assert_eq!(
        config.resolve_with(&team_key, &|_| None),
        Err(ResolveError::Untrusted { folder: team })
    );
    // A personal server does not see the untrusted folder's types: `staging` is unknown,
    // `dev` keeps the built-in looks and no team safeguard, and the folder's broken file
    // holds nothing back.
    let message = invalid_message(resolve(&config, "staging").unwrap_err());
    assert!(message.contains("names no environment type"), "{message}");
    let dev = environment(&config, "dev");
    assert_eq!((dev.name.english(), dev.guarded), ("Development", false));
    // Its broken file is listed, as any broken file of the folder is, and used for nothing.
    let problems = config.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].file.starts_with(team_dir.path()),
        "{problems:?}"
    );
}

#[test]
fn a_type_may_be_inherited_and_named_by_a_variable() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "user.toml", "[vars]\nstage = \"Production\"\n");
    write(
        dir.path(),
        "servers/live/_folder.toml",
        "schema_version = 1\nenv = \"${user.stage}\"\nuser = \"u\"\n",
    );
    write(
        dir.path(),
        "servers/live/web.toml",
        "schema_version = 1\nhost = \"h\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let resolved = resolve(&config, "live/web").unwrap();
    assert!(resolved.guarded());
    assert_eq!(resolved.environment.unwrap().id, "prod");
}

/// Every field of SpelaionDB's `ConnectionTypeConfig` (v0.23.0) but the waivers, as a file may
/// write it, and whether it makes a type guarded here.
const SPELAIONDB_FIELDS: [(&str, bool); 11] = [
    ("name = \"Ledger\"", false),
    ("tone = \"blue\"", false),
    ("description = \"Money moves here\"", false),
    ("confirm_execution = true", true),
    ("confirm_data_changes = true", true),
    ("close_idle_after = 600", false),
    ("close_idle_transaction_after = 120", false),
    ("manual_commit = true", false),
    ("smart_commit = true", false),
    // Its ADR-071: it asks before an agent's write to a database, which is no question here.
    ("confirm_agent_writes = true", false),
    ("mask_columns = [\"*.iban\", \"customers.email\"]", false),
];

/// The waivers of its ADR-098 and ADR-101: a person's own file only.
const SPELAIONDB_WAIVERS: [&str; 3] = [
    "waive_confirm_data_changes",
    "waive_confirm_execution",
    "waive_smart_commit",
];

/// A trusted team folder whose types file is `text`, with a server `web` of the type `label`.
fn resolve_in_trusted_team(text: &str, label: &str) -> Result<ResolvedConnection, String> {
    let personal_dir = tempfile::tempdir().unwrap();
    let team_dir = tempfile::tempdir().unwrap();
    write(
        team_dir.path(),
        &format!(".spelaion/{CONNECTION_TYPES_FILE}"),
        text,
    );
    write(
        team_dir.path(),
        ".spelaion/servers/web.toml",
        &format!("schema_version = 1\nhost = \"h\"\nuser = \"u\"\nenv = \"{label}\"\n"),
    );
    let team = FolderRoot::new(team_dir.path());
    let load = || Config::load(personal_dir.path(), std::slice::from_ref(&team));
    load().trust_folder(&team, &mut Saved::default()).unwrap();
    let key = ConnectionKey::in_folder(team.clone(), ConnectionId::new("web"));
    load()
        .resolve_with(&key, &|_| None)
        .map_err(|error| error.to_string())
}

#[test]
fn every_field_spelaiondb_accepts_loads_in_the_personal_layer() {
    let waivers = SPELAIONDB_WAIVERS.map(|waiver| (format!("{waiver} = true"), false));
    let fields = SPELAIONDB_FIELDS.map(|(field, guarded)| (field.to_owned(), guarded));
    for (field, guarded) in fields.into_iter().chain(waivers) {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            CONNECTION_TYPES_FILE,
            &format!("schema_version = 1\n[types.ledger]\n{field}\n"),
        );
        typed(dir.path(), "ledger", "ledger");
        let config = Config::load(dir.path(), &[]);
        assert!(
            config.problems().is_empty(),
            "{field}: {:?}",
            config.problems()
        );
        assert_eq!(environment(&config, "ledger").guarded, guarded, "{field}");
    }
}

#[test]
fn every_field_spelaiondb_accepts_loads_in_a_teams_layer() {
    for (field, guarded) in SPELAIONDB_FIELDS {
        let text = format!("schema_version = 1\n[types.ledger]\n{field}\n");
        let resolved = resolve_in_trusted_team(&text, "ledger")
            .unwrap_or_else(|error| panic!("{field}: {error}"));
        assert_eq!(resolved.guarded(), guarded, "{field}");
    }
}

#[test]
fn a_waiver_never_makes_a_type_less_guarded() {
    for waiver in SPELAIONDB_WAIVERS {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            CONNECTION_TYPES_FILE,
            &format!(
                "[types.prod]\n{waiver} = true\n[types.ledger]\nconfirm_execution = true\n{waiver} = true\n"
            ),
        );
        typed(dir.path(), "prod", "prod");
        typed(dir.path(), "ledger", "ledger");
        let config = Config::load(dir.path(), &[]);
        for id in ["prod", "ledger"] {
            assert!(environment(&config, id).guarded, "{waiver}: {id}");
        }
    }
}

#[test]
fn a_teams_file_with_a_waiver_is_refused() {
    for waiver in SPELAIONDB_WAIVERS {
        let text = format!("[types.prod]\n{waiver} = true\n");
        let message = resolve_in_trusted_team(&text, "prod").unwrap_err();
        // Refused as a waiver, by its name, not as a field nobody knows.
        assert!(
            message.contains(&format!("`{waiver}`")) && message.contains("never in a team's"),
            "{waiver}: {message}"
        );
    }
}

#[test]
fn spelaiondbs_own_files_load() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("spelaiondb");
    for (fixture, cases) in [
        (
            "team-connection-types.toml",
            &[
                ("critical", "Critical", Tone::Red, true),
                ("staging", "Staging", Tone::Green, false),
                // An approval of agents' writes to a database is not a question here.
                ("ledger", "Ledger", Tone::Neutral, false),
                ("prod", "Production", Tone::Red, true),
            ][..],
        ),
        (
            "personal-connection-types.toml",
            &[
                ("payments", "Payments", Tone::Neutral, true),
                // SpelaionDB's commit modes and masking are not safeguards here.
                ("ledger", "ledger", Tone::Neutral, false),
                ("prod", "Production", Tone::Red, true),
                // A waiver loosens SpelaionDB's editor only.
                ("dev", "Development", Tone::Green, false),
                ("lab", "Lab", Tone::Neutral, false),
            ][..],
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::copy(
            fixtures.join(fixture),
            dir.path().join(CONNECTION_TYPES_FILE),
        )
        .unwrap();
        for (id, ..) in cases {
            typed(dir.path(), id, id);
        }
        let config = Config::load(dir.path(), &[]);
        assert!(
            config.problems().is_empty(),
            "{fixture}: {:?}",
            config.problems()
        );
        for (id, name, tone, guarded) in cases {
            let found = environment(&config, id);
            assert_eq!(
                (found.name.english(), found.tone, found.guarded),
                (*name, *tone, *guarded),
                "{fixture}: {id}"
            );
        }
    }
}

#[test]
fn the_documented_types_file_resolves_as_it_says() {
    // `docs/configuration.md`, "connection-types.toml".
    let doc = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/configuration.md"),
    )
    .unwrap();
    let start = doc.find("### `connection-types.toml`").unwrap();
    let block = &doc[start..];
    let block = &block[block.find("```toml\n").unwrap() + 8..];
    let text = &block[..block.find("```").unwrap()];
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), CONNECTION_TYPES_FILE, text);
    typed(dir.path(), "staging", "staging");
    typed(dir.path(), "prod", "prod");
    let config = Config::load(dir.path(), &[]);
    let staging = environment(&config, "staging");
    assert_eq!(
        (staging.name.english(), staging.tone, staging.guarded),
        ("Staging", Tone::Amber, false)
    );
    assert!(environment(&config, "prod").guarded);
}
