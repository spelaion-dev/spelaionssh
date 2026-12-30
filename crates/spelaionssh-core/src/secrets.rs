//! Secrets in the system keychain (SEC-1, SEC-2, ADR-008, ADR-017): the core reads a
//! connection's `SecretRef`s into [`Secret`]s when connecting, and remembers a password the
//! person typed, once the server accepted it, when its reference is the keychain.
//!
//! Nothing here keeps a secret: a value read goes into the [`RouteSecrets`] that build the
//! route, and is dropped with it once the route is up; one written is read back and compared in
//! memory, then dropped. No error message holds one: a [`KeychainError`] names the entry and
//! what failed, never a value.
//!
//! The keychain itself, writing an entry and reading it back, and running a program that gives a
//! password, with its time limit, are `spelaion-files`' (ADR-043): SpelaionDB reads the same
//! entries. What is here is whose password each one is, and what this product says of a failure.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use async_trait::async_trait;
pub use spelaion_files::keychain::{Keychain, KeychainError, SystemKeychain, remember};
pub use spelaion_files::secret_programs::{ProgramFailure, ProgramHow, Programs, SystemPrograms};
use spelaion_transport::{
    AnotherConnection, HostInfo, Interaction, KeyPassphraseAnswer, PasswordAnswer, Secret,
    SecretRequest,
};
pub use spelaionssh_config::KEYCHAIN_SERVICE;
use spelaionssh_config::{ResolvedConnection, ResolvedEndpoint, ResolvedRoute, SecretRef};

use crate::entries;
use crate::route::RouteSecrets;
use crate::said::Said;
use crate::saved_secrets::{read_profiles, read_theirs};
use crate::session::{self, FailureKind, KeychainFailure, SecretFailure};
pub use crate::session::{SecretProgram, SecretWhose};

/// What a [`KeychainError`] says in this product's terms: with no keychain, the other ways to log
/// in are named. No message holds a secret's value.
pub(crate) fn keychain_said(error: &KeychainError) -> String {
    match error {
        KeychainError::Unavailable => {
            format!(
                "{error}: log in with a key or an agent instead, or write \
                 `password = {{ secret = \"prompt\" }}` to be asked each time"
            )
        }
        KeychainError::Failed { .. } | KeychainError::NotKept { .. } => error.to_string(),
    }
}

/// Why a connection's secrets were not read. Each names, in the person's terms, whose password
/// it is (`hop 2 (bastion)`, `proxy proxy.corp`), and never a value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    #[error("{whose}: {}", keychain_said(source))]
    Keychain {
        whose: SecretWhose,
        source: KeychainError,
    },
    #[error("{whose}: the environment variable {variable} holds no password")]
    Env {
        whose: SecretWhose,
        variable: String,
    },
    /// A program that gives the password (`op://`, `cmd:`) failed. The message says how (it
    /// could not be run, its exit), never what it printed: not its standard output, which would
    /// be the password, nor the command itself, nor its error output, which a script may have
    /// written a secret to (`set -x`). That error output is kept apart, for the person only:
    /// [`SecretError::for_person`].
    #[error("{whose}: the password's {place} failed: {}", session::ProgramHow::from(&failure.how))]
    Program {
        whose: SecretWhose,
        place: SecretProgram,
        failure: ProgramFailure,
    },
}

impl SecretError {
    /// The message for the person who owns the program: [`SecretError`]'s, and the start of the
    /// program's error output (`not signed in`), which helps them fix it. Shown in their own
    /// app only: an agent's refusal, the audit and every other message use `to_string`.
    pub fn for_person(&self) -> Said {
        match self {
            SecretError::Program {
                failure:
                    ProgramFailure {
                        error_output: Some(output),
                        ..
                    },
                ..
            } => Said::then(format!("{self}: "), output),
            SecretError::Program { .. }
            | SecretError::Keychain { .. }
            | SecretError::Env { .. } => self.to_string().into(),
        }
    }

    /// The same failure without what the program wrote to its error output.
    pub fn without_output(self) -> Self {
        match self {
            SecretError::Program {
                whose,
                place,
                failure,
            } => SecretError::Program {
                whose,
                place,
                failure: ProgramFailure::new(failure.how),
            },
            other @ (SecretError::Keychain { .. } | SecretError::Env { .. }) => other,
        }
    }

