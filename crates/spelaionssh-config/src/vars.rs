//! Per-person variables (ADR-017): `${user.<name>}` from the `[vars]` of the personal
//! `user.toml`, `${env:<NAME>}` from the app's environment, and `$$` for a `$`. Reading them and
//! editing the file, which SpelaionDB shares, are `spelaion-files`' (ADR-043). What this product
//! decides is here: an empty value of `[vars]` counts as missing, and `${env:<NAME>}` takes the
//! names `${user.<name>}` does.

use std::collections::BTreeMap;
use std::path::Path;

use spelaion_files::user;
pub use spelaion_files::user::{
    USER_FILE, UserFileError, remove_user_variable, set_user_variables,
};
pub(crate) use spelaion_files::vars::Variable;
pub use spelaion_files::vars::valid_variable_name;
use spelaion_files::vars::{self, VariableError as SharedError};

use crate::invalid::VariableError;
use crate::problem::FileProblem;

/// The `[vars]` of `user.toml`, as loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UserVariables {
    /// Read, or no file: no values yet. An entry whose value is empty is left out: it is
    /// asked for as a missing one.
    Loaded(BTreeMap<String, String>),
    /// The file does not load: nothing that names a `${user.…}` is resolved until it does,
    /// and nothing is written over it.
    Broken(FileProblem),
}

/// Reads the `[vars]` of `personal/user.toml`. No file is no values.
pub(crate) fn load_user_variables(personal: &Path) -> UserVariables {
    match user::load_user_variables(personal) {
        Ok(mut values) => {
            values.retain(|_, value| !value.trim().is_empty());
            UserVariables::Loaded(values)
        }
        Err(problem) => UserVariables::Broken(problem),
    }
}

/// The variables `text` names, each once, in order, or why it is malformed.
pub(crate) fn variables(text: &str) -> Result<Vec<Variable>, VariableError> {
    let found = vars::variables(text).map_err(malformed)?;
    for variable in &found {
        match variable {
            Variable::Env(name) if !valid_variable_name(name) => {
                return Err(VariableError::InvalidName {
                    inside: format!("env:{name}"),
                });
            }
            Variable::Env(_) | Variable::User(_) => {}
        }
    }
    Ok(found)
}

/// `text` with its variables replaced, once: a value is never read again as a variable. The
/// caller has a value for each of [`variables`].
pub(crate) fn expand(
    text: &str,
    user: &BTreeMap<String, String>,
    environment: &BTreeMap<String, String>,
) -> Result<String, VariableError> {
    vars::expand(text, user, &|name| environment.get(name).cloned()).map_err(malformed)
}

/// `text` with a word that every field accepts in place of each variable, and whether it had
/// any: `check` has no person's values.
pub(crate) fn with_stand_ins(text: &str) -> Result<(String, bool), VariableError> {
    let (mut user, mut environment) = (BTreeMap::new(), BTreeMap::new());
    let found = variables(text)?;
    let has_variables = !found.is_empty();
    for variable in found {
        let (values, name) = match variable {
            Variable::User(name) => (&mut user, name),
            Variable::Env(name) => (&mut environment, name),
        };
        values.insert(name, "value".to_owned());
    }
    Ok((expand(text, &user, &environment)?, has_variables))
}

fn malformed(error: SharedError) -> VariableError {
    match error {
        SharedError::Unclosed => VariableError::Unclosed,
        SharedError::NotAVariable { inside } => VariableError::NotAVariable { inside },
        SharedError::InvalidName { inside } => VariableError::InvalidName { inside },
        // Only of a variable the caller did not ask for: it is not replaced by anything.
        SharedError::Missing { variables } => VariableError::NotAVariable {
            inside: variables
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", "),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shared reader takes any name the system may have; the files here never could.
    #[test]
    fn a_malformed_variable_says_what_to_write() {
        for (text, expected) in [
            ("${user.name", "not closed"),
            ("${other}", "not a variable"),
            ("${}", "not a variable"),
            ("${user.}", "no valid name"),
            ("${env:}", "no valid name"),
            ("${user.a b}", "no valid name"),
            ("${user.ä}", "no valid name"),
            ("${env:a b}", "`${env:a b}` has no valid name"),
            ("${env:ProgramFiles(x86)}", "no valid name"),
            ("${user.fine}${env:a=b}", "no valid name"),
        ] {
            let error = variables(text).unwrap_err().to_string();
            assert!(error.contains(expected), "{text}: {error}");
            assert_eq!(with_stand_ins(text).unwrap_err().to_string(), error);
        }
    }

    #[test]
    fn stand_ins_are_plain_words() {
        for (text, expected, any) in [
            ("${user.name}@db-${env:REGION}", "value@db-value", true),
            ("cost $$5 and $x", "cost $5 and $x", false),
            ("", "", false),
        ] {
            assert_eq!(with_stand_ins(text), Ok((expected.to_owned(), any)));
        }
    }

    /// A variable with no value is refused, never left out of the text.
    #[test]
    fn a_variable_nobody_gave_a_value_is_never_replaced_by_nothing() {
        let none = BTreeMap::new();
        assert!(expand("a${env:B}", &none, &none).is_err());
        assert!(expand("a${user.b}", &none, &none).is_err());
    }
}
