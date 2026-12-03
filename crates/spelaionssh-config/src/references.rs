//! Secret references (ADR-008, ADR-017): what `password = { secret = "…" }` names, and the
//! keychain entry each one reads. The reference's text is SpelaionDB's: `keychain`,
//! `keychain:<name>`, `prompt`, `env:<VAR>`, `op://…`, `cmd:<command>`.
//!
//! Which entry a name reads:
//!
//! - `keychain` is the owner's own entry. A server's is `ssh~/<id>/password` (personal) or
//!   `ssh-repo:<folder>/<id>/password` (a team folder's, with its canonical path), apart from any
//!   SpelaionDB connection's. A network profile's hop and proxy use SpelaionDB's names
//!   (`~/tunnel/<name>/<n>/password`, `~/tunnel/<name>/proxy/password`, or `repo:<folder>/…`
//!   for a team folder's profile), so a bastion's password is typed once for both products.
//! - `keychain:<name>` in a personal file is the entry `<name>`, exactly SpelaionDB's: one name,
//!   one secret in both products. In a team folder's file it is `repo:<folder>/<name>`: the
//!   folder's path, which no file can choose, keeps two repositories apart (ADR-008), where
//!   SpelaionDB reads the raw name in every layer.
//! - A name that starts as another kind of entry does (`~/`, `repo:`, `key:`, `ssh~/`,
//!   `ssh-repo:`) is refused in every layer: no file can name an entry that is not its own.
//!
//! No message here repeats what is written: a password typed in a reference by mistake would be
//! shown.

use crate::{ConnectionKey, FolderRoot, SecretRef};

/// What a reference belongs to: which entry `keychain` is, and which layer the file is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretOwner {
    /// A server's own password.
    Server(ConnectionKey),
    /// The password of hop `hop` (0-based) of the network profile `profile`, in `layer` (`None`
    /// for the personal folder).
    ProfileHop {
        layer: Option<FolderRoot>,
        profile: String,
        hop: usize,
    },
    /// The password of the proxy of the network profile `profile`, in `layer`.
    ProfileProxy {
        layer: Option<FolderRoot>,
        profile: String,
    },
}

impl SecretOwner {
    fn layer(&self) -> Option<&FolderRoot> {
        match self {
            SecretOwner::Server(key) => key.folder.as_ref(),
            SecretOwner::ProfileHop { layer, .. } | SecretOwner::ProfileProxy { layer, .. } => {
                layer.as_ref()
            }
        }
    }

    /// The entry `password = { secret = "keychain" }` reads.
    pub fn own_entry(&self) -> String {
        match self {
            SecretOwner::Server(key) => match &key.folder {
                None => format!("ssh~/{}/password", key.id),
                Some(folder) => format!("ssh-repo:{folder}/{}/password", key.id),
            },
            // SpelaionDB's `tunnel_account` and `proxy_account` (its `accounts.rs`): the hop
            // counts from 1.
            SecretOwner::ProfileHop {
                layer,
                profile,
                hop,
            } => format!(
                "{}/tunnel/{profile}/{}/password",
                scope(layer.as_ref()),
                hop + 1
            ),
            SecretOwner::ProfileProxy { layer, profile } => {
                format!("{}/tunnel/{profile}/proxy/password", scope(layer.as_ref()))
            }
        }
    }
}

/// SpelaionDB's `keychain_scope`: `~`, or `repo:` and the folder.
fn scope(layer: Option<&FolderRoot>) -> String {
    match layer {
        None => "~".to_owned(),
        Some(folder) => format!("repo:{folder}"),
    }
}

/// How another kind of entry's name starts: a named reference cannot.
const RESERVED: [&str; 5] = ["~/", "repo:", "key:", "ssh~/", "ssh-repo:"];