    /// The failure for the person's window (SSH-236): whose, and why, in values, with the
    /// start of the program's error output as [`SecretError::for_person`] shows it.
    pub fn failure(&self) -> SecretFailure {
        match self {
            SecretError::Keychain { whose, source } => SecretFailure::Keychain {
                whose: whose.clone(),
                problem: match source {
                    KeychainError::Unavailable => KeychainFailure::Unavailable,
                    KeychainError::Failed { entry, message } => KeychainFailure::Failed {
                        entry: entry.clone(),
                        detail: message.clone(),
                    },
                    KeychainError::NotKept { entry } => KeychainFailure::NotKept {
                        entry: entry.clone(),
                    },
                },
            },
            SecretError::Env { whose, variable } => SecretFailure::Env {
                whose: whose.clone(),
                variable: variable.clone(),
            },
            SecretError::Program {
                whose,
                place,
                failure,
            } => SecretFailure::Program {
                whose: whose.clone(),
                program: *place,
                how: (&failure.how).into(),
                output: failure.error_output.clone().map(Said::by_a_program),
            },
        }
    }
}

/// A connection's secrets, read: the values to build the route with, and for each hop of the
/// route (0-based, as the transport counts them) the keychain entry a password typed for it is
/// remembered in, when its reference is the keychain and the entry was empty.
#[derive(Debug, Default)]
pub struct ReadSecrets {
    pub secrets: RouteSecrets,
    pub remember_in: Vec<Option<String>>,
}

/// Reads the secrets `connection` references, in the order the transport counts hops: the jump
/// servers, then the server itself for SSH. A keychain entry that is empty is left to be asked,
/// and remembered once accepted; with no keychain at all, a connection that names one is
/// refused, naming the other ways to log in. `env:` is read from the app's environment.
/// `personal` is the person's folder ([`entries::read`]).
pub fn read_secrets(
    connection: &ResolvedConnection,
    personal: &Path,
    keychain: &dyn Keychain,
) -> Result<ReadSecrets, SecretError> {
    read_secrets_with(
        connection,
        personal,
        keychain,
        &|name| std::env::var(name).ok(),
        &SystemPrograms::default(),
    )
}

/// [`read_secrets`], with `env:` read from `environment`.
pub fn read_secrets_with(
    connection: &ResolvedConnection,
    personal: &Path,
    keychain: &dyn Keychain,
    environment: &dyn Fn(&str) -> Option<String>,
    programs: &dyn Programs,
) -> Result<ReadSecrets, SecretError> {
    let sources = &Sources {
        personal,
        keychain,
        environment,
        programs,
    };
    let mut read = read_route(&connection.route, sources)?;
    match &connection.endpoint {
        ResolvedEndpoint::Ssh { server } => {
            let whose = || SecretWhose::Hop {
                number: u32::try_from(connection.route.hops.len() + 1).unwrap_or(u32::MAX),
                host: server.host.clone(),
            };
            let (secret, remember_in) = read_one(server.password.as_ref(), sources, whose)?;
            read.secrets.server = secret;
            read.remember_in.push(remember_in);
        }
        ResolvedEndpoint::Telnet { .. } => {}
    }
    Ok(read)
}

/// The secrets of a route alone (a network profile's connection test): its proxy's and its
/// hops', with `env:` read from `environment`.
pub fn read_route_secrets_with(
    route: &ResolvedRoute,
    personal: &Path,
    keychain: &dyn Keychain,
    environment: &dyn Fn(&str) -> Option<String>,
    programs: &dyn Programs,
) -> Result<ReadSecrets, SecretError> {
    read_route(
        route,
        &Sources {
            personal,
            keychain,
            environment,
            programs,
        },
    )
}

/// The proxy's and the jump servers' secrets, in the transport's order.
fn read_route(route: &ResolvedRoute, sources: &Sources<'_>) -> Result<ReadSecrets, SecretError> {
    let mut read = ReadSecrets::default();
    if let Some(proxy) = &route.proxy {
        // A proxy's password asked for is not remembered: the transport offers no way.
        let whose = || SecretWhose::Proxy {
            host: proxy.host.clone(),
        };
        read.secrets.proxy = read_one(proxy.password.as_ref(), sources, whose)?.0;
    }
    for (index, hop) in route.hops.iter().enumerate() {
        let whose = || SecretWhose::Hop {
            number: u32::try_from(index + 1).unwrap_or(u32::MAX),
            host: hop.host.clone(),
        };
        let (secret, remember_in) = read_one(hop.password.as_ref(), sources, whose)?;
        read.secrets.hops.push(secret);
        read.remember_in.push(remember_in);
    }
    Ok(read)
}

/// Where secrets are read from.
struct Sources<'a> {
    /// The person's folder, whose lists say when an entry's older name may be read.
    personal: &'a Path,
    keychain: &'a dyn Keychain,
    environment: &'a dyn Fn(&str) -> Option<String>,
    programs: &'a dyn Programs,
}

