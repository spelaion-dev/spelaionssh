//! What the connection tree needs beyond [`Config::list`] (SSH-35): a server's environment type
//! as its badge.

use crate::problem::FileProblem;
use crate::types::{TypeRefusal, resolve_type};
use crate::{Config, Environment};

/// What the tree shows for a server's `env`: always the type's name as text, never only a
/// color.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvironmentBadge {
    /// A built-in type or one of the files', with its name, tone and safeguard.
    Type(Environment),
    /// No type has this id: the label as written, which the server cannot be opened with.
    Unknown { label: String },
    /// A file of types does not load, so no type is named until it does.
    Broken(FileProblem),
}

impl Config {
    /// The badge of an `env` label, as a server of the personal folder sees the types: the
    /// built-in ones and the personal `connection-types.toml` (team folders' types count once
    /// they are trusted, SSH-39). `None` for an empty label.
    pub fn environment_badge(&self, label: &str) -> Option<EnvironmentBadge> {
        match resolve_type(label, &[], self.personal_types()) {
            Ok(environment) => environment.map(EnvironmentBadge::Type),
            Err(TypeRefusal::Unknown { .. }) => Some(EnvironmentBadge::Unknown {
                label: label.to_owned(),
            }),
            Err(TypeRefusal::Broken(problem)) => Some(EnvironmentBadge::Broken(problem)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tone;

    #[test]
    fn a_badge_names_the_type_or_says_why_not() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::load(dir.path(), &[]);
        match config.environment_badge("prod") {
            Some(EnvironmentBadge::Type(environment)) => {
                assert_eq!(environment.id, "prod");
                assert_eq!(environment.tone, Tone::Red);
                assert!(environment.guarded);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(config.environment_badge(""), None);
        assert_eq!(
            config.environment_badge("staging"),
            Some(EnvironmentBadge::Unknown {
                label: "staging".into()
            })
        );
        std::fs::write(dir.path().join("connection-types.toml"), "not toml [").unwrap();
        let config = Config::load(dir.path(), &[]);
        assert!(matches!(
            config.environment_badge("prod"),
            Some(EnvironmentBadge::Broken(_))
        ));
    }
}
