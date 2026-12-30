//! A saved password is only used for the server it was saved for: the core's side of changing a
//! network profile or a server, over the keychain. What a change does to each password is the
//! configuration's to say ([`password_changes`], [`Config::own_password_after`]).
//!
//! The order is what keeps the rule, whatever stops halfway:
//!
//! 1. what is at a place that gets another server is removed; if it cannot be, nothing is written;
//! 2. the file is written;
//! 3. the password of a server that only changed its place goes to the new one.
//!
//! Stopped anywhere, a password is asked again, never sent to another server. If the file is not
//! written, what was removed is put back, but only while the file still says what it said.
//!
//! What no place reads any more is removed at the end. One the keychain does not remove is told by
//! its entry's name: it harms nobody meanwhile, for a place that reads it again starts at 1.
//!
//! The keychain may wait for the person: no lock is held while it is asked, and the file is looked
//! at again after it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use spelaion_transport::Secret;
use spelaionssh_config::{
    Config, ConnectionKey, LayerError, LeftPassword, OwnPassword, PasswordPlace, ProfileError,
    ProfileFile, ResolveError, ResolvedConnection, ResolvedEndpoint, ResolvedHop, ResolvedProxy,
    ResolvedRoute, SecretRef, ServerFile, password_changes, personal_profile_on_disk,
    save_personal_profile, server_password_entry,
};

use crate::Core;
use crate::entries;
use crate::left::forget;
use crate::route::RouteSecrets;
use crate::secrets::{
    Keychain, KeychainError, Programs, ReadSecrets, SecretError, keychain_said,
    read_route_secrets_with, read_secrets_with, remember,
};

/// Why a network profile was not saved or deleted. Its file is as it was.
#[derive(Debug, thiserror::Error)]
pub enum ProfileChangeError {
    #[error(transparent)]
    Profile(#[from] ProfileError),
    /// There is one with that name, or with one that this system takes for the same.
    #[error("there is already a network profile `{name}`")]
    Exists { name: String },
    #[error("the network profile `{name}` changed since it was read: open it again")]
    Changed { name: String },
    /// The keychain did not remove the password saved at `place`, which would be sent to the server
    /// that is there now.
    #[error(
        "the password saved for {place} of the network profile `{name}` is of another server and \
         was not removed, so nothing was saved: {}",
        keychain_said(source)
    )]
    PasswordLeft {
        name: String,
        place: PasswordPlace,
        source: KeychainError,
    },
}

/// Why a server's changes were not saved.
#[derive(Debug, thiserror::Error)]
pub enum ServerSaveError {
    #[error(transparent)]
    Layer(#[from] LayerError),
    /// Whether it is another server cannot be told: a file above it does not load.
    #[error("whether {key} is another server now cannot be told, so nothing was saved: {source}")]
    Unknown {
        key: ConnectionKey,
        source: Box<ResolveError>,
    },
    #[error("{key} changed while it was being saved: open it again")]
    Changed { key: ConnectionKey },
    /// The keychain did not remove the password saved at its path, which would be sent to the
    /// server that is there now.
    #[error(
        "the password saved for {key} is of the server it was and was not removed, so nothing was \
         saved: {}",
        keychain_said(source)
    )]
    PasswordLeft {
        key: ConnectionKey,
        source: KeychainError,
    },
}

/// A network profile saved, and what the keychain did not do of its passwords.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileSaved {
    /// Where a server is that only changed its place, and whose saved password did not go with it:
    /// it is asked again.
    pub passwords_lost: Vec<PasswordPlace>,
    /// The entries that the profile reads no more and may still be there.
    pub passwords_left: Vec<String>,
}