/// Reads passwords as the app does: from the person's keychain, the app's environment and the
/// person's programs. On a thread of its own, since a keychain, `op` or a password command may take
/// a while.
#[derive(Clone)]
pub(crate) struct SecretsReader {
    /// The person's folder ([`entries::read`]).
    pub(crate) personal: PathBuf,
    pub(crate) keychain: Arc<dyn Keychain>,
    pub(crate) programs: Arc<dyn Programs>,
}

/// Why the passwords of a route were not read.
#[derive(Debug)]
pub(crate) enum NotRead {
    Failed(SecretError),
    /// Reading them stopped before it ended.
    Stopped,
}

impl NotRead {
    /// For the person alone, as [`SecretError::for_person`].
    pub(crate) fn for_person(&self) -> Said {
        match self {
            Self::Failed(error) => error.for_person(),
            Self::Stopped => "reading the route's passwords stopped".into(),
        }
    }

    /// The same, without what a password program wrote.
    pub(crate) fn without_output(self) -> Self {
        match self {
            Self::Failed(error) => Self::Failed(error.without_output()),
            Self::Stopped => Self::Stopped,
        }
    }

    pub(crate) fn kind(&self) -> FailureKind {
        match self {
            Self::Failed(error) => FailureKind::Secrets {
                problem: error.failure(),
            },
            Self::Stopped => FailureKind::SecretsStopped,
        }
    }
}

impl SecretsReader {
    /// Those of `connection` ([`read_theirs`]).
    pub(crate) async fn of(&self, connection: &ResolvedConnection) -> Result<ReadSecrets, NotRead> {
        let connection = connection.clone();
        self.read(move |personal, keychain, programs| {
            read_theirs(&connection, personal, keychain, programs)
        })
        .await
    }

    /// Those of `route`, the personal network profile `name` alone ([`read_profiles`]).
    pub(crate) async fn of_profile(
        &self,
        name: &str,
        route: &ResolvedRoute,
    ) -> Result<ReadSecrets, NotRead> {
        let (name, route) = (name.to_owned(), route.clone());
        self.read(move |personal, keychain, programs| {
            read_profiles(&name, &route, personal, keychain, programs)
        })
        .await
    }

    async fn read(
        &self,
        reads: impl FnOnce(&Path, &dyn Keychain, &dyn Programs) -> Result<ReadSecrets, SecretError>
        + Send
        + 'static,
    ) -> Result<ReadSecrets, NotRead> {
        let from = self.clone();
        tokio::task::spawn_blocking(move || {
            reads(
                &from.personal,
                from.keychain.as_ref(),
                from.programs.as_ref(),
            )
        })
        .await
        .map_err(|_| NotRead::Stopped)?
        .map_err(NotRead::Failed)
    }
}

/// One reference: its value, or the entry to remember an asked one in.
fn read_one(
    reference: Option<&SecretRef>,
    sources: &Sources<'_>,
    whose: impl Fn() -> SecretWhose,
) -> Result<(Option<Secret>, Option<String>), SecretError> {
    let keychain = sources.keychain;
    let keychain_error = |source| SecretError::Keychain {
        whose: whose(),
        source,
    };
    let program = |place, result: Result<Secret, ProgramFailure>| match result {
        Ok(secret) if !secret.expose().is_empty() => Ok((Some(secret), None)),
        Ok(_) => Err(SecretError::Program {
            whose: whose(),
            place,
            failure: ProgramFailure::new(ProgramHow::NoSecret),
        }),
        Err(failure) => Err(SecretError::Program {
            whose: whose(),
            place,
            failure,
        }),
    };
    match reference {
        // Asked every time through the session's `Interaction`, never stored.
        None | Some(SecretRef::Prompt) => Ok((None, None)),
        Some(SecretRef::Keychain { entry }) => {
            if !keychain.available() {
                return Err(keychain_error(KeychainError::Unavailable));
            }
            match entries::read(keychain, sources.personal, entry).map_err(keychain_error)? {
                Some(secret) => Ok((Some(secret), None)),
                None => Ok((None, Some(entry.clone()))),
            }
        }
        Some(SecretRef::Env { variable }) => match (sources.environment)(variable) {
            Some(value) => Ok((Some(Secret::new(value)), None)),
            None => Err(SecretError::Env {
                whose: whose(),
                variable: variable.clone(),
            }),
        },
        // `op read <reference>`: 1Password's command, with the person's own session.
        Some(SecretRef::OnePassword { reference }) => program(
            SecretProgram::OnePassword,
            sources.programs.run("op", &["read", reference]),
        ),
        Some(SecretRef::Command { command }) => {
            program(SecretProgram::Command, sources.programs.run_shell(command))
        }
    }
}

