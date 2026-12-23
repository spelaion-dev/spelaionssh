//! Environment types (ADR-017 here, ADR-029 in SpelaionDB): the built-in `dev`, `test` and
//! `prod`, and those of the shared `connection-types.toml`.
//!
//! The file's format and checks are `spelaion-files`' (ADR-043), so this program refuses what
//! SpelaionDB refuses and reads what it writes. What is here is this product's: the built-in
//! types, and how the layers merge, as SpelaionDB's `types.rs` does it: looks come from the
//! personal layer, then the team's, then the built-in type; safeguards only add up, so no file
//! turns one off. SpelaionSSH reads its own meaning into them: a type that asks before running or
//! changing data is **guarded**. The agents' writes a person approves in SpelaionDB (its ADR-071)
//! are not one of those questions, and no waiver makes a type less guarded here.
//!
//! A team folder's types count only once the folder is trusted (SSH-39).

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use serde::Deserialize;
pub use spelaion_files::types::CONNECTION_TYPES_FILE;
use spelaion_files::types::{
    self, MAX_MASK_PATTERN, MAX_MASK_PATTERNS, TypeConfig, TypesFile, type_id,
};
use spelaion_files::{FileOf, is_hidden_char};

use crate::problem::{FileProblem, ProblemKind, ProblemReason};
use crate::{
    BuiltInType, Environment, EnvironmentName, MaskPatternFault, MaskPatternProblem, Tone,
};

/// Whether a type asks before running or changing data.
fn guarded(config: &TypeConfig) -> bool {
    config.confirm_execution || config.confirm_data_changes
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

/// One layer of types, as loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TypesLayer {
    /// No file: the layer adds nothing.
    Absent,
    Loaded(Box<TypesFile>),
    /// The file does not load: no server with a type is resolved until it does, since the
    /// safeguards it may add are unknown.
    Broken(FileProblem),
}

/// Reads `connection-types.toml` in `dir`. A team's may not hold the waivers SpelaionDB keeps
/// for a person's own file.
pub(crate) fn load_types(dir: &Path, of: FileOf) -> TypesLayer {
    let file = dir.join(CONNECTION_TYPES_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return TypesLayer::Absent,
        Err(error) => {
            return TypesLayer::Broken(FileProblem::unreadable(&file, &error));
        }
    };
    match parse_types(&file, &text, of) {
        Ok(types) => TypesLayer::Loaded(Box::new(types)),
        Err(problem) => TypesLayer::Broken(problem),
    }
}

/// A `connection-types.toml`'s text, read and checked for every product. A masking pattern that
/// is not one is said with its type, its place and its text: only SpelaionDB masks by them, so a
/// person of SpelaionSSH may never have seen one.
fn parse_types(file: &Path, text: &str, of: FileOf) -> Result<TypesFile, FileProblem> {
    types::parse_types(file, text, of).map_err(|problem| {
        match mask_pattern_problem(file, text) {
            // The types are checked in order: the file's first problem may be another.
            Some((type_id, found))
                if problem
                    .message
                    .starts_with(&format!("type `{type_id}`: `mask_columns`")) =>
            {
                found
            }
            Some(_) | None => problem,
        }
    })
}

/// The type with the first masking pattern of `text` that is not one, and the problem, at the
/// pattern's place in the file.
fn mask_pattern_problem(file: &Path, text: &str) -> Option<(String, FileProblem)> {
    #[derive(Deserialize)]
    struct Types {
        types: BTreeMap<String, Masks>,
    }
    #[derive(Deserialize)]
    struct Masks {
        #[serde(default)]
        mask_columns: Vec<toml::Spanned<String>>,
    }
    let read: Types = toml::from_str(text).ok()?;
    read.types.into_iter().find_map(|(type_id, masks)| {
        let (fault, span) = mask_pattern_fault(&masks.mask_columns)?;
        let message = MaskPatternProblem {
            type_id: type_id.clone(),
            fault,
        }
        .to_string();
        let problem = FileProblem::at(file, text, Some(span), ProblemKind::Invalid, message);
        Some((type_id, problem))
    })
}