/// Saves `now` as the personal profile `name`, which said `was` when it was read (`None`: there was
/// none).
fn save_profile(
    keychain: &dyn Keychain,
    personal: &Path,
    name: &str,
    was: Option<&ProfileFile>,
    now: &ProfileFile,
) -> Result<ProfileSaved, ProfileChangeError> {
    let says = |file: Option<&ProfileFile>| {
        personal_profile_on_disk(personal, name).is_ok_and(|disk| disk.as_ref() == file)
    };
    let not_as_it_was = || match was {
        None => ProfileChangeError::Exists { name: name.into() },
        Some(_) => ProfileChangeError::Changed { name: name.into() },
    };
    if personal_profile_on_disk(personal, name)?.as_ref() != was {
        return Err(not_as_it_was());
    }
    let changes = password_changes(was, Some(now));

    // Read before any is removed: two can change places.
    let mut held: BTreeMap<PasswordPlace, Secret> = BTreeMap::new();
    // One that cannot be read is removed all the same, and asked.
    let mut unread: BTreeSet<PasswordPlace> = BTreeSet::new();
    let from = changes.moved.iter().map(|(from, _)| from);
    if keychain.available() {
        for place in changes.another.iter().chain(from) {
            if held.contains_key(place) {
                continue;
            }
            match entries::look(keychain, personal, &place.entry(name)) {
                Ok(Some(secret)) => {
                    held.insert(*place, secret);
                }
                Ok(None) => {}
                Err(_) => {
                    unread.insert(*place);
                }
            }
        }
    }
    // One that is not put back is asked again, as any the keychain loses.
    let put_back = || {
        for place in &changes.another {
            if let Some(secret) = held.get(place) {
                let _ = remember(keychain, &place.entry(name), secret);
            }
        }
    };
    for place in &changes.another {
        if let Err(source) = entries::forget(keychain, personal, &place.entry(name)) {
            if says(was) {
                put_back();
            }
            return Err(ProfileChangeError::PasswordLeft {
                name: name.into(),
                place: *place,
                source,
            });
        }
    }
    // The keychain may have waited for the person meanwhile. What was removed stays so: whose it
    // would be now is not known.
    if !says(was) {
        return Err(not_as_it_was());
    }
    if let Err(error) = save_personal_profile(personal, name, now) {
        if says(was) {
            put_back();
        }
        return Err(error.into());
    }

    // One that does not go with its server is asked again, and said.
    let follows = |from: &PasswordPlace, to: &PasswordPlace| match held.get(from) {
        Some(secret) => says(Some(now)) && remember(keychain, &to.entry(name), secret).is_ok(),
        None => !unread.contains(from),
    };
    let moved = changes.moved.iter();
    let passwords_lost = moved
        .filter(|(from, to)| !follows(from, to))
        .map(|(_, to)| *to)
        .collect();
    Ok(ProfileSaved {
        passwords_lost,
        passwords_left: forget_unused(keychain, personal, name, &changes.unused),
    })
}

/// Removes what is at `places` of the profile `name`, which nothing reads now; the entries where
/// something may still be.
fn forget_unused(
    keychain: &dyn Keychain,
    personal: &Path,
    name: &str,
    places: &[PasswordPlace],
) -> Vec<String> {
    places
        .iter()
        .map(|place| place.entry(name))
        .filter(|entry| entries::forget(keychain, personal, entry).is_err())
        .collect()
}

/// Whom the passwords of a route are sent to, and where each is read.
struct Recipients {
    proxy: Option<ResolvedProxy>,
    /// In the transport's order: the jump servers, then the server itself for SSH.
    hops: Vec<ResolvedHop>,
}

impl Recipients {
    /// Those of a route alone.
    fn of_route(route: &ResolvedRoute) -> Self {
        Self {
            proxy: route.proxy.clone(),
            hops: route.hops.clone(),
        }
    }

    fn of(connection: &ResolvedConnection) -> Self {
        let mut all = Self::of_route(&connection.route);
        match &connection.endpoint {
            ResolvedEndpoint::Ssh { server } => all.hops.push(server.clone()),
            ResolvedEndpoint::Telnet { .. } => {}
        }
        all
    }

