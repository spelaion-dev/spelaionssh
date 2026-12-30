//! A saved password is only for the server it was saved for (SEC-1). The keychain names it by its
//! place (a server's path, a profile's proxy or the number of a hop), and the files can put
//! another server in that place. What a change of the files does to the passwords of its places is
//! decided here; the core does it, over the keychain. No secret passes through here.
//!
//! Two servers are the same when they have the same host, port and user (and, for a proxy, the
//! same kind), as they are written. What a variable of them is worth is not looked at.

use std::fmt;

use spelaion_files::reference::SecretReference;

use crate::inherit::InheritedServer;
use crate::{
    Config, ConnectionKey, PasswordRef, ProfileFile, ProfileHop, ProfileProxy, Protocol,
    ResolveError, SecretOwner, ServerFile,
};

const SSH_PORT: u16 = 22;

/// Whose a password of a network profile is, by its place in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PasswordPlace {
    Proxy,
    /// The hop of this number, from 0.
    Hop(usize),
}

impl PasswordPlace {
    /// Its entry of the keychain, in the personal profile `profile`.
    pub fn entry(self, profile: &str) -> String {
        let profile = profile.to_owned();
        match self {
            Self::Proxy => SecretOwner::ProfileProxy {
                layer: None,
                profile,
            },
            Self::Hop(hop) => SecretOwner::ProfileHop {
                layer: None,
                profile,
                hop,
            },
        }
        .own_entry()
    }
}

impl fmt::Display for PasswordPlace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Proxy => f.write_str("the proxy"),
            Self::Hop(hop) => write!(f, "hop {}", hop + 1),
        }
    }
}

/// What a change of a network profile does to its passwords in the keychain.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PasswordChanges {
    /// The places that read their entry and have another server than before, or are new. Whatever is
    /// there is not of that server: it goes **before the file is written**, or it is not written.
    pub another: Vec<PasswordPlace>,
    /// Where the password of a server that only changed its place was, and where it goes. Each of
    /// these is one of `another` too.
    pub moved: Vec<(PasswordPlace, PasswordPlace)>,
    /// The places that read their entry no more. What is there is of no use, and harms nobody
    /// while it is: a place that reads it again is one of `another`.
    pub unused: Vec<PasswordPlace>,
}

/// Whether a reference is `keychain`: the entry of its own place. Any other names something that
/// is the person's to share, and never changes with a place.
fn is_own(password: Option<&PasswordRef>) -> bool {
    password
        .is_some_and(|password| matches!(password.secret.parse(), Ok(SecretReference::Keychain)))
}

/// Whom a password is sent to.
#[derive(PartialEq, Eq)]
enum SentTo {
    Proxy {
        kind: crate::ProfileProxyKind,
        host: String,
        port: u16,
        user: Option<String>,
    },
    Server {
        host: String,
        port: u16,
        user: Option<String>,
    },
}

/// As it is used: with no space around.
fn trimmed(text: &str) -> String {
    text.trim().to_owned()
}

impl From<&ProfileProxy> for SentTo {
    fn from(proxy: &ProfileProxy) -> Self {
        let ProfileProxy {
            kind,
            host,
            port,
            user,
            password: _,
        } = proxy;
        Self::Proxy {
            kind: *kind,
            host: trimmed(host),
            port: *port,
            user: user.as_deref().map(trimmed),
        }
    }
}

impl From<&ProfileHop> for SentTo {
    fn from(hop: &ProfileHop) -> Self {
        Self::Server {
            host: trimmed(&hop.host),
            port: hop.port.unwrap_or(SSH_PORT),
            user: Some(trimmed(&hop.user)),
        }
    }
}

/// The places of `profile` that read their own entry, and whom each password is sent to.
fn own_places(profile: &ProfileFile) -> Vec<(PasswordPlace, SentTo)> {
    let way = profile.way_as_written();
    let proxy = way
        .proxy
        .iter()
        .filter(|proxy| is_own(proxy.password.as_ref()))
        .map(|proxy| (PasswordPlace::Proxy, proxy.into()));
    let hops = way
        .hops
        .iter()
        .enumerate()
        .filter(|(_, hop)| is_own(hop.password.as_ref()))
        .map(|(n, hop)| (PasswordPlace::Hop(n), hop.into()));
    proxy.chain(hops).collect()
}

