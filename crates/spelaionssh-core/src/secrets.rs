//! Secrets in the system keychain (SEC-1, SEC-2, ADR-008, ADR-017): the core reads a
//! connection's `SecretRef`s into [`Secret`]s when connecting, and remembers a password the
//! person typed, once the server accepted it, when its reference is the keychain.
//!
//! Nothing here keeps a secret: a value read goes into the [`RouteSecrets`] that build the
//! route, and is dropped with it once the route is up; one written is read back and compared in
//! memory, then dropped. No error message holds one: a [`KeychainError`] names the entry and
//! what failed, never a value.
//!
//! The service of every entry is the brand's, [`KEYCHAIN_SERVICE`], shared with SpelaionDB, in
//! the same stores it uses: the Credential Manager on Windows, the login keychain on macOS and
//! the Secret Service on Linux.

use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use spelaion_transport::{
    AnotherConnection, HostInfo, Interaction, KeyPassphraseAnswer, PasswordAnswer, Secret,
    SecretRequest,
};
pub use spelaionssh_config::KEYCHAIN_SERVICE;
use spelaionssh_config::{ResolvedConnection, ResolvedEndpoint, ResolvedRoute, SecretRef};

use crate::entries;
use crate::route::RouteSecrets;
use crate::session::{KeychainFailure, SecretFailure};
pub use crate::session::{ProgramHow, SecretProgram, SecretWhose};

/// Why the keychain could not be used. No message holds a secret's value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeychainError {
    /// There is no system keychain here: the other ways to log in are named.
    #[error(
        "no system keychain is available here (on Linux, a Secret Service such as GNOME \
         Keyring, KWallet or KeePassXC must be running): log in with a key or an agent \
         instead, or write `password = {{ secret = \"prompt\" }}` to be asked each time"
    )]
    Unavailable,

    /// The keychain answered with an error (locked, refused…).
    #[error("the system keychain could not use the entry {entry}: {message}")]
    Failed { entry: String, message: String },

    /// The keychain accepted a write and does not hold the value afterwards: nothing is
    /// reported as saved that was not.
    #[error(
        "the system keychain accepted the password for {entry} but does not have it, so \
         nothing was saved: check the keychain (on Linux, that the Secret Service's default \
         collection exists and is unlocked) and try again"
    )]
    NotKept { entry: String },
}

/// The system's keychain, or one of a test's. Entries are named in [`KEYCHAIN_SERVICE`].
pub trait Keychain: Send + Sync {
    /// Whether there is a keychain at all. One that exists and fails (locked, refused) is
    /// available, and fails.
    fn available(&self) -> bool;
    /// `Ok(None)` when there is no such entry.
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError>;
    /// Writes an entry. Callers go through [`remember`], which reads it back.
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError>;
    /// Deletes an entry; one that does not exist is not an error.
    fn delete(&self, entry: &str) -> Result<(), KeychainError>;
}

/// Writes `secret` in `entry` and reads it back: a keychain that answers a write with success
/// and holds nothing, or something else, afterwards is [`KeychainError::NotKept`]. Every write of
/// a secret goes through here. What is read back is only compared, then dropped.
pub fn remember(
    keychain: &dyn Keychain,
    entry: &str,
    secret: &Secret,
) -> Result<(), KeychainError> {
    if !keychain.available() {
        return Err(KeychainError::Unavailable);
    }
    keychain.set(entry, secret)?;
    match keychain.get(entry) {
        Ok(Some(kept)) if kept == *secret => Ok(()),
        Ok(Some(_) | None) | Err(_) => Err(KeychainError::NotKept {
            entry: entry.to_owned(),
        }),
    }
}