    /// Those of the connection `opened` as the files have it now. They are read again: a change of
    /// them that is under way, or another program's, is not in what the core loaded.
    fn now(personal: &Path, opened: &ResolvedConnection) -> Option<Self> {
        let now = Config::load_now(personal).resolve(&opened.key).ok()?;
        Some(Self::of(&now))
    }

    /// [`Self::now`], of the person's network profile `name` alone.
    fn profiles_now(personal: &Path, name: &str) -> Option<Self> {
        let (now, _) = Config::load_now(personal)
            .resolve_personal_profile(name)
            .ok()?;
        Some(Self::of_route(&now))
    }

    /// Whether `now` has the same server at the hop `hop` (0-based), with its password read from
    /// the same place.
    fn is_same(&self, now: &Self, hop: usize) -> bool {
        match (self.hops.get(hop), now.hops.get(hop)) {
            (Some(opened), Some(now)) => {
                opened.host == now.host
                    && opened.port == now.port
                    && opened.user == now.user
                    && opened.password == now.password
            }
            (Some(_) | None, None) | (None, Some(_)) => false,
        }
    }
}

/// Whether the hop `hop` that `opened` logs in to is still the one that the files have there.
pub(crate) fn is_still_at(personal: &Path, opened: &ResolvedConnection, hop: usize) -> bool {
    Recipients::now(personal, opened).is_some_and(|now| Recipients::of(opened).is_same(&now, hop))
}

/// The secrets of `opened`, read as [`read_secrets_with`] does, less those that are of another
/// server by now. For a connection resolved a while ago: before a question, an agent's approval or
/// what runs before connecting.
pub(crate) fn read_theirs(
    opened: &ResolvedConnection,
    personal: &Path,
    keychain: &dyn Keychain,
    programs: &dyn Programs,
) -> Result<ReadSecrets, SecretError> {
    let environment = |name: &str| std::env::var(name).ok();
    let mut read = read_secrets_with(opened, personal, keychain, &environment, programs)?;
    let now = || Recipients::now(personal, opened);
    keep_only_theirs(&Recipients::of(opened), now, &mut read.secrets);
    Ok(read)
}

/// [`read_theirs`], of `opened`, the route of the person's network profile `name` alone.
pub(crate) fn read_profiles(
    name: &str,
    opened: &ResolvedRoute,
    personal: &Path,
    keychain: &dyn Keychain,
    programs: &dyn Programs,
) -> Result<ReadSecrets, SecretError> {
    let environment = |name: &str| std::env::var(name).ok();
    let mut read = read_route_secrets_with(opened, personal, keychain, &environment, programs)?;
    let now = || Recipients::profiles_now(personal, name);
    keep_only_theirs(&Recipients::of_route(opened), now, &mut read.secrets);
    Ok(read)
}

/// Of the `secrets` just read for `opened`, drops those of the keychain at a place where the files
/// have another server by `now`: they are of that one, and `opened`'s is asked. Its files may have
/// changed since it was resolved, while the person was asked something or a program ran. Looked at
/// after reading, because a change removes the entry before it writes the file.
fn keep_only_theirs(
    opened: &Recipients,
    now: impl FnOnce() -> Option<Recipients>,
    secrets: &mut RouteSecrets,
) {
    let saved = |password: Option<&SecretRef>| matches!(password, Some(SecretRef::Keychain { .. }));
    // The server's is the last one, if it has any.
    let read = secrets.hops.iter_mut().chain([&mut secrets.server]);
    let read: Vec<_> = read
        .zip(&opened.hops)
        .enumerate()
        .filter(|(_, (secret, hop))| secret.is_some() && saved(hop.password.as_ref()))
        .map(|(number, (secret, _))| (number, secret))
        .collect();
    let proxy = opened.proxy.as_ref();
    let from_proxy =
        secrets.proxy.is_some() && saved(proxy.and_then(|proxy| proxy.password.as_ref()));
    if read.is_empty() && !from_proxy {
        return;
    }
    let now = now();
    for (hop, secret) in read {
        if !now.as_ref().is_some_and(|now| opened.is_same(now, hop)) {
            *secret = None;
        }
    }
    if from_proxy && now.is_none_or(|now| now.proxy.as_ref() != proxy) {
        secrets.proxy = None;
    }
}