/// The session's [`Interaction`], with the passwords of hops whose reference is the keychain
/// remembered there: the dialog offers to (`can_remember`), and a password the server accepted
/// is written and read back when the person asked. A write that fails is kept for
/// [`KeychainInteraction::failures`], for the window to say nothing was saved; the connection
/// goes on. Everything else is the inner interaction's.
pub struct KeychainInteraction {
    inner: Arc<dyn Interaction>,
    keychain: Arc<dyn Keychain>,
    /// Empty until the route's passwords are read, when they are read after something that runs
    /// before connecting ([`Self::before_reading`]).
    remember_in: OnceLock<Vec<Option<String>>>,
    still_theirs: StillTheirs,
    failures: Mutex<Vec<KeychainError>>,
}

/// Whether the files still have, at a hop (0-based), the server a password was typed for.
type StillTheirs = Box<dyn Fn(usize) -> bool + Send + Sync>;

impl KeychainInteraction {
    /// `remember_in` is [`ReadSecrets::remember_in`].
    pub fn new(
        inner: Arc<dyn Interaction>,
        keychain: Arc<dyn Keychain>,
        remember_in: Vec<Option<String>>,
    ) -> Self {
        let made = Self::before_reading(inner, keychain);
        made.remembers_in(remember_in);
        made
    }

    /// One for a route whose passwords are not read yet: [`Self::remembers_in`] says where each is
    /// remembered.
    pub(crate) fn before_reading(inner: Arc<dyn Interaction>, keychain: Arc<dyn Keychain>) -> Self {
        Self {
            inner,
            keychain,
            remember_in: OnceLock::new(),
            still_theirs: Box::new(|_| true),
            failures: Mutex::new(Vec::new()),
        }
    }

    /// Remembers a hop's password only while `still_theirs` says so of it. The person may answer
    /// long after the files were read: by then the entry may be another server's.
    pub fn only_while(
        mut self,
        still_theirs: impl Fn(usize) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.still_theirs = Box::new(still_theirs);
        self
    }

    /// The route's passwords were read: `remember_in` is [`ReadSecrets::remember_in`]. Once.
    pub(crate) fn remembers_in(&self, remember_in: Vec<Option<String>>) {
        let _ = self.remember_in.set(remember_in);
    }

    /// The writes that failed so far, taken.
    pub fn failures(&self) -> Vec<KeychainError> {
        std::mem::take(&mut *self.failures.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn entry(&self, hop: usize) -> Option<&str> {
        self.remember_in.get()?.get(hop)?.as_deref()
    }
}

#[async_trait]
impl Interaction for KeychainInteraction {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        self.inner.confirm_unknown_host(host).await
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        self.inner.ask_secret(request).await
    }

    async fn ask_key_passphrase(&self, request: &SecretRequest) -> Option<KeyPassphraseAnswer> {
        self.inner.ask_key_passphrase(request).await
    }

    fn passphrases_kept(&self) -> bool {
        self.inner.passphrases_kept()
    }

    async fn remembered_passphrase(&self, key: &Path) -> Option<Secret> {
        self.inner.remembered_passphrase(key).await
    }

    async fn remember_passphrase(&self, key: &Path, passphrase: &Secret) {
        self.inner.remember_passphrase(key, passphrase).await;
    }

    async fn forget_passphrase(&self, key: &Path) {
        self.inner.forget_passphrase(key).await;
    }

    async fn confirm_another_connection(&self, request: &AnotherConnection) -> bool {
        self.inner.confirm_another_connection(request).await
    }

    async fn confirm_tool_before_connecting(
        &self,
        request: &spelaion_transport::ToolBeforeConnecting,
    ) -> bool {
        self.inner.confirm_tool_before_connecting(request).await
    }

    async fn ask_password(&self, request: &SecretRequest) -> Option<PasswordAnswer> {
        self.inner.ask_password(request).await
    }

    fn password_kept(&self, hop: usize) -> bool {
        self.entry(hop).is_some() && self.keychain.available()
    }

    async fn remember_password(&self, hop: usize, password: &Secret) {
        let Some(entry) = self.entry(hop) else {
            return;
        };
        // Not a failure to tell: it is asked again, for the server that is there now.
        if !(self.still_theirs)(hop) {
            return;
        }
        if let Err(error) = remember(self.keychain.as_ref(), entry, password) {
            self.failures
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(error);
        }
    }

    async fn typed_password(&self, hop: &spelaion_transport::PasswordHop) -> Option<Secret> {
        self.inner.typed_password(hop).await
    }

    async fn typed_password_accepted(
        &self,
        hop: &spelaion_transport::PasswordHop,
        password: &Secret,
    ) {
        self.inner.typed_password_accepted(hop, password).await;
    }

    async fn forget_typed_password(&self, hop: &spelaion_transport::PasswordHop) {
        self.inner.forget_typed_password(hop).await;
    }

    fn gains_host_keys(&self) -> bool {
        self.inner.gains_host_keys()
    }
}