fn mask_pattern_fault(
    patterns: &[toml::Spanned<String>],
) -> Option<(MaskPatternFault, std::ops::Range<usize>)> {
    /// The characters shown of a pattern that is too long.
    const SHOWN: usize = 40;
    if let Some(one_too_many) = patterns.get(MAX_MASK_PATTERNS) {
        let max = MAX_MASK_PATTERNS;
        return Some((MaskPatternFault::TooMany { max }, one_too_many.span()));
    }
    patterns.iter().enumerate().find_map(|(index, pattern)| {
        let number = index + 1;
        let text = pattern.get_ref();
        let length = text.trim().chars().count();
        let fault = if length == 0 {
            MaskPatternFault::Empty { number }
        } else if length > MAX_MASK_PATTERN {
            let start: String = text.trim().chars().take(SHOWN).collect();
            MaskPatternFault::TooLong {
                number,
                pattern: format!("{}…", start.escape_debug()),
                max: MAX_MASK_PATTERN,
            }
        } else if text.chars().any(is_hidden_char) {
            MaskPatternFault::HiddenCharacters {
                number,
                pattern: text.escape_debug().to_string(),
            }
        } else {
            return None;
        };
        Some((fault, pattern.span()))
    })
}

impl MaskPatternProblem {
    /// The masking pattern `problem` is about, if it is about one: a file's problem has no reason
    /// of its own for it, and the window words this one in its language. Found again from the
    /// sentence [`parse_types`] wrote.
    pub fn of(problem: &FileProblem) -> Option<Self> {
        let ProblemReason::Other { detail } = &*problem.reason else {
            return None;
        };
        let (type_id, rest) = detail.strip_prefix("type `")?.split_once("`: ")?;
        let fault = if rest.starts_with("`mask_columns` has more than ") {
            MaskPatternFault::TooMany {
                max: MAX_MASK_PATTERNS,
            }
        } else {
            let (number, rest) = rest
                .strip_prefix("pattern ")?
                .split_once(" of `mask_columns`")?;
            let number = number.parse().ok()?;
            // The pattern may say anything: what follows it is looked for from the end.
            let shown = |after: &str| {
                let (pattern, _) = rest.strip_prefix(", `")?.rsplit_once(after)?;
                Some(pattern.to_owned())
            };
            if rest.starts_with(" is empty") {
                MaskPatternFault::Empty { number }
            } else if let Some(pattern) = shown("`, has more than ") {
                MaskPatternFault::TooLong {
                    number,
                    pattern,
                    max: MAX_MASK_PATTERN,
                }
            } else {
                MaskPatternFault::HiddenCharacters {
                    number,
                    pattern: shown("`, has hidden characters")?,
                }
            }
        };
        let found = Self {
            type_id: type_id.to_owned(),
            fault,
        };
        (found.to_string() == *detail).then_some(found)
    }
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
    let team_configs: Vec<&TypeConfig> = team_files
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
        || team_configs.iter().any(|c| guarded(c))
        || personal_config.is_some_and(guarded);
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