/// Changes on the configuration last loaded; the caller loads it again afterwards.
impl Core {
    /// Saves `now` as the personal network profile `name`, which said `was` when it was read
    /// (`None`: it is new). A password goes with its server to its new place, and is asked again for
    /// another server.
    pub fn save_profile(
        &self,
        name: &str,
        was: Option<&ProfileFile>,
        now: &ProfileFile,
    ) -> Result<ProfileSaved, ProfileChangeError> {
        save_profile(self.keychain(), &self.personal(), name, was, now)
    }

    /// Deletes the personal network profile `name`, unless a server goes through it, and then its
    /// saved passwords; the entries where the keychain may still have one. One that does not load
    /// is not deleted: which passwords are its own is not known.
    pub fn delete_profile(&self, name: &str) -> Result<Vec<String>, ProfileChangeError> {
        let personal = self.personal();
        let was = personal_profile_on_disk(&personal, name)?;
        self.with_config(|config| config.delete_personal_profile(name))?;
        let unused = password_changes(was.as_ref(), None).unused;
        Ok(forget_unused(self.keychain(), &personal, name, &unused))
    }

    /// Saves `server` as `key`, which is there already
    /// ([`Config::save_server`]). What was done about the password saved at its path, when it was
    /// of the server it was: [`LeftPassword::MayRemain`] only where the server does not read it.
    pub fn save_server(
        &self,
        key: &ConnectionKey,
        server: &ServerFile,
    ) -> Result<LeftPassword, ServerSaveError> {
        let (keychain, personal) = (self.keychain(), self.personal());
        let entry = server_password_entry(key);
        let own = self
            .with_config(|config| config.own_password_after(key, server))
            .map_err(|source| ServerSaveError::Unknown {
                key: key.clone(),
                source: Box::new(source),
            })?;
        let save = || self.with_config(|config| config.save_server(key, server));
        let look = || match keychain.available() {
            true => entries::look(keychain, &personal, &entry).ok().flatten(),
            false => None,
        };
        match own {
            OwnPassword::Stays => {
                save()?;
                Ok(LeftPassword::None)
            }
            OwnPassword::Another => {
                let text = || self.with_config(|config| config.server_text(key));
                let was = text();
                let held = look();
                // In a team folder the file may be written, and only its trust not recorded.
                let put_back = || {
                    if let Some(secret) = &held
                        && was.is_some()
                        && text() == was
                    {
                        let _ = remember(keychain, &entry, secret);
                    }
                };
                if let Err(source) = entries::forget(keychain, &personal, &entry) {
                    put_back();
                    return Err(ServerSaveError::PasswordLeft {
                        key: key.clone(),
                        source,
                    });
                }
                // As for a profile: what was removed stays so.
                if text() != was {
                    return Err(ServerSaveError::Changed { key: key.clone() });
                }
                if let Err(error) = save() {
                    put_back();
                    return Err(error.into());
                }
                Ok(match held {
                    Some(_) => LeftPassword::Removed,
                    None => LeftPassword::None,
                })
            }
            OwnPassword::Unused => {
                save()?;
                // With no keychain, one saved when there was may still be there.
                Ok(match forget(keychain, &personal, key) {
                    LeftPassword::MayRemain => LeftPassword::MayRemain,
                    LeftPassword::Removed | LeftPassword::None => LeftPassword::None,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use spelaionssh_config::ConnectionId;

    use super::*;

    /// The files of a server `web` through the profile `jump`, whose passwords are their own.
    fn write(personal: &Path, hop: &str, server: &str) {
        let own = "password = { secret = \"keychain\" }";
        let files = [
            (
                "servers/web.toml",
                format!("schema_version = 1\n{server}\ntunnel = \"jump\"\n{own}\n"),
            ),
            (
                "tunnels/jump.toml",
                format!("schema_version = 1\n[[hops]]\n{hop}\nauth = [\"password\"]\n{own}\n"),
            ),
        ];
        for (file, text) in files {
            let file = personal.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
    }

    #[test]
    fn a_hop_is_still_there_only_with_the_same_host_port_and_user() {
        const HOP: &str = "host = \"jump.lan\"\nuser = \"u\"";
        const SERVER: &str = "host = \"web.lan\"\nuser = \"u\"";
        let dir = spelaionssh_testing::folder();
        let personal = dir.path();
        write(personal, HOP, SERVER);
        let opened = Config::load(personal, &[])
            .resolve(&ConnectionKey::personal(ConnectionId::new("web")))
            .unwrap();
        let still = || [0, 1, 2].map(|hop| is_still_at(personal, &opened, hop));
        assert_eq!(still(), [true, true, false]);
        for change in [
            |text: &str| text.replace(".lan", ".other"),
            |text: &str| text.replace("\"u\"", "\"root\""),
            |text: &str| format!("{text}\nport = 2222"),
        ] {
            write(personal, &change(HOP), SERVER);
            assert_eq!(still(), [false, true, false]);
            write(personal, HOP, &change(SERVER));
            assert_eq!(still(), [true, false, false]);
        }
        std::fs::remove_file(personal.join("servers/web.toml")).unwrap();
        assert_eq!(still(), [false, false, false]);
    }

    #[test]
    fn a_password_read_after_its_server_changed_is_not_used() {
        const HOP: &str = "host = \"jump.lan\"\nuser = \"u\"";
        const SERVER: &str = "host = \"web.lan\"\nuser = \"u\"";
        let proxy = |host: &str| {
            format!(
                "schema_version = 1\n[proxy]\ntype = \"http\"\nhost = \"{host}\"\nport = 1\n\
                 user = \"u\"\npassword = {{ secret = \"keychain\" }}\n"
            )
        };
        let dir = spelaionssh_testing::folder();
        let personal = dir.path();
        write(personal, HOP, SERVER);
        let resolve = || {
            Config::load(personal, &[])
                .resolve(&ConnectionKey::personal(ConnectionId::new("web")))
                .unwrap()
        };
        let kept = |opened: &ResolvedConnection| {
            let secret = || Some(Secret::new("read"));
            let mut secrets = RouteSecrets {
                proxy: secret(),
                hops: opened.route.hops.iter().map(|_| secret()).collect(),
                server: secret(),
            };
            let now = || Recipients::now(personal, opened);
            keep_only_theirs(&Recipients::of(opened), now, &mut secrets);
            (
                secrets.proxy.is_some(),
                secrets.hops.iter().map(Option::is_some).collect::<Vec<_>>(),
                secrets.server.is_some(),
            )
        };
        let opened = resolve();
        assert_eq!(kept(&opened), (true, vec![true], true));
        // A list of team folders that does not load says nothing of the person's own servers.
        let list = personal.join(spelaionssh_config::OPEN_FOLDERS_FILE);
        std::fs::create_dir_all(list.parent().unwrap()).unwrap();
        std::fs::write(&list, "not = a list").unwrap();
        assert!(spelaionssh_config::open_team_folders(personal).is_err());
        assert_eq!(kept(&opened), (true, vec![true], true));
        assert!(is_still_at(personal, &opened, 0) && is_still_at(personal, &opened, 1));
        write(personal, &HOP.replace("jump", "other"), SERVER);
        assert_eq!(kept(&opened), (true, vec![false], true));
        write(personal, HOP, &SERVER.replace("web", "other"));
        assert_eq!(kept(&opened), (true, vec![true], false));

        let profile = personal.join("tunnels/jump.toml");
        write(personal, HOP, SERVER);
        std::fs::write(&profile, proxy("p")).unwrap();
        let opened = resolve();
        assert_eq!(kept(&opened), (true, vec![], true));
        std::fs::write(&profile, proxy("q")).unwrap();
        assert_eq!(kept(&opened), (false, vec![], true));
    }
}
