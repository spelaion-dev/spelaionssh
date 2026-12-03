//! The person's keys, for the keys page (AUTH-9, SSH-135): every key file a server names (after
//! its variables are replaced) and the default ones, each with its public part, the servers that
//! use it and whether it is unlocked now. Nothing here reads a private key: the transport's
//! [`key_file`] reads only the public part, and asks nothing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use spelaion_transport::{KeyFile, default_key_files, key_file};
use spelaionssh_config::{Config, Listing, ResolvedEndpoint};

use crate::UnlockedKeys;

/// A key file the keys page lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEntry {
    /// As the files name it (or as the default is found).
    pub path: PathBuf,
    /// Its public part, or why it cannot be read.
    pub file: KeyFile,
    /// The names of the servers whose route uses it, sorted.
    pub servers: Vec<String>,
    /// One of the files a connection tries when its server names no key.
    pub default: bool,
    /// Unlocked until the app closes now (SSH-134).
    pub unlocked: bool,
}

/// The keys `config`'s servers name and the default ones, sorted by path. A server that does
/// not resolve (a team folder not trusted or changed, a variable without its value) names
/// nothing here: its files are not used either.
pub fn keys(config: &Config, unlocked: &UnlockedKeys) -> Vec<KeyEntry> {
    let mut named: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for summary in config.list() {
        let Listing::Server(_) = summary.listing else {
            continue;
        };
        let Ok(connection) = config.resolve(&summary.key) else {
            continue;
        };
        let server = match &connection.endpoint {
            ResolvedEndpoint::Ssh { server } => Some(server),
            ResolvedEndpoint::Telnet { .. } => None,
        };
        for hop in connection.route.hops.iter().chain(server) {
            if let Some(path) = &hop.identity_file {
                let servers = named.entry(path.clone()).or_default();
                if !servers.contains(&connection.name) {
                    servers.push(connection.name.clone());
                }
            }
        }
    }
    let defaults = default_key_files();
    for path in &defaults {
        named.entry(path.clone()).or_default();
    }
    named
        .into_iter()
        .map(|(path, mut servers)| {
            servers.sort();
            KeyEntry {
                file: key_file(&path),
                default: defaults.contains(&path),
                unlocked: unlocked.is_unlocked(&canonical(&path)),
                servers,
                path,
            }
        })
        .collect()
}

/// The path the transport keeps a key's passphrase by: its canonical one.
pub fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
