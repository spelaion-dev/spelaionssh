//! Color schemes (TERM-4, SSH-49): the two the app brings, in the family's light and dark looks,
//! and the person's own, one file per scheme in the personal folder's `ssh/schemes/`. A scheme
//! is data, colors and nothing else: a background, a text color, a cursor, a selection and the
//! 16 colors of a terminal, each `#rrggbb` (or `#rrggbbaa`).
//!
//! Which one a session uses: its server's `[terminal] scheme`, else a folder's above it, else
//! the person's default (`terminal.scheme` in the settings, `system` for the built-in one of the
//! app's theme). A name the person does not have falls back to their default, saying so.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::atomic;
use crate::invalid::SchemeProblem;
use crate::model::check_version;
use crate::problem::{FileProblem, ProblemKind};

/// The personal folder's directory of schemes.
pub const SCHEMES_DIR: &str = "ssh/schemes";

/// The default that follows the app's theme: `light` or `dark`.
pub const SYSTEM_SCHEME: &str = "system";

/// The 16 colors of a terminal, as programs ask for them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnsiColors {
    pub black: String,
    pub red: String,
    pub green: String,
    pub yellow: String,
    pub blue: String,
    pub magenta: String,
    pub cyan: String,
    pub white: String,
    pub bright_black: String,
    pub bright_red: String,
    pub bright_green: String,
    pub bright_yellow: String,
    pub bright_blue: String,
    pub bright_magenta: String,
    pub bright_cyan: String,
    pub bright_white: String,
}

impl AnsiColors {
    fn all(&self) -> [(&'static str, &String); 16] {
        [
            ("colors.black", &self.black),
            ("colors.red", &self.red),
            ("colors.green", &self.green),
            ("colors.yellow", &self.yellow),
            ("colors.blue", &self.blue),
            ("colors.magenta", &self.magenta),
            ("colors.cyan", &self.cyan),
            ("colors.white", &self.white),
            ("colors.bright_black", &self.bright_black),
            ("colors.bright_red", &self.bright_red),
            ("colors.bright_green", &self.bright_green),
            ("colors.bright_yellow", &self.bright_yellow),
            ("colors.bright_blue", &self.bright_blue),
            ("colors.bright_magenta", &self.bright_magenta),
            ("colors.bright_cyan", &self.bright_cyan),
            ("colors.bright_white", &self.bright_white),
        ]
    }
}

/// `ssh/schemes/<id>.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemeFile {
    pub schema_version: u32,
    /// The name shown to people.
    pub name: String,
    pub background: String,
    pub foreground: String,
    pub cursor: String,
    pub selection: String,
    pub colors: AnsiColors,
}

impl SchemeFile {
    /// Every color, with the field that holds it.
    fn colors(&self) -> Vec<(&'static str, &String)> {
        let mut all = vec![
            ("background", &self.background),
            ("foreground", &self.foreground),
            ("cursor", &self.cursor),
            ("selection", &self.selection),
        ];
        all.extend(self.colors.all());
        all
    }

    /// Why it is not a scheme: a color that is not `#rrggbb` or `#rrggbbaa`, or no name.
    pub fn problem(&self) -> Option<SchemeProblem> {
        if self.name.trim().is_empty() {
            return Some(SchemeProblem::NameEmpty);
        }
        self.colors().into_iter().find_map(|(field, color)| {
            (!is_color(color)).then(|| SchemeProblem::NotAColor {
                field: field.to_owned(),
                color: color.clone(),
            })
        })
    }
}

/// `#rrggbb` or `#rrggbbaa`.
pub fn is_color(text: &str) -> bool {
    let Some(hex) = text.strip_prefix('#') else {
        return false;
    };
    (hex.len() == 6 || hex.len() == 8) && hex.chars().all(|c| c.is_ascii_hexdigit())
}

/// A scheme, the app's or the person's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scheme {
    /// What a file names it by: its file's name without `.toml`, or `light` and `dark`.
    pub id: String,
    /// One of the app's own: it cannot be changed, only duplicated.
    pub builtin: bool,
    pub file: SchemeFile,
}

fn ansi(colors: [&str; 16]) -> AnsiColors {
    let c = |i: usize| colors[i].to_owned();
    AnsiColors {
        black: c(0),
        red: c(1),
        green: c(2),
        yellow: c(3),
        blue: c(4),
        magenta: c(5),
        cyan: c(6),
        white: c(7),
        bright_black: c(8),
        bright_red: c(9),
        bright_green: c(10),
        bright_yellow: c(11),
        bright_blue: c(12),
        bright_magenta: c(13),
        bright_cyan: c(14),
        bright_white: c(15),
    }
}

