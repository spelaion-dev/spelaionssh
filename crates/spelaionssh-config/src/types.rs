//! Environment types (ADR-017 here, ADR-029 in SpelaionDB): the built-in `dev`, `test` and
//! `prod`, and those of the shared `connection-types.toml`.
//!
//! The file is SpelaionDB's, in its format: [`ConnectionTypesFile`] mirrors its
//! `crates/spelaion-config/src/model.rs` field for field, so this program refuses what it
//! refuses and reads what it writes, and never writes a field of its own. How the layers merge
//! is its `types.rs`: looks come from the personal layer, then the team's, then the built-in
//! type; safeguards only add up, so no file turns one off. SpelaionSSH reads its own meaning
//! into them: a type that asks before running or changing data is **guarded**.
//!
//! A team folder's types count only once the folder is trusted (SSH-39). No folder is trusted
//! yet, so today a server sees the built-in types and the personal file's.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use serde::Deserialize;

use crate::model::SCHEMA_VERSION;
use crate::problem::{FileProblem, ProblemKind};
use crate::{BuiltInType, Environment, EnvironmentName, Tone};

/// The file of environment types, in the personal folder and a team folder's `.spelaion/`.
pub const CONNECTION_TYPES_FILE: &str = "connection-types.toml";

/// Production's id. `production` is another name of it, as in SpelaionDB.
const PRODUCTION: &str = "prod";
const PRODUCTION_ALIAS: &str = "production";

/// Longest name and description, in characters; longest idle times, in seconds (SpelaionDB's
/// `ConnectionTypeConfig` constants).
const MAX_NAME: usize = 40;
const MAX_DESCRIPTION: usize = 200;
const MAX_CLOSE_IDLE_AFTER: u32 = 86_400;
const MIN_CLOSE_IDLE_TRANSACTION_AFTER: u32 = 60;

/// SpelaionDB's `ConnectionTypesFile`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConnectionTypesFile {
    #[serde(default = "current_version")]
    schema_version: u32,
    #[serde(default)]
    types: BTreeMap<String, ConnectionTypeConfig>,
}

fn current_version() -> u32 {
    SCHEMA_VERSION
}

/// SpelaionDB's `ConnectionTypeConfig`, as of its v0.23.0. What SpelaionSSH does not use (idle
/// times, commit modes, agents' writes to a database, masking, waivers) is read only so that a
/// file SpelaionDB accepts loads here too.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConnectionTypeConfig {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    tone: Option<Tone>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    confirm_execution: bool,
    #[serde(default)]
    confirm_data_changes: bool,
    #[serde(default)]
    close_idle_after: Option<u32>,
    #[serde(default)]
    close_idle_transaction_after: Option<u32>,
    #[serde(default)]
    manual_commit: bool,
    #[serde(default)]
    smart_commit: bool,
    /// A person approves each write an agent makes through SpelaionDB (its ADR-071). It is not
    /// one of the questions that make a type guarded here (ADR-017).
    #[serde(default)]
    confirm_agent_writes: bool,
    #[serde(default)]
    mask_columns: Vec<String>,
    /// The waivers: the personal file only, and only for SpelaionDB's editor (its ADR-098 and
    /// ADR-101). None makes a type less guarded here.
    #[serde(default)]
    waive_confirm_data_changes: bool,
    #[serde(default)]
    waive_confirm_execution: bool,
    #[serde(default)]
    waive_smart_commit: bool,
}

impl ConnectionTypeConfig {
    /// Whether it asks before running or changing data.
    fn guarded(&self) -> bool {
        self.confirm_execution || self.confirm_data_changes
    }

    /// Whether it waives something for the person whose file it is in.
    fn waives(&self) -> bool {
        self.waive_confirm_data_changes || self.waive_confirm_execution || self.waive_smart_commit
    }
}

struct BuiltIn {
    kind: BuiltInType,
    tone: Tone,
    guarded: bool,
}