/// Why a connection's secrets were not read. Each names, in the person's terms, whose password
/// it is (`hop 2 (bastion)`, `proxy proxy.corp`), and never a value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    #[error("{whose}: {source}")]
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
    #[error("{whose}: the password's {place} failed: {}", failure.how)]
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
    pub fn for_person(&self) -> String {
        match self {
            SecretError::Program {
                failure:
                    ProgramFailure {
                        error_output: Some(output),
                        ..
                    },
                ..
            } => format!("{self}: {output}"),
            SecretError::Program { .. }
            | SecretError::Keychain { .. }
            | SecretError::Env { .. } => self.to_string(),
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
                how: failure.how.clone(),
                output: failure.error_output.clone(),
            },
        }
    }
}

/// Why a program that gives a password failed: how, in words that hold nothing it printed, and
/// the start of its error output, kept apart because a script may write a secret there.
#[derive(Clone, PartialEq, Eq)]
pub struct ProgramFailure {
    /// It could not be run, it exited with a status, or it printed no password.
    pub how: ProgramHow,
    /// At most [`ERROR_OUTPUT_KEPT`] characters of what it wrote to its error output.
    pub error_output: Option<String>,
}

impl ProgramFailure {
    /// A failure with no error output.
    pub fn new(how: ProgramHow) -> Self {
        ProgramFailure {
            how,
            error_output: None,
        }
    }
}

