//! Every value a connection needs that this person has not given, asked once (TEAM-8, ADR-014):
//! the `${user.*}` variables with no value and the named secrets (`keychain:<name>`) not in the
//! keychain, all together; and what they type, saved: variables to `user.toml`, secrets to the
//! keychain, each read back.
//!
//! Only what the connection asked for is saved: a variable or an entry it does not need is
//! refused before anything is written, so no window can write a value into another connection's
//! entry, nor a server's own. And the settings' list of named secrets is the files' names, never
//! the keychain's values: a secret is never read here, only whether its entry holds one.

use std::collections::BTreeMap;

use spelaion_transport::Secret;
use spelaionssh_config::{
    ClusterError, ClusterKey, Config, ConnectionKey, NamedSecret, ResolveError, UserFileError,
    remove_user_variable, set_user_variables,
};

use crate::entries;
use crate::secrets::{Keychain, KeychainError, keychain_said, remember};

/// What a connection needs that this person has not given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MissingValues {
    /// `${user.<name>}` variables with no value, by name.
    pub variables: Vec<String>,
    /// Named secrets whose entry the keychain does not hold.
    pub secrets: Vec<NamedSecret>,
}

impl MissingValues {
    pub fn is_empty(&self) -> bool {
        self.variables.is_empty() && self.secrets.is_empty()
    }
}

/// What the person typed for a connection's [`MissingValues`].
#[derive(Debug, Default)]
pub struct GivenValues {
    /// By name, without `user.`.
    pub variables: BTreeMap<String, String>,
    /// By keychain entry, as [`NamedSecret::entry`] names it.
    pub secrets: Vec<(String, Secret)>,
}