/// SpelaionDB's built-in types (its `types.rs`): Production confirms data changes. Their names
/// are [`BuiltInType::english_name`], worded by each interface (ADR-027).
const BUILT_IN: [BuiltIn; 3] = [
    BuiltIn {
        kind: BuiltInType::Dev,
        tone: Tone::Green,
        guarded: false,
    },
    BuiltIn {
        kind: BuiltInType::Test,
        tone: Tone::Amber,
        guarded: false,
    },
    BuiltIn {
        kind: BuiltInType::Prod,
        tone: Tone::Red,
        guarded: true,
    },
];

/// The type id a server's `env` names: trimmed and lowercase, and `production` is `prod`.
pub(crate) fn type_id(label: &str) -> String {
    let id = label.trim().to_ascii_lowercase();
    if id == PRODUCTION_ALIAS {
        PRODUCTION.to_owned()
    } else {
        id
    }
}

/// One layer of types, as loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TypesLayer {
    /// No file: the layer adds nothing.
    Absent,
    Loaded(Box<ConnectionTypesFile>),
    /// The file does not load: no server with a type is resolved until it does, since the
    /// safeguards it may add are unknown.
    Broken(FileProblem),
}

/// Reads `connection-types.toml` in `dir`. `team` refuses the waivers SpelaionDB keeps for a
/// person's own file.
pub(crate) fn load_types(dir: &Path, team: bool) -> TypesLayer {
    let file = dir.join(CONNECTION_TYPES_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return TypesLayer::Absent,
        Err(error) => {
            return TypesLayer::Broken(FileProblem::unreadable(&file, &error));
        }
    };
    match parse_types(&file, &text, team) {
        Ok(types) => TypesLayer::Loaded(Box::new(types)),
        Err(problem) => TypesLayer::Broken(problem),
    }
}

/// A `connection-types.toml`'s text, checked as SpelaionDB checks it when it loads (its
/// `load.rs`: `validate_types`, `refuse_team_waivers`).
pub(crate) fn parse_types(
    file: &Path,
    text: &str,
    team: bool,
) -> Result<ConnectionTypesFile, FileProblem> {
    let types: ConnectionTypesFile =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    if types.schema_version > SCHEMA_VERSION {
        return Err(FileProblem::new(
            file,
            ProblemKind::NewerVersion {
                found: i64::from(types.schema_version),
            },
            format!(
                "a newer version wrote this file (schema_version {}); this one reads up to \
                 {SCHEMA_VERSION}, and leaves the file as it is",
                types.schema_version
            ),
        )
        .because(crate::problem::ProblemReason::NewerVersion {
            found: i64::from(types.schema_version),
            reads: SCHEMA_VERSION,
        }));
    }
    if types.schema_version == 0 {
        return Err(FileProblem::new(
            file,
            ProblemKind::Invalid,
            format!("`schema_version` is {SCHEMA_VERSION}"),
        )
        .because(crate::problem::ProblemReason::WrongSchemaVersion {
            expected: SCHEMA_VERSION,
            found: Some(0),
        }));
    }
    for (id, config) in &types.types {
        let invalid = |message: String| FileProblem::new(file, ProblemKind::Invalid, message);
        validate_type(id, config).map_err(invalid)?;
        if team && config.waives() {
            return Err(invalid(format!(
                "type `{id}`: `waive_confirm_data_changes`, `waive_confirm_execution` and \
                 `waive_smart_commit` belong in a person's own connection-types.toml, never in \
                 a team's"
            )));
        }
    }
    Ok(types)
}