/// The app's own two: the family's light and dark looks, as the terminal tokens of the app's
/// themes have them (`--terminal-*`), with the brand's lamp amber as the cursor.
pub fn builtin_schemes() -> Vec<Scheme> {
    let file =
        |name: &str, background: &str, foreground: &str, cursor: &str, selection: &str, colors| {
            SchemeFile {
                schema_version: 1,
                name: name.to_owned(),
                background: background.to_owned(),
                foreground: foreground.to_owned(),
                cursor: cursor.to_owned(),
                selection: selection.to_owned(),
                colors,
            }
        };
    vec![
        Scheme {
            id: "light".into(),
            builtin: true,
            file: file(
                "Spelaion light",
                "#fbfbfc",
                "#1f2328",
                "#f29d1d",
                "#3b6fd840",
                ansi([
                    "#24292f", "#cf222e", "#116329", "#7d4e00", "#0969da", "#8250df", "#1b7c83",
                    "#6e7781", "#57606a", "#a40e26", "#1a7f37", "#633c01", "#218bff", "#a475f9",
                    "#3192aa", "#8c959f",
                ]),
            ),
        },
        Scheme {
            id: "dark".into(),
            builtin: true,
            file: file(
                "Spelaion dark",
                "#111317",
                "#dfe2e7",
                "#ffb938",
                "#6c9cff4d",
                ansi([
                    "#484f58", "#ff7b72", "#3fb950", "#d29922", "#58a6ff", "#bc8cff", "#39c5cf",
                    "#b1bac4", "#6e7681", "#ffa198", "#56d364", "#e3b341", "#79c0ff", "#d2a8ff",
                    "#56d4dd", "#f0f6fc",
                ]),
            ),
        },
    ]
}

/// Why a scheme was not saved or deleted.
#[derive(Debug, thiserror::Error)]
pub enum SchemeError {
    #[error("`{0}` cannot be a scheme's name: use letters, digits, `-` and `_`")]
    InvalidId(String),
    #[error("`{0}` is one of the app's own schemes: duplicate it to change it")]
    Builtin(String),
    #[error("{0}")]
    Invalid(SchemeProblem),
    #[error("there is no scheme `{0}` of yours")]
    NotFound(String),
    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },
}

/// A scheme's file, or why `id` cannot name one.
fn scheme_file(personal: &Path, id: &str) -> Result<PathBuf, SchemeError> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        return Err(SchemeError::InvalidId(id.to_owned()));
    }
    if builtin_schemes().iter().any(|scheme| scheme.id == id) || id == SYSTEM_SCHEME {
        return Err(SchemeError::Builtin(id.to_owned()));
    }
    Ok(personal.join(SCHEMES_DIR).join(format!("{id}.toml")))
}

/// Reads one scheme's text. `file` only names it in a problem.
pub fn parse_scheme(file: &Path, text: &str) -> Result<SchemeFile, FileProblem> {
    check_version(file, text)?;
    let scheme: SchemeFile =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    if let Some(problem) = scheme.problem() {
        return Err(FileProblem::new(
            file,
            ProblemKind::Invalid,
            problem.to_string(),
        ));
    }
    Ok(scheme)
}

/// The app's schemes, then the person's, sorted by id, with the files that do not load.
pub fn load_schemes(personal: &Path) -> (Vec<Scheme>, Vec<FileProblem>) {
    let mut schemes = builtin_schemes();
    let mut problems = Vec::new();
    let mut own = Vec::new();
    if let Ok(entries) = fs::read_dir(personal.join(SCHEMES_DIR)) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned) else {
                continue;
            };
            if scheme_file(personal, &id).is_err() {
                continue;
            }
            match fs::read_to_string(&path).map_err(|error| {
                FileProblem::new(&path, ProblemKind::Unreadable, error.to_string())
            }) {
                Ok(text) => match parse_scheme(&path, &text) {
                    Ok(file) => own.push(Scheme {
                        id,
                        builtin: false,
                        file,
                    }),
                    Err(problem) => problems.push(problem),
                },
                Err(problem) => problems.push(problem),
            }
        }
    }
    own.sort_by(|a, b| a.id.cmp(&b.id));
    schemes.extend(own);
    (schemes, problems)
}

/// Saves `scheme` as the person's `id`, a new file or the old one replaced whole. Returns it.
pub fn save_scheme(personal: &Path, id: &str, scheme: &SchemeFile) -> Result<PathBuf, SchemeError> {
    let file = scheme_file(personal, id)?;
    if let Some(problem) = scheme.problem() {
        return Err(SchemeError::Invalid(problem));
    }
    let mut scheme = scheme.clone();
    scheme.schema_version = 1;
    let text = toml::to_string(&scheme).map_err(|error| {
        SchemeError::Invalid(SchemeProblem::WouldNotWrite {
            detail: error.to_string(),
        })
    })?;
    let io = |source| SchemeError::Io {
        file: file.clone(),
        source,
    };
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).map_err(io)?;
    }
    atomic::replace(&file, text.as_bytes()).map_err(io)?;
    Ok(file)
}

/// Deletes the person's scheme `id`.
pub fn delete_scheme(personal: &Path, id: &str) -> Result<PathBuf, SchemeError> {
    let file = scheme_file(personal, id)?;
    match fs::remove_file(&file) {
        Ok(()) => Ok(file),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(SchemeError::NotFound(id.to_owned()))
        }
        Err(source) => Err(SchemeError::Io { file, source }),
    }
}

