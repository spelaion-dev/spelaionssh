//! Every missing value asked once (SSH-85, TEAM-8, ADR-014): what a connection needs that the
//! person has not given, and what they type for it, passed to the core, which decides what is
//! asked and saves only that. And the settings' page of this person's variables and named
//! secrets. A secret typed arrives as [`SecretText`] and never comes back: the page is told
//! whether a named secret is kept, never its value.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{personal_folder, remove_user_variable, set_user_variables};
use spelaionssh_core::onboarding::{GivenValues, OnboardingError};
use spelaionssh_desktop_macros::command;
use tauri::State;

use crate::connections::ConnectionKeyItem;
use crate::error::{CmdResult, CommandError};
use crate::prompts::SecretText;
use crate::sessions::{Sessions, core, load_config, not_opened};

/// A secret named in a file (`keychain:<name>`), shared by every connection that names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct NamedSecretItem {
    /// As the file names it.
    pub name: String,
    /// Its keychain entry: what the page sends back with the value typed.
    pub entry: String,
}

/// What a connection needs that the person has not given: asked together, once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct MissingValuesItem {
    /// `${user.<name>}` variables with no value, by name.
    pub variables: Vec<String>,
    /// Named secrets not in the keychain.
    pub secrets: Vec<NamedSecretItem>,
}

/// A value typed for a named secret.
#[derive(Debug, Deserialize, Type)]
pub struct GivenSecret {
    pub entry: String,
    pub secret: SecretText,
}

/// A variable of `user.toml`, as this person gave it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct VariableItem {
    pub name: String,
    pub value: String,
}

/// Whether the keychain holds a named secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum StoredItem {
    Kept,
    Missing,
    /// The keychain could not say: there is none here, or it failed.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct StoredSecretItem {
    pub name: String,
    pub entry: String,
    pub stored: StoredItem,
}

/// This person's values: their variables and the named secrets their connections use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UserValuesItem {
    pub variables: Vec<VariableItem>,
    pub secrets: Vec<StoredSecretItem>,
    /// `user.toml` does not load: why. Its variables are not listed, and nothing is written
    /// over it.
    pub variables_problem: Option<crate::problems::FileProblemItem>,
}

fn reloaded(state: &State<'_, Option<Sessions>>) -> CmdResult<spelaionssh_core::Core> {
    let core = core(state)?;
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    core.reload(load_config(&personal));
    Ok(core)
}

fn not_saved(error: OnboardingError) -> CommandError {
    match error {
        OnboardingError::Resolve(error) => not_opened(error),
        OnboardingError::NotAsked { .. }
        | OnboardingError::Variables(_)
        | OnboardingError::Keychain { .. }
        | OnboardingError::NotNamed { .. } => CommandError::NotSaved {
            detail: error.to_string(),
        },
    }
}

/// What the connection needs that the person has not given, with the files as they are now.
#[command]
pub async fn missing_values(
    key: ConnectionKeyItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<MissingValuesItem> {
    let missing = reloaded(&state)?
        .missing_values(&key.into())
        .map_err(not_opened)?;
    Ok(MissingValuesItem {
        variables: missing.variables,
        secrets: missing
            .secrets
            .into_iter()
            .map(|secret| NamedSecretItem {
                name: secret.name,
                entry: secret.entry,
            })
            .collect(),
    })
}

/// Saves what the person typed for the connection's missing values: variables to `user.toml`,
/// secrets to the keychain. A value the connection does not ask for now saves nothing.
#[command]
pub async fn give_values(
    key: ConnectionKeyItem,
    variables: BTreeMap<String, String>,
    secrets: Vec<GivenSecret>,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let given = GivenValues {
        variables,
        secrets: secrets
            .into_iter()
            .map(|given| (given.entry, given.secret.into_secret()))
            .collect(),
    };
    reloaded(&state)?
        .give_values(&key.into(), given)
        .map_err(not_saved)
}

/// This person's variables and the named secrets their connections use (never a value).
#[command]
pub async fn user_values(state: State<'_, Option<Sessions>>) -> CmdResult<UserValuesItem> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let config = load_config(&personal);
    let (variables, variables_problem) = match config.user_variables() {
        Some(vars) => (
            vars.iter()
                .map(|(name, value)| VariableItem {
                    name: name.clone(),
                    value: value.clone(),
                })
                .collect(),
            None,
        ),
        None => (
            Vec::new(),
            config
                .problems()
                .into_iter()
                .find(|problem| problem.file.ends_with(spelaionssh_config::USER_FILE))
                .map(|problem| (&problem).into()),
        ),
    };
    let core = core(&state)?;
    core.reload(config);
    let secrets = core
        .named_secrets()
        .into_iter()
        .map(|stored| StoredSecretItem {
            name: stored.secret.name,
            entry: stored.secret.entry,
            stored: match stored.stored {
                Some(true) => StoredItem::Kept,
                Some(false) => StoredItem::Missing,
                None => StoredItem::Unknown,
            },
        })
        .collect();
    Ok(UserValuesItem {
        variables,
        secrets,
        variables_problem,
    })
}

/// Gives a variable a new value in `user.toml`, keeping the rest of the file.
#[command]
pub async fn set_variable(name: String, value: String) -> CmdResult<()> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    set_user_variables(&personal, &BTreeMap::from([(name, value)]))
        .map(|_| ())
        .map_err(|error| CommandError::NotSaved {
            detail: error.to_string(),
        })
}

/// Removes a variable from `user.toml`: it is asked again when a connection names it.
#[command]
pub async fn forget_variable(name: String) -> CmdResult<()> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    remove_user_variable(&personal, &name)
        .map(|_| ())
        .map_err(|error| CommandError::NotSaved {
            detail: error.to_string(),
        })
}

/// Changes a named secret, for every connection that names it.
#[command]
pub async fn set_named_secret(
    entry: String,
    secret: SecretText,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    reloaded(&state)?
        .set_named_secret(&entry, &secret.into_secret())
        .map_err(not_saved)
}

/// Removes a named secret from the keychain: it is asked again when a connection needs it.
#[command]
pub async fn forget_named_secret(
    entry: String,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    reloaded(&state)?
        .forget_named_secret(&entry)
        .map_err(not_saved)
}