/// SpelaionDB's `validate_type`, but for the masking patterns, which only it reads.
fn validate_type(id: &str, config: &ConnectionTypeConfig) -> Result<(), String> {
    let valid_id = !id.is_empty()
        && id.len() <= 40
        && id
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if !valid_id {
        return Err(format!(
            "type `{id}`: an id is lowercase letters, digits, `-` and `_` (at most 40)"
        ));
    }
    if id == PRODUCTION_ALIAS {
        return Err(format!(
            "type `{id}` is another name of Production: define `[types.{PRODUCTION}]` instead"
        ));
    }
    if let Some(name) = &config.name {
        let length = name.trim().chars().count();
        if length == 0 || length > MAX_NAME {
            return Err(format!(
                "type `{id}`: the name needs 1 to {MAX_NAME} characters"
            ));
        }
    }
    if config
        .description
        .as_ref()
        .is_some_and(|d| d.chars().count() > MAX_DESCRIPTION)
    {
        return Err(format!(
            "type `{id}`: the description is at most {MAX_DESCRIPTION} characters"
        ));
    }
    if config
        .close_idle_after
        .is_some_and(|s| s > MAX_CLOSE_IDLE_AFTER)
    {
        return Err(format!(
            "type `{id}`: `close_idle_after` is in seconds, at most {MAX_CLOSE_IDLE_AFTER} (0 \
             turns it off)"
        ));
    }
    if config.close_idle_transaction_after.is_some_and(|s| {
        s != 0 && !(MIN_CLOSE_IDLE_TRANSACTION_AFTER..=MAX_CLOSE_IDLE_AFTER).contains(&s)
    }) {
        return Err(format!(
            "type `{id}`: `close_idle_transaction_after` is in seconds, from \
             {MIN_CLOSE_IDLE_TRANSACTION_AFTER} to {MAX_CLOSE_IDLE_AFTER} (0 turns it off)"
        ));
    }
    Ok(())
}

/// Why a server's environment type was not resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TypeRefusal {
    /// No built-in type and no layer defines it.
    Unknown { id: String, known: Vec<String> },
    /// A layer it may come from does not load.
    Broken(FileProblem),
}

/// The environment type `label` names, with every layer applied: the team layers of the
/// trusted folders the server sees, then the personal one. `None` for an empty label.
pub(crate) fn resolve_type(
    label: &str,
    teams: &[&TypesLayer],
    personal: &TypesLayer,
) -> Result<Option<Environment>, TypeRefusal> {
    if label.trim().is_empty() {
        return Ok(None);
    }
    let mut team_files = Vec::new();
    for layer in teams.iter().copied().chain(std::iter::once(personal)) {
        if let TypesLayer::Broken(problem) = layer {
            return Err(TypeRefusal::Broken(problem.clone()));
        }
    }
    for layer in teams {
        if let TypesLayer::Loaded(file) = layer {
            team_files.push(&**file);
        }
    }
    let personal_file = match personal {
        TypesLayer::Loaded(file) => Some(&**file),
        TypesLayer::Absent | TypesLayer::Broken(_) => None,
    };

    let id = type_id(label);
    let built_in = BUILT_IN.iter().find(|b| b.kind.id() == id);
    let team_configs: Vec<&ConnectionTypeConfig> = team_files
        .iter()
        .filter_map(|file| file.types.get(&id))
        .collect();
    let personal_config = personal_file.and_then(|file| file.types.get(&id));
    if built_in.is_none() && team_configs.is_empty() && personal_config.is_none() {
        let mut known: Vec<String> = BUILT_IN.iter().map(|b| b.kind.id().to_owned()).collect();
        for file in team_files.iter().copied().chain(personal_file) {
            for defined in file.types.keys() {
                if !known.contains(defined) {
                    known.push(defined.clone());
                }
            }
        }
        return Err(TypeRefusal::Unknown { id, known });
    }
    // Looks: the personal layer, then the first folder that defines it, then built-in.
    let first_team = team_configs.first().copied();
    let written = personal_config
        .and_then(|c| c.name.as_deref())
        .or_else(|| first_team.and_then(|c| c.name.as_deref()))
        .map(str::trim);
    let name = type_name(built_in.map(|b| b.kind), written, &id);
    let tone = personal_config
        .and_then(|c| c.tone)
        .or_else(|| first_team.and_then(|c| c.tone))
        .or_else(|| built_in.map(|b| b.tone))
        .unwrap_or_default();
    // Safeguards add up: any layer that asks makes it asked. `false` turns nothing off.
    let guarded = built_in.is_some_and(|b| b.guarded)
        || team_configs.iter().any(|c| c.guarded())
        || personal_config.is_some_and(ConnectionTypeConfig::guarded);
    Ok(Some(Environment {
        id,
        name,
        tone,
        guarded,
    }))
}