/// Why the values were not saved. Before anything is written, a value the connection did not
/// ask for refuses them all; after, what failed is named. No message holds a value.
#[derive(Debug, thiserror::Error)]
pub enum OnboardingError {
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    /// The cluster entry is not one whose values can be asked for now (SSH-199).
    #[error(transparent)]
    Cluster(#[from] ClusterError),
    /// A variable or a secret the connection does not need now: nothing was saved.
    #[error("{what} is not something this connection asked for: nothing was saved")]
    NotAsked { what: String },
    #[error("the variables were not saved: {0}")]
    Variables(#[from] UserFileError),
    #[error("the secret {name} was not saved: {}", keychain_said(source))]
    Keychain { name: String, source: KeychainError },
    /// The entry is not a named secret of any connection this person can use.
    #[error("{entry} is not a named secret of your connections")]
    NotNamed { entry: String },
}

/// What `key` needs that is not given yet. With no keychain at all, no secret is listed: a
/// connection that names one is refused when it connects, naming the other ways to log in.
pub fn missing_values(
    config: &Config,
    key: &ConnectionKey,
    keychain: &dyn Keychain,
) -> Result<MissingValues, ResolveError> {
    let needs = config.needs(key)?;
    let secrets = if keychain.available() {
        needs
            .secrets
            .into_iter()
            // An entry the keychain cannot read now is asked again: typing it saves it.
            .filter(|secret| {
                !matches!(
                    entries::is_saved(keychain, config.personal_folder(), &secret.entry),
                    Ok(true)
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok(MissingValues {
        variables: needs.variables,
        secrets,
    })
}

/// Saves what the person typed for `key`: every variable and secret must be one `key` misses
/// now, or nothing is saved. Variables are written first (one file, read back), then each
/// secret (read back).
pub fn give_values(
    config: &Config,
    key: &ConnectionKey,
    keychain: &dyn Keychain,
    given: GivenValues,
) -> Result<(), OnboardingError> {
    let missing = missing_values(config, key, keychain)?;
    for name in given.variables.keys() {
        if !missing.variables.contains(name) {
            return Err(OnboardingError::NotAsked {
                what: format!("the variable ${{user.{name}}}"),
            });
        }
    }
    let mut named = Vec::with_capacity(given.secrets.len());
    for (entry, secret) in given.secrets {
        let Some(asked) = missing.secrets.iter().find(|asked| asked.entry == entry) else {
            return Err(OnboardingError::NotAsked {
                what: format!("the keychain entry {entry}"),
            });
        };
        named.push((asked.name.clone(), entry, secret));
    }
    if !given.variables.is_empty() {
        set_user_variables(config.personal_folder(), &given.variables)?;
    }
    for (name, entry, secret) in named {
        remember(keychain, &entry, &secret)
            .map_err(|source| OnboardingError::Keychain { name, source })?;
    }
    Ok(())
}

/// The `${user.*}` variables cluster `key` misses, by name (SSH-199): a cluster names no
/// secret. Empty when it resolves; refused, as resolving it is, when it cannot be used for
/// another reason (its folder untrusted, a change to review, a file that is not valid).
pub fn cluster_missing_values(
    config: &Config,
    key: &ClusterKey,
) -> Result<Vec<String>, ClusterError> {
    match config.resolve_cluster(key) {
        Ok(_) => Ok(Vec::new()),
        // The configuration names them as written (`user.<name>`); `user.toml` by name.
        Err(ClusterError::MissingVariables { names }) => Ok(names
            .into_iter()
            .map(|name| {
                name.strip_prefix("user.")
                    .map(str::to_owned)
                    .unwrap_or(name)
            })
            .collect()),
        Err(error) => Err(error),
    }
}

/// Saves what the person typed for cluster `key`'s missing variables to `user.toml`; only
/// variables `key` misses now are taken, or nothing is saved.
pub fn give_cluster_values(
    config: &Config,
    key: &ClusterKey,
    variables: &BTreeMap<String, String>,
) -> Result<(), OnboardingError> {
    let missing = cluster_missing_values(config, key)?;
    for name in variables.keys() {
        if !missing.contains(name) {
            return Err(OnboardingError::NotAsked {
                what: format!("the variable ${{user.{name}}}"),
            });
        }
    }
    if !variables.is_empty() {
        set_user_variables(config.personal_folder(), variables)?;
    }
    Ok(())
}

/// A named secret of this person's connections, and whether the keychain holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSecret {
    pub secret: NamedSecret,
    /// `None` when the keychain could not say (none here, or it failed).
    pub stored: Option<bool>,
}

/// Every named secret this person's connections use (personal ones, and trusted, unchanged
/// team folders'), with whether each is in the keychain. No value is read out.
pub fn named_secrets(config: &Config, keychain: &dyn Keychain) -> Vec<StoredSecret> {
    let available = keychain.available();
    config
        .named_secrets()
        .into_iter()
        .map(|secret| {
            let stored = if available {
                entries::is_saved(keychain, config.personal_folder(), &secret.entry).ok()
            } else {
                None
            };
            StoredSecret { secret, stored }
        })
        .collect()
}

/// The named secret of entry `entry`, if this person's connections use it.
fn named(config: &Config, entry: &str) -> Result<NamedSecret, OnboardingError> {
    config
        .named_secrets()
        .into_iter()
        .find(|secret| secret.entry == entry)
        .ok_or_else(|| OnboardingError::NotNamed {
            entry: entry.to_owned(),
        })
}

/// Changes a named secret's value, for every connection that names it.
pub fn set_named_secret(
    config: &Config,
    keychain: &dyn Keychain,
    entry: &str,
    secret: &Secret,
) -> Result<(), OnboardingError> {
    let named = named(config, entry)?;
    remember(keychain, &named.entry, secret).map_err(|source| OnboardingError::Keychain {
        name: named.name,
        source,
    })
}

/// Removes a named secret from the keychain: it is asked again the next time a connection
/// needs it.
pub fn forget_named_secret(
    config: &Config,
    keychain: &dyn Keychain,
    entry: &str,
) -> Result<(), OnboardingError> {
    let named = named(config, entry)?;
    if !keychain.available() {
        return Err(OnboardingError::Keychain {
            name: named.name,
            source: KeychainError::Unavailable,
        });
    }
    entries::forget(keychain, config.personal_folder(), &named.entry).map_err(|source| {
        OnboardingError::Keychain {
            name: named.name,
            source,
        }
    })
}

/// Removes a variable's value from `user.toml`: it is asked again the next time a connection
/// names it.
pub fn forget_variable(config: &Config, name: &str) -> Result<(), OnboardingError> {
    remove_user_variable(config.personal_folder(), name)?;
    Ok(())
}