/// The scheme a session uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemeChoice {
    /// `None`: the built-in one of the app's theme.
    pub scheme: Option<Scheme>,
    /// The name the files gave that the person does not have: their default is used instead.
    pub missing: Option<String>,
}

/// The scheme of `wanted` (the files' name, if any), else of `default` (the settings'),
/// among `schemes`. A name the person does not have falls back to the default, and says so.
pub fn choose_scheme(schemes: &[Scheme], wanted: Option<&str>, default: &str) -> SchemeChoice {
    let find = |id: &str| schemes.iter().find(|scheme| scheme.id == id).cloned();
    let fallback = || {
        if default == SYSTEM_SCHEME {
            None
        } else {
            find(default)
        }
    };
    match wanted {
        Some(SYSTEM_SCHEME) => SchemeChoice {
            scheme: None,
            missing: None,
        },
        Some(id) => match find(id) {
            Some(scheme) => SchemeChoice {
                scheme: Some(scheme),
                missing: None,
            },
            None => SchemeChoice {
                scheme: fallback(),
                missing: Some(id.to_owned()),
            },
        },
        None => SchemeChoice {
            scheme: fallback(),
            missing: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mine(name: &str) -> SchemeFile {
        let mut file = builtin_schemes()[1].file.clone();
        file.name = name.into();
        file.background = "#000000".into();
        file
    }

    #[test]
    fn the_apps_schemes_are_valid_and_cannot_be_overwritten() {
        for scheme in builtin_schemes() {
            assert_eq!(scheme.file.problem(), None, "{}", scheme.id);
        }
        let dir = tempfile::tempdir().unwrap();
        for id in ["light", "dark", "system"] {
            assert!(matches!(
                save_scheme(dir.path(), id, &mine("x")),
                Err(SchemeError::Builtin(_))
            ));
        }
        for id in ["", "a b", "../x", "x.toml", "ü"] {
            assert!(matches!(
                save_scheme(dir.path(), id, &mine("x")),
                Err(SchemeError::InvalidId(_))
            ));
        }
    }

    #[test]
    fn a_scheme_is_colors_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let mut bad = mine("Bad");
        bad.cursor = "red".into();
        assert!(matches!(
            save_scheme(dir.path(), "bad", &bad),
            Err(SchemeError::Invalid(SchemeProblem::NotAColor { field, .. })) if field == "cursor"
        ));
        std::fs::create_dir_all(dir.path().join(SCHEMES_DIR)).unwrap();
        let mut text = toml::to_string(&mine("Extra")).unwrap();
        text.push_str("command = \"rm -rf\"\n");
        std::fs::write(dir.path().join(SCHEMES_DIR).join("extra.toml"), text).unwrap();
        let (schemes, problems) = load_schemes(dir.path());
        assert_eq!(schemes.len(), 2, "only the app's");
        assert_eq!(problems.len(), 1, "a field it does not know is refused");
        assert!(
            is_color("#6c9cff4d")
                && is_color("#ABCDEF")
                && !is_color("#abc")
                && !is_color("abcdef")
        );
    }

    #[test]
    fn the_persons_schemes_are_saved_one_file_each_listed_and_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let file = save_scheme(dir.path(), "prod-red", &mine("Prod red")).unwrap();
        assert_eq!(file, dir.path().join(SCHEMES_DIR).join("prod-red.toml"));
        save_scheme(dir.path(), "calm", &mine("Calm")).unwrap();
        let (schemes, problems) = load_schemes(dir.path());
        assert!(problems.is_empty());
        let ids: Vec<(&str, bool)> = schemes.iter().map(|s| (s.id.as_str(), s.builtin)).collect();
        assert_eq!(
            ids,
            [
                ("light", true),
                ("dark", true),
                ("calm", false),
                ("prod-red", false)
            ]
        );
        assert_eq!(schemes[3].file.name, "Prod red");
        delete_scheme(dir.path(), "calm").unwrap();
        assert!(matches!(
            delete_scheme(dir.path(), "calm"),
            Err(SchemeError::NotFound(_))
        ));
        assert_eq!(load_schemes(dir.path()).0.len(), 3);
    }

    #[test]
    fn a_name_the_person_does_not_have_falls_back_to_their_default_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        save_scheme(dir.path(), "prod-red", &mine("Prod red")).unwrap();
        let (schemes, _) = load_schemes(dir.path());
        let id = |choice: &SchemeChoice| choice.scheme.as_ref().map(|s| s.id.clone());
        let named = choose_scheme(&schemes, Some("prod-red"), SYSTEM_SCHEME);
        assert_eq!((id(&named), named.missing), (Some("prod-red".into()), None));
        let theirs = choose_scheme(&schemes, Some("team-blue"), "dark");
        assert_eq!(
            (id(&theirs), theirs.missing),
            (Some("dark".into()), Some("team-blue".into()))
        );
        let follows = choose_scheme(&schemes, None, SYSTEM_SCHEME);
        assert_eq!((id(&follows), follows.missing), (None, None));
        let default = choose_scheme(&schemes, None, "prod-red");
        assert_eq!(id(&default), Some("prod-red".into()));
    }
}