/// A type's name (ADR-027): built-in when no layer names a built-in type, or when the name a
/// layer gives is exactly its English one (a file that meant to change only the tone, say);
/// any other name is written, as the file has it. A type of the files' own with no name is
/// written as its id. Only the type's own id counts: a `qa` named "Test" is written.
fn type_name(built_in: Option<BuiltInType>, written: Option<&str>, id: &str) -> EnvironmentName {
    match (built_in, written) {
        (Some(kind), None) => EnvironmentName::BuiltIn { id: kind },
        (Some(kind), Some(text)) if text == kind.english_name() => {
            EnvironmentName::BuiltIn { id: kind }
        }
        (_, Some(text)) => EnvironmentName::Written {
            text: text.to_owned(),
        },
        (None, None) => EnvironmentName::Written {
            text: id.to_owned(),
        },
    }
}

/// The safeguards of a types file, for the trust of a team folder: everything but a type's
/// looks (its name, tone and description), each as `types.<id>.<field> = value`. `None` when
/// there is no file; a file that does not load has no snapshot (a server with a type is refused
/// while it does not load).
pub(crate) fn safeguards_snapshot(layer: &TypesLayer) -> Option<BTreeMap<String, String>> {
    let TypesLayer::Loaded(file) = layer else {
        return None;
    };
    let mut snapshot = BTreeMap::new();
    for (id, config) in &file.types {
        let mut put = |field: &str, value: String| {
            snapshot.insert(format!("types.{id}.{field}"), value);
        };
        put("confirm_execution", config.confirm_execution.to_string());
        put(
            "confirm_data_changes",
            config.confirm_data_changes.to_string(),
        );
        put("manual_commit", config.manual_commit.to_string());
        put("smart_commit", config.smart_commit.to_string());
        // Only when it is on, as SpelaionDB records it: a folder trusted by a version that did
        // not know the field has nothing to review.
        if config.confirm_agent_writes {
            put("confirm_agent_writes", "true".to_owned());
        }
        put("close_idle_after", format!("{:?}", config.close_idle_after));
        put(
            "close_idle_transaction_after",
            format!("{:?}", config.close_idle_transaction_after),
        );
        put("mask_columns", format!("{:?}", config.mask_columns));
    }
    Some(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(text: &str, team: bool) -> TypesLayer {
        TypesLayer::Loaded(Box::new(
            parse_types(Path::new(CONNECTION_TYPES_FILE), text, team).unwrap(),
        ))
    }

    #[test]
    fn the_built_in_types_need_no_file() {
        for (label, id, kind, tone, guarded) in [
            ("dev", "dev", BuiltInType::Dev, Tone::Green, false),
            ("test", "test", BuiltInType::Test, Tone::Amber, false),
            ("prod", "prod", BuiltInType::Prod, Tone::Red, true),
            (" PRODUCTION ", "prod", BuiltInType::Prod, Tone::Red, true),
            ("Prod", "prod", BuiltInType::Prod, Tone::Red, true),
        ] {
            let environment = resolve_type(label, &[], &TypesLayer::Absent)
                .unwrap()
                .unwrap();
            assert_eq!(
                environment,
                Environment {
                    id: id.into(),
                    name: EnvironmentName::BuiltIn { id: kind },
                    tone,
                    guarded
                },
                "{label}"
            );
        }
        assert_eq!(resolve_type("  ", &[], &TypesLayer::Absent), Ok(None));
    }

    #[test]
    fn safeguards_only_add_up() {
        // `false` in a file turns nothing off: Production stays guarded.
        let personal = layer(
            "schema_version = 1\n[types.prod]\nname = \"Prod EU\"\ntone = \"green\"\nconfirm_data_changes = false\nwaive_confirm_data_changes = true\n",
            false,
        );
        let team = layer(
            "schema_version = 1\n[types.prod]\nconfirm_data_changes = false\n[types.critical]\nconfirm_execution = true\nname = \"Critical\"\n",
            true,
        );
        let prod = resolve_type("prod", &[&team], &personal).unwrap().unwrap();
        assert_eq!(
            (prod.name.english(), prod.tone, prod.guarded),
            ("Prod EU", Tone::Green, true)
        );
        let critical = resolve_type("critical", &[&team], &personal)
            .unwrap()
            .unwrap();
        assert!(critical.guarded);
        assert_eq!(critical.tone, Tone::Neutral);
        // A personal layer adds a safeguard to a type a team left unguarded.
        let personal = layer("[types.dev]\nconfirm_execution = true\n", false);
        assert!(
            resolve_type("dev", &[], &personal)
                .unwrap()
                .unwrap()
                .guarded
        );
    }

    /// ADR-027: which name each case gives.
    #[test]
    fn a_built_in_name_is_built_in_until_a_file_writes_another() {
        let name = |label: &str, teams: &[&TypesLayer], personal: &TypesLayer| {
            resolve_type(label, teams, personal).unwrap().unwrap().name
        };
        let built_in = |id| EnvironmentName::BuiltIn { id };
        let written = |text: &str| EnvironmentName::Written { text: text.into() };

        // No layer.
        for kind in BuiltInType::ALL {
            assert_eq!(name(kind.id(), &[], &TypesLayer::Absent), built_in(kind));
        }
        // A layer that repeats the English name (trimmed), to change only the tone.
        let personal = layer(
            "[types.prod]\nname = \" Production \"\ntone = \"amber\"\n[types.dev]\nname = \"Development\"\n",
            false,
        );
        let team = layer("[types.test]\nname = \"Test\"\n", true);
        assert_eq!(name("prod", &[], &personal), built_in(BuiltInType::Prod));
        assert_eq!(name("dev", &[], &personal), built_in(BuiltInType::Dev));
        assert_eq!(
            name("test", &[&team], &TypesLayer::Absent),
            built_in(BuiltInType::Test)
        );
        // Only exactly the English name: another case is the file's own word.
        let personal = layer("[types.prod]\nname = \"PRODUCTION\"\n", false);
        assert_eq!(name("prod", &[], &personal), written("PRODUCTION"));
        // A layer with its own name: the personal one first, then the team's.
        let personal = layer("[types.prod]\nname = \"Producción EU\"\n", false);
        let team = layer(
            "[types.prod]\nname = \"Live\"\n[types.dev]\nname = \"Sandbox\"\n",
            true,
        );
        assert_eq!(name("prod", &[&team], &personal), written("Producción EU"));
        assert_eq!(name("dev", &[&team], &personal), written("Sandbox"));
        // A team type named like a built-in one is the team's: `qa` named "Test" is written.
        let team = layer(
            "[types.qa]\nname = \"Test\"\n[types.staging]\ntone = \"blue\"\n",
            true,
        );
        assert_eq!(name("qa", &[&team], &TypesLayer::Absent), written("Test"));
        // A type of the files' own with no name is written as its id.
        assert_eq!(
            name("staging", &[&team], &TypesLayer::Absent),
            written("staging")
        );
        // The English name is what the CLI and the MCP server show.
        assert_eq!(built_in(BuiltInType::Prod).to_string(), "Production");
        assert_eq!(written("Test").to_string(), "Test");
    }

    #[test]
    fn a_team_may_not_waive() {
        let problem = parse_types(
            Path::new("x"),
            "[types.prod]\nwaive_confirm_execution = true\n",
            true,
        )
        .unwrap_err();
        assert!(problem.message.contains("never in a team's"), "{problem}");
    }

    #[test]
    fn a_file_is_checked_as_spelaiondb_checks_it() {
        for (text, expected) in [
            ("[types.\"Bad Id\"]\n", "an id is lowercase"),
            ("[types.x]\ntone = \"purple\"\n", "unknown variant"),
            ("[types.x]\ncolor = \"#aa0000\"\n", "unknown field"),
            ("[types.x]\nname = \"  \"\n", "the name needs"),
            ("[types.x]\nclose_idle_after = 100000\n", "close_idle_after"),
            (
                "[types.x]\nclose_idle_transaction_after = 5\n",
                "close_idle_transaction_after",
            ),
            ("[types.production]\nname = \"No\"\n", "another name"),
            ("schema_version = 99\n", "newer version"),
            ("schema_version = 0\n", "schema_version"),
        ] {
            let problem = parse_types(Path::new("x"), text, false).unwrap_err();
            assert!(problem.message.contains(expected), "{text}: {problem}");
        }
    }
}