/// What happens to the passwords of a profile that said `was` (`None`: it is new) and says `now`
/// (`None`: it is deleted).
pub fn password_changes(was: Option<&ProfileFile>, now: Option<&ProfileFile>) -> PasswordChanges {
    let old = was.map(own_places).unwrap_or_default();
    let new = now.map(own_places).unwrap_or_default();
    let mut changes = PasswordChanges::default();
    for (place, server) in &new {
        if old
            .iter()
            .any(|(other, was)| other == place && was == server)
        {
            continue;
        }
        changes.another.push(*place);
        if let Some((from, _)) = old.iter().find(|(_, other)| other == server) {
            changes.moved.push((*from, *place));
        }
    }
    changes.unused = old
        .iter()
        .map(|(place, _)| *place)
        .filter(|place| !new.iter().any(|(other, _)| other == place))
        .collect();
    changes
}

/// `profile`, with the password of each of `places` asked each time instead of read from its entry.
pub(crate) fn asking_at(mut profile: ProfileFile, places: &[PasswordPlace]) -> ProfileFile {
    let mut way = profile.way_as_written();
    for place in places {
        let password = match place {
            PasswordPlace::Proxy => way.proxy.as_mut().map(|proxy| &mut proxy.password),
            PasswordPlace::Hop(hop) => way.hops.get_mut(*hop).map(|hop| &mut hop.password),
        };
        if let Some(password) = password {
            *password = Some(PasswordRef::new("prompt"));
        }
    }
    profile.set_way(way);
    profile
}

/// What a change of a server does to the password saved at its path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnPassword {
    /// It is for the same server, or it was not read and still is not.
    Stays,
    /// The server reads it, and is another than before or did not read it: as
    /// [`PasswordChanges::another`].
    Another,
    /// The server reads it no more: as [`PasswordChanges::unused`].
    Unused,
}

/// All that a server's own file says of whom the password at its path is sent to, and if it is read.
fn written(
    server: &ServerFile,
) -> (
    Option<Protocol>,
    &str,
    Option<u16>,
    Option<&str>,
    Option<&PasswordRef>,
) {
    (
        server.protocol,
        &server.host,
        server.port,
        server.user.as_deref(),
        server.password.as_ref(),
    )
}

/// Whom the password saved at a server's path is sent to; `None` when it is not read.
fn reads_own(server: &InheritedServer) -> Option<SentTo> {
    let server = server.server();
    let logs_in = match server.protocol.unwrap_or_default() {
        Protocol::Ssh => true,
        Protocol::Telnet | Protocol::Local => false,
    };
    (logs_in && is_own(server.password.as_ref())).then(|| SentTo::Server {
        host: trimmed(&server.host),
        port: server.port.unwrap_or(SSH_PORT),
        user: server.user.as_deref().map(trimmed),
    })
}

impl Config {
    /// Whether the server `key` reads the password saved at its path, as its file and the folders
    /// above it say.
    pub fn reads_own_password(&self, key: &ConnectionKey) -> bool {
        self.inherited(key)
            .is_ok_and(|server| reads_own(&server).is_some())
    }