    fn layer(text: &str, of: FileOf) -> TypesLayer {
        TypesLayer::Loaded(Box::new(
            parse_types(Path::new(CONNECTION_TYPES_FILE), text, of).unwrap(),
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
            FileOf::Person,
        );
        let team = layer(
            "schema_version = 1\n[types.prod]\nconfirm_data_changes = false\n[types.critical]\nconfirm_execution = true\nname = \"Critical\"\n",
            FileOf::Team,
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
        let personal = layer("[types.dev]\nconfirm_execution = true\n", FileOf::Person);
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
            FileOf::Person,
        );
        let team = layer("[types.test]\nname = \"Test\"\n", FileOf::Team);
        assert_eq!(name("prod", &[], &personal), built_in(BuiltInType::Prod));
        assert_eq!(name("dev", &[], &personal), built_in(BuiltInType::Dev));
        assert_eq!(
            name("test", &[&team], &TypesLayer::Absent),
            built_in(BuiltInType::Test)
        );
        // Only exactly the English name: another case is the file's own word.
        let personal = layer("[types.prod]\nname = \"PRODUCTION\"\n", FileOf::Person);
        assert_eq!(name("prod", &[], &personal), written("PRODUCTION"));
        // A layer with its own name: the personal one first, then the team's.
        let personal = layer("[types.prod]\nname = \"Producción EU\"\n", FileOf::Person);
        let team = layer(
            "[types.prod]\nname = \"Live\"\n[types.dev]\nname = \"Sandbox\"\n",
            FileOf::Team,
        );
        assert_eq!(name("prod", &[&team], &personal), written("Producción EU"));
        assert_eq!(name("dev", &[&team], &personal), written("Sandbox"));
        // A team type named like a built-in one is the team's: `qa` named "Test" is written.
        let team = layer(
            "[types.qa]\nname = \"Test\"\n[types.staging]\ntone = \"blue\"\n",
            FileOf::Team,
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

    fn faulty(text: &str) -> FileProblem {
        parse_types(Path::new(CONNECTION_TYPES_FILE), text, FileOf::Team).unwrap_err()
    }

    /// The type, the pattern by its place and its text, and where it is in the file.
    #[test]
    fn a_wrong_masking_pattern_is_named() {
        let long = "x".repeat(MAX_MASK_PATTERN + 1);
        let many = vec!["\"a\""; MAX_MASK_PATTERNS + 1].join(", ");
        for (patterns, expected, fault) in [
            (
                "\"iban\", \" \"".to_owned(),
                "pattern 2 of `mask_columns` is empty: write a column's name, or remove it",
                MaskPatternFault::Empty { number: 2 },
            ),
            (
                format!("\"{long}\""),
                "pattern 1 of `mask_columns`, `xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx…`, has more \
                 than 128 characters",
                MaskPatternFault::TooLong {
                    number: 1,
                    pattern: format!("{}…", "x".repeat(40)),
                    max: 128,
                },
            ),
            (
                "\"a`, has hidden characters\\u200B\"".to_owned(),
                "pattern 1 of `mask_columns`, `a`, has hidden characters\\u{200b}`, has hidden \
                 characters: write it without them",
                MaskPatternFault::HiddenCharacters {
                    number: 1,
                    pattern: "a`, has hidden characters\\u{200b}".to_owned(),
                },
            ),
            (
                many,
                "`mask_columns` has more than 100 patterns",
                MaskPatternFault::TooMany { max: 100 },
            ),
        ] {
            let problem = faulty(&format!(
                "[types.dev]\nmask_columns = [\"fine\"]\n[types.live]\nmask_columns = [{patterns}]\n"
            ));
            assert_eq!(problem.message, format!("type `live`: {expected}"));
            assert_eq!(
                (problem.kind, problem.line),
                (ProblemKind::Invalid, Some(4))
            );
            assert_eq!(
                MaskPatternProblem::of(&problem),
                Some(MaskPatternProblem {
                    type_id: "live".into(),
                    fault,
                })
            );
        }
    }

    /// Every other problem is said as the shared reader says it.
    #[test]
    fn a_problem_that_comes_before_a_pattern_is_the_one_said() {
        let problem = faulty(
            "[types.a]\nname = \" \"\nmask_columns = [\"\"]\n[types.b]\nmask_columns = [\"\"]\n",
        );
        assert!(problem.message.contains("the name needs"), "{problem}");
        assert_eq!(MaskPatternProblem::of(&problem), None);
    }

    /// The shared reader and [`mask_pattern_fault`] agree on what a pattern is: at each limit.
    #[test]
    fn a_pattern_at_the_limit_loads() {
        let longest = "x".repeat(MAX_MASK_PATTERN);
        let most = vec!["\"a\""; MAX_MASK_PATTERNS].join(", ");
        for patterns in [format!("\" {longest} \""), most] {
            let text = format!("[types.live]\nmask_columns = [{patterns}]\n");
            assert!(parse_types(Path::new("x"), &text, FileOf::Team).is_ok());
            assert!(mask_pattern_problem(Path::new("x"), &text).is_none());
        }
    }
}