/// The secret reference `text` names for `owner`, or why it cannot be one. A program
/// (`op://`, `cmd:`) is only named by the personal layer: a team folder's file may run one only
/// once the folder is trusted (SSH-39), and none is yet.
pub fn secret_reference(text: &str, owner: &SecretOwner) -> Result<SecretRef, &'static str> {
    let text = text.trim();
    let runs_a_program = || {
        if owner.layer().is_some() {
            Err(
                "this reference runs a program, which a team folder's file may do only once \
                 the folder is trusted",
            )
        } else {
            Ok(())
        }
    };
    match text {
        "keychain" => {
            return Ok(SecretRef::Keychain {
                entry: owner.own_entry(),
            });
        }
        "prompt" => return Ok(SecretRef::Prompt),
        _ => {}
    }
    if text.starts_with("op://") {
        runs_a_program()?;
        return Ok(SecretRef::OnePassword {
            reference: text.to_owned(),
        });
    }
    match text.split_once(':') {
        Some(("keychain", name)) if !name.trim().is_empty() => {
            let name = name.trim();
            if RESERVED.iter().any(|prefix| name.starts_with(prefix)) {
                return Err(
                    "a named keychain entry cannot start with `~/`, `repo:`, `key:`, \
                            `ssh~/` or `ssh-repo:`: those are other entries' names",
                );
            }
            let entry = match owner.layer() {
                None => name.to_owned(),
                Some(folder) => format!("repo:{folder}/{name}"),
            };
            Ok(SecretRef::Keychain { entry })
        }
        Some(("env", variable)) if !variable.trim().is_empty() => Ok(SecretRef::Env {
            variable: variable.trim().to_owned(),
        }),
        Some(("cmd", command)) if !command.trim().is_empty() => {
            runs_a_program()?;
            Ok(SecretRef::Command {
                command: command.trim().to_owned(),
            })
        }
        Some(("vault", _)) => Err("Vault is not supported yet: use `env:`, `op://` or `cmd:`"),
        _ => Err(
            "not a secret reference: write `keychain`, `keychain:<name>`, `prompt`, \
                  `env:<VAR>`, `op://…` or `cmd:<command>`",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ConnectionId;

    fn personal() -> SecretOwner {
        SecretOwner::Server(ConnectionKey::personal(ConnectionId::new("prod/web-1")))
    }

    fn team(root: &str) -> SecretOwner {
        SecretOwner::Server(ConnectionKey::in_folder(
            FolderRoot::new(root),
            ConnectionId::new("prod/web-1"),
        ))
    }

    #[test]
    fn every_kind_of_reference_reads() {
        let owner = personal();
        for (text, expected) in [
            (
                "keychain",
                SecretRef::Keychain {
                    entry: "ssh~/prod/web-1/password".into(),
                },
            ),
            (
                " keychain:directory ",
                SecretRef::Keychain {
                    entry: "directory".into(),
                },
            ),
            ("prompt", SecretRef::Prompt),
            (
                "env:DB_PASS",
                SecretRef::Env {
                    variable: "DB_PASS".into(),
                },
            ),
            (
                "op://Infra/web/password",
                SecretRef::OnePassword {
                    reference: "op://Infra/web/password".into(),
                },
            ),
            (
                "cmd: pass show web",
                SecretRef::Command {
                    command: "pass show web".into(),
                },
            ),
        ] {
            assert_eq!(secret_reference(text, &owner), Ok(expected), "{text}");
        }
    }

    #[test]
    fn a_named_entry_is_scoped_by_its_team_folder_and_never_names_another_entry() {
        let named = |owner: &SecretOwner| secret_reference("keychain:directory", owner);
        assert_eq!(
            named(&personal()),
            Ok(SecretRef::Keychain {
                entry: "directory".into()
            })
        );
        let a = named(&team("/work/a")).unwrap();
        let b = named(&team("/work/b")).unwrap();
        assert_ne!(a, b, "two repositories never share an entry");
        assert_eq!(
            a,
            SecretRef::Keychain {
                entry: format!("repo:{}/directory", FolderRoot::new("/work/a"))
            }
        );
        for owner in [personal(), team("/work/a")] {
            for name in [
                "keychain:~/prod/web-1/password",
                "keychain:repo:/work/b/directory",
                "keychain:key:/home/ana/.ssh/id_ed25519",
                "keychain:ssh~/other/password",
                "keychain:ssh-repo:/work/b/web/password",
            ] {
                assert!(secret_reference(name, &owner).is_err(), "{name}");
            }
        }
    }

    #[test]
    fn a_team_folder_runs_no_program_before_it_is_trusted() {
        for text in ["cmd: pass show web", "op://Infra/web/password"] {
            assert!(secret_reference(text, &team("/work/a")).is_err(), "{text}");
            assert!(secret_reference(text, &personal()).is_ok(), "{text}");
        }
    }

    #[test]
    fn a_servers_and_a_profiles_own_entries() {
        assert_eq!(
            team("/work/a").own_entry(),
            format!(
                "ssh-repo:{}/prod/web-1/password",
                FolderRoot::new("/work/a")
            )
        );
        let hop = SecretOwner::ProfileHop {
            layer: None,
            profile: "bastion-eu".into(),
            hop: 1,
        };
        assert_eq!(hop.own_entry(), "~/tunnel/bastion-eu/2/password");
        let proxy = SecretOwner::ProfileProxy {
            layer: Some(FolderRoot::new("/work/a")),
            profile: "bastion-eu".into(),
        };
        assert_eq!(
            proxy.own_entry(),
            format!(
                "repo:{}/tunnel/bastion-eu/proxy/password",
                FolderRoot::new("/work/a")
            )
        );
    }

    #[test]
    fn what_is_not_a_reference_is_refused_without_repeating_it() {
        for text in [
            "hunter2",
            "hunter2:x",
            "vault://kv/hunter2",
            "op:/hunter2",
            "keychain:",
            "env:",
            "cmd:  ",
            "",
        ] {
            let error = secret_reference(text, &personal()).unwrap_err();
            assert!(!error.contains("hunter2"), "{text}: {error}");
        }
    }
}