    /// What saving `server` as `key` does to the password saved at its path, with what both take
    /// from the folders above. An error when that cannot be told, because one of those files does
    /// not load: then nothing is saved, for a password would go to another server or be lost.
    pub fn own_password_after(
        &self,
        key: &ConnectionKey,
        server: &ServerFile,
    ) -> Result<OwnPassword, ResolveError> {
        // What says whom it is sent to is as it was: whatever the folders add is the same to both.
        if self
            .server(key)
            .is_some_and(|was| written(was) == written(server))
        {
            return Ok(OwnPassword::Stays);
        }
        let (was, now) = (self.inherited(key)?, self.inherited_if(key, server)?);
        match (reads_own(&was), reads_own(&now)) {
            (was, Some(now)) if was.as_ref() != Some(&now) => Ok(OwnPassword::Another),
            (Some(_), None) => Ok(OwnPassword::Unused),
            (Some(_), Some(_)) | (None, None) | (None, Some(_)) => Ok(OwnPassword::Stays),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::parse_profile;
    use PasswordPlace::{Hop, Proxy};

    fn profile(text: &str) -> ProfileFile {
        parse_profile(Path::new("a.toml"), &format!("schema_version = 1\n{text}")).unwrap()
    }

    fn hop(host: &str, rest: &str) -> String {
        format!("[[hops]]\nhost = \"{host}\"\nuser = \"u\"\nauth = [\"password\"]\n{rest}")
    }

    const OWN: &str = "password = { secret = \"keychain\" }\n";

    fn changes(was: &[String], now: &[String]) -> PasswordChanges {
        password_changes(Some(&profile(&was.concat())), Some(&profile(&now.concat())))
    }

    #[test]
    fn a_password_stays_only_with_the_same_host_port_and_user() {
        let was = [hop("a", OWN)];
        assert_eq!(changes(&was, &was), PasswordChanges::default());
        // 22 is what one with no port has, and a key or a command changes nobody it is sent to.
        assert_eq!(
            changes(
                &was,
                &[hop(
                    "a",
                    &format!("port = 22\nidentity_file = \"~/k\"\n{OWN}")
                )]
            ),
            PasswordChanges::default()
        );
        for now in [
            hop("b", OWN),
            hop("A", OWN),
            hop("a", &format!("port = 2222\n{OWN}")),
            hop("a", OWN).replace("\"u\"", "\"root\""),
        ] {
            assert_eq!(
                changes(&was, std::slice::from_ref(&now)),
                PasswordChanges {
                    another: vec![Hop(0)],
                    ..Default::default()
                },
                "{now}"
            );
        }
    }

    #[test]
    fn a_proxy_is_another_with_another_kind_host_port_or_user() {
        let proxy = |kind: &str, host: &str, port: u16, user: &str| {
            format!(
                "[proxy]\ntype = \"{kind}\"\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\n{OWN}"
            )
        };
        let was = [proxy("http", "p", 8080, "u")];
        assert_eq!(changes(&was, &was), PasswordChanges::default());
        for now in [
            proxy("socks5", "p", 8080, "u"),
            proxy("http", "q", 8080, "u"),
            proxy("http", "p", 8081, "u"),
            proxy("http", "p", 8080, "v"),
        ] {
            assert_eq!(changes(&was, &[now]).another, [Proxy]);
        }
        // The same words as a hop's are still another's.
        let to_hop = changes(&was, &[hop("p", &format!("port = 8080\n{OWN}"))]);
        assert_eq!(to_hop.another, [Hop(0)]);
        assert_eq!(to_hop.moved, []);
        assert_eq!(to_hop.unused, [Proxy]);
    }

    #[test]
    fn a_password_goes_with_its_hop() {
        let (a, b, c) = (hop("a", OWN), hop("b", OWN), hop("c", OWN));
        let all = [a.clone(), b.clone(), c.clone()];
        assert_eq!(
            changes(&all, &[b.clone(), a.clone(), c.clone()]),
            PasswordChanges {
                another: vec![Hop(0), Hop(1)],
                moved: vec![(Hop(1), Hop(0)), (Hop(0), Hop(1))],
                unused: vec![],
            }
        );
        assert_eq!(
            changes(&all, &[b.clone(), c.clone()]),
            PasswordChanges {
                another: vec![Hop(0), Hop(1)],
                moved: vec![(Hop(1), Hop(0)), (Hop(2), Hop(1))],
                unused: vec![Hop(2)],
            }
        );
        assert_eq!(
            changes(&all, &[hop("new", OWN), a, b, c]),
            PasswordChanges {
                another: vec![Hop(0), Hop(1), Hop(2), Hop(3)],
                moved: vec![(Hop(0), Hop(1)), (Hop(1), Hop(2)), (Hop(2), Hop(3))],
                unused: vec![],
            }
        );
    }

    #[test]
    fn a_place_that_did_not_read_its_entry_starts_with_none() {
        let named = "password = { secret = \"keychain:shared\" }\n";
        for before in ["", "password = { secret = \"prompt\" }\n", named] {
            let (was, now) = ([hop("a", before)], [hop("a", OWN)]);
            assert_eq!(changes(&was, &now).another, [Hop(0)], "{before}");
            assert_eq!(changes(&now, &was).unused, [Hop(0)], "{before}");
        }
        // A named one is the person's: no change of a place touches it.
        assert_eq!(
            changes(&[hop("a", named)], &[hop("b", named)]),
            PasswordChanges::default()
        );
    }

    #[test]
    fn a_new_profile_starts_with_none_and_a_deleted_one_uses_none() {
        let one = profile(&[hop("a", OWN), hop("b", "")].concat());
        assert_eq!(password_changes(None, Some(&one)).another, [Hop(0)]);
        assert_eq!(password_changes(Some(&one), None).unused, [Hop(0)]);
    }
}