/// The error output's size, never its text: a failure may be printed with `{:?}`.
impl std::fmt::Debug for ProgramFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProgramFailure")
            .field("how", &self.how)
            .field(
                "error_output",
                &self
                    .error_output
                    .as_ref()
                    .map(|output| format!("{} characters", output.chars().count())),
            )
            .finish()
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
        &SystemPrograms,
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
    let sources = Sources {
        personal,
        keychain,
        environment,
        programs,
    };
    let mut read = read_route(&connection.route, &sources)?;
    match &connection.endpoint {
        ResolvedEndpoint::Ssh { server } => {
            let whose = || SecretWhose::Hop {
                number: u32::try_from(connection.route.hops.len() + 1).unwrap_or(u32::MAX),
                host: server.host.clone(),
            };
            let (secret, remember_in) = read_one(server.password.as_ref(), &sources, whose)?;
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
    let program = |place, result: Result<String, ProgramFailure>| match result {
        Ok(value) if !value.is_empty() => Ok((Some(Secret::new(value)), None)),
        Ok(_) => Err(SecretError::Program {
            whose: whose(),
            place,
            failure: ProgramFailure::new(ProgramHow::NoPassword),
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
    remember_in: Vec<Option<String>>,
    failures: Mutex<Vec<KeychainError>>,
}

impl KeychainInteraction {
    /// `remember_in` is [`ReadSecrets::remember_in`].
    pub fn new(
        inner: Arc<dyn Interaction>,
        keychain: Arc<dyn Keychain>,
        remember_in: Vec<Option<String>>,
    ) -> Self {
        Self {
            inner,
            keychain,
            remember_in,
            failures: Mutex::new(Vec::new()),
        }
    }

    /// The writes that failed so far, taken.
    pub fn failures(&self) -> Vec<KeychainError> {
        std::mem::take(&mut *self.failures.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn entry(&self, hop: usize) -> Option<&str> {
        self.remember_in.get(hop)?.as_deref()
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

/// The programs a password may come from (`op://`, `cmd:`): the system's, or a test's. The
/// configuration names one only from the personal layer or a trusted folder.
pub trait Programs: Send + Sync {
    /// Runs `program` with `args`. Its standard output without the line end, or why it failed:
    /// its exit and error output, never its standard output, which would be the password.
    fn run(&self, program: &str, args: &[&str]) -> Result<String, ProgramFailure>;
    /// Runs `command` in the system's shell (`sh -c`, `cmd /C`), as [`Programs::run`] does.
    fn run_shell(&self, command: &str) -> Result<String, ProgramFailure>;
}

/// The system's programs and shell. A program is run with no input, and waited for.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemPrograms;

impl Programs for SystemPrograms {
    fn run(&self, program: &str, args: &[&str]) -> Result<String, ProgramFailure> {
        let mut command = std::process::Command::new(program);
        command.args(args);
        capture(program, command)
    }

    fn run_shell(&self, command: &str) -> Result<String, ProgramFailure> {
        // On Windows the command is passed as it is: Rust escapes quotes as `\"`, which
        // `cmd.exe` does not understand (SpelaionDB's `run_shell`).
        #[cfg(windows)]
        let process = {
            use std::os::windows::process::CommandExt;
            let mut process = std::process::Command::new("cmd");
            process.arg("/C").raw_arg(command);
            process
        };
        #[cfg(not(windows))]
        let process = {
            let mut process = std::process::Command::new("sh");
            process.args(["-c", command]);
            process
        };
        capture(if cfg!(windows) { "cmd" } else { "sh" }, process)
    }
}

/// The longest part of a program's error output a message keeps.
pub const ERROR_OUTPUT_KEPT: usize = 300;

/// Runs `command`: its standard output, or its exit and error output (never its standard
/// output, which would be the password). `program` names it, never the command line, which a
/// password may have been written into by mistake.
fn capture(program: &str, mut command: std::process::Command) -> Result<String, ProgramFailure> {
    let output = command
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| {
            ProgramFailure::new(ProgramHow::NotRun {
                program: program.to_owned(),
                detail: error.to_string(),
            })
        })?;
    if !output.status.success() {
        let error_output: String = String::from_utf8_lossy(&output.stderr)
            .trim()
            .chars()
            .take(ERROR_OUTPUT_KEPT)
            .collect();
        return Err(ProgramFailure {
            how: ProgramHow::Exited {
                program: program.to_owned(),
                status: output.status.to_string(),
            },
            error_output: (!error_output.is_empty()).then_some(error_output),
        });
    }
    let value = String::from_utf8(output.stdout).map_err(|_| {
        ProgramFailure::new(ProgramHow::NotText {
            program: program.to_owned(),
        })
    })?;

    // The password with its line end: wiped once the password is copied out of it.
    let value = zeroize::Zeroizing::new(value);
    Ok(value.trim_end_matches(['\r', '\n']).to_owned())
}

/// The system's keychain, in [`KEYCHAIN_SERVICE`].
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemKeychain;

/// Picks the platform's store. Only a success is kept: a Secret Service started after the app
/// (or unlocked later) is found on the next use, without restarting. SpelaionDB's
/// `ensure_store`, as it is.
fn ensure_store() -> Result<(), String> {
    static STORE: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if STORE.get().is_some() {
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    let store = windows_native_keyring_store::Store::new();
    #[cfg(target_os = "macos")]
    let store = apple_native_keyring_store::keychain::Store::new();
    #[cfg(all(unix, not(target_os = "macos")))]
    let store = dbus_secret_service_keyring_store::Store::new();
    let store = store.map_err(|error| error.to_string())?;
    // Two threads may both get here first: they set the same kind of store, harmlessly.
    keyring_core::set_default_store(store);
    let _ = STORE.set(());
    Ok(())
}

fn system_entry(entry: &str) -> Result<keyring_core::Entry, KeychainError> {
    ensure_store().map_err(|_| KeychainError::Unavailable)?;
    keyring_core::Entry::new(KEYCHAIN_SERVICE, entry).map_err(|error| failed(entry, &error))
}

/// A keychain's error names what failed; `keyring_core` never puts the value in one.
fn failed(entry: &str, error: &keyring_core::Error) -> KeychainError {
    KeychainError::Failed {
        entry: entry.to_owned(),
        message: error.to_string(),
    }
}

impl Keychain for SystemKeychain {
    fn available(&self) -> bool {
        ensure_store().is_ok()
    }

    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        match system_entry(entry)?.get_password() {
            Ok(value) => Ok(Some(Secret::new(value))),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(failed(entry, &error)),
        }
    }

    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        system_entry(entry)?
            .set_password(secret.expose())
            .map_err(|error| failed(entry, &error))
    }

    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        match system_entry(entry)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(error) => Err(failed(entry, &error)),
        }
    }
}
