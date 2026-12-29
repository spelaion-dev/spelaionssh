//! The addresses of the test environment (`testing/docker`), read from environment variables,
//! for the tests of any crate that need a real server. Add it as a dev-dependency.
//!
//! When a variable is not set the test is **skipped**, and says so loudly on the terminal even
//! when `cargo test` captures output. Skipped does not count as tested: with
//! `SPELAION_TEST_REQUIRE=1` (CI's Linux job) a missing variable fails the test instead.
//!
//! ```no_run
//! #[test]
//! fn reaches_the_target() {
//!     let Some(addr) = spelaionssh_testing::address(spelaionssh_testing::SSH_TARGET) else {
//!         return;
//!     };
//!     // connect to `addr`…
//! }
//! ```
//!
//! The variables, their values for the default compose file and what is behind each one are
//! in `testing/docker/README.md`; `testing/docker/test.env` holds them, ready to load.
//!
//! It also judges lines typed at a shell's prompt the moment it shows ([`FirstKeys`]), for the
//! tests of the core's first-key wait against a real shell.
//!
//! And it gives a test a folder that leaves nothing behind ([`folder()`]).

mod folder;

pub use folder::{Folder, folder};

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The first bastion of the chain bastion1 → [`inside::BASTION2`] → [`inside::TARGET`].
pub const SSH_BASTION: &str = "SPELAION_TEST_SSH_BASTION";
/// The target, directly: a route with no hops.
pub const SSH_TARGET: &str = "SPELAION_TEST_SSH_TARGET";
/// A target whose server has no SFTP subsystem.
pub const SSH_NOSFTP: &str = "SPELAION_TEST_SSH_NOSFTP";
/// The target's own server (its key, users and password) allowing one session per
/// connection (`MaxSessions 1`).
pub const SSH_ONE_SESSION: &str = "SPELAION_TEST_SSH_ONE_SESSION";
/// The target's own server offering only the post-quantum key exchange
/// `sntrup761x25519-sha512`, as OpenSSH 9.0 to 9.8 do (they have no ML-KEM).
pub const SSH_SNTRUP: &str = "SPELAION_TEST_SSH_SNTRUP";
/// The target's own server offering only the classical key exchange `curve25519-sha256`.
pub const SSH_CLASSICAL_KEX: &str = "SPELAION_TEST_SSH_CLASSICAL_KEX";
/// OpenSSH 10.6 with only a post-quantum hybrid host key, `ssh-mldsa44-ed25519` (ADR-029),
/// and that key's host certificate from testing/docker's classical host authority.
pub const SSH_HYBRID: &str = "SPELAION_TEST_SSH_HYBRID";
/// The same server with its hybrid host key and a classical (ed25519) one.
pub const SSH_HYBRID_BOTH: &str = "SPELAION_TEST_SSH_HYBRID_BOTH";
/// The same server with only its classical host key: as if its hybrid key were removed, or
/// hidden by someone who can forge the classical one.
pub const SSH_HYBRID_CLASSICAL: &str = "SPELAION_TEST_SSH_HYBRID_CLASSICAL";
/// A Telnet server with a login prompt.
pub const TELNET: &str = "SPELAION_TEST_TELNET";
/// An SSH server (the target's key) whose port opens only after [`knock_sequence`] is knocked
/// at the same host, once per sequence.
pub const SSH_KNOCK: &str = "SPELAION_TEST_SSH_KNOCK";
/// A host of containers (SSH-93): its own Docker daemon with the containers `app` (running)
/// and `idle` (created), and the accounts `testing/docker/dockerhost/Dockerfile` names.
pub const SSH_DOCKER: &str = "SPELAION_TEST_SSH_DOCKER";
/// The same host's Docker daemon over TLS (SSH-98), for this machine's `docker`: with the
/// client certificate of `<keys>/dockertls`, never the machine's own engine.
pub const DOCKER_TLS: &str = "SPELAION_TEST_DOCKER_TLS";
/// SOCKS5, with [`PROXY_USER`] and [`PROXY_PASSWORD`].
/// A one-node Kubernetes cluster's API (k3s, `--profile kube`), as `127.0.0.1:port`.
pub const KUBE: &str = "SPELAION_TEST_KUBE";
/// A host that has `kubectl` and reaches the cluster (`--profile kube`), as `127.0.0.1:port`.
pub const SSH_KUBE: &str = "SPELAION_TEST_SSH_KUBE";
/// The `kubectl` the Kubernetes tests run; unset, the one on the `PATH`. Not a server: absent
/// is not a skip.
pub const KUBECTL: &str = "SPELAION_TEST_KUBECTL";
/// The cluster administrator's static token (`testing/docker/kube/tokens.csv`), test-only.
pub const KUBE_ADMIN_TOKEN: &str = "spelaion-admin-token";
/// The token of an account that may read the namespace `spelaion-apps` only.
pub const KUBE_READER_TOKEN: &str = "spelaion-reader-token";
pub const SOCKS: &str = "SPELAION_TEST_SOCKS";
/// HTTP `CONNECT`, with [`PROXY_USER`] and [`PROXY_PASSWORD`].
pub const HTTP_PROXY: &str = "SPELAION_TEST_HTTP_PROXY";
/// The same SOCKS5 proxy without authentication.
pub const SOCKS_OPEN: &str = "SPELAION_TEST_SOCKS_OPEN";
/// The same HTTP `CONNECT` proxy without authentication.
pub const HTTP_PROXY_OPEN: &str = "SPELAION_TEST_HTTP_PROXY_OPEN";
/// SOCKS4 and SOCKS4a without authentication: names are resolved, and connections made, on the
/// target's side (OpenSSH's dynamic forward through it), so `127.0.0.1` is the target's own
/// loopback and its echo service there is [`inside::ECHO`].
pub const SOCKS4: &str = "SPELAION_TEST_SOCKS4";
/// The folder of generated keys and `known_hosts`. A relative path is taken from the
/// repository's root.
pub const KEYS: &str = "SPELAION_TEST_KEYS";
/// When set (and not `0`), a missing variable fails the test instead of skipping it.
pub const REQUIRE: &str = "SPELAION_TEST_REQUIRE";

/// The user of every SSH server and of the Telnet login.
pub const SSH_USER: &str = "spelaion";
/// Logins of the targets whose shell is not a POSIX one, with the keys of [`SSH_USER`]: `fish`
/// and `tcsh` (ADR-022).
pub const SSH_USERS_NOT_POSIX: [&str; 2] = ["spelaion-fish", "spelaion-tcsh"];
/// Logins of the targets whose login shell is bash, zsh and BusyBox ash, with the keys of
/// [`SSH_USER`] and no startup file of their own: the follow-the-terminal snippet is added to
/// them by the core's tests (SSH-279). bash reads `~/.bashrc` through `~/.bash_profile`.
pub const SSH_USERS_BY_SHELL: [(&str, &str); 3] = [
    ("bash", "spelaion-bash"),
    ("zsh", "spelaion-zsh"),
    ("ash", "spelaion-ash"),
];
/// A login of the targets (BusyBox ash) whose `~/.profile` the app's smoke test adds the
/// snippet to (SSH-279); no other test writes it.
pub const SSH_USER_FOLLOW: &str = "spelaion-follow";
/// The password of [`SSH_USER`]: the targets and Telnet accept it, the bastions do not.
pub const SSH_PASSWORD: &str = "spelaion-test";
/// The passphrase of the key `id_ed25519_pass`.
pub const KEY_PASSPHRASE: &str = "spelaion-test";
pub const PROXY_USER: &str = "proxyuser";
pub const PROXY_PASSWORD: &str = "proxy-pass";

/// The ports [`SSH_KNOCK`]'s host must be knocked at, in order (`true` for UDP), given the
/// port of its address: the three after it. testing/docker publishes them together (24240,
/// then 24241/tcp, 24242/udp and 24243/tcp), and a compose project that moves its ports keeps
/// them in that order, so the sequence follows the address.
pub fn knock_sequence(ssh_port: u16) -> [(u16, bool); 3] {
    let after = |n: u16| {
        ssh_port
            .checked_add(n)
            .expect("the knock host's port leaves room for its three knock ports")
    };
    [(after(1), false), (after(2), true), (after(3), false)]
}

/// Names and ports that only resolve inside the environment: from a hop, or on a proxy.
pub mod inside {
    /// Reachable from bastion1 and the proxies.
    pub const BASTION2: &str = "bastion2:22";
    /// Reachable from bastion2 and the proxies.
    pub const TARGET: &str = "target:22";
    pub const TARGET_NOSFTP: &str = "target-nosftp:22";
    pub const TELNET: &str = "telnet:23";
    /// The host that has `kubectl`, behind bastion2.
    pub const KUBEHOST: &str = "kubehost:22";
    /// An echo service on the targets' own loopback: what a forward from a target reaches.
    pub const ECHO: &str = "127.0.0.1:7777";
}

/// The address in `var` (`host:port`), or `None` after printing that the test is skipped.
pub fn address(var: &str) -> Option<String> {
    let value = run_or_skip(var)?;
    Some(value.into_string().unwrap_or_else(|value| {
        panic!("{var} is not valid UTF-8: {value:?}");
    }))
}

/// The folder of generated keys ([`KEYS`]), or `None` after printing that the test is skipped.
/// It panics when the variable is set but the folder does not exist: that is a mistake, not a
/// reason to skip.
pub fn keys() -> Option<PathBuf> {
    let value = run_or_skip(KEYS)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = root.join(value);
    assert!(
        path.join("known_hosts").is_file(),
        "{KEYS} is {}, which holds no known_hosts: has `docker compose up` run in testing/docker?",
        path.display()
    );
    Some(path)
}

/// What a variable's value means for the test: run with it, or skip with that message. A
/// missing value that is required panics.
fn lookup(
    var: &str,
    value: Option<OsString>,
    require: Option<OsString>,
) -> Result<OsString, String> {
    if let Some(value) = value.filter(|value| !value.is_empty()) {
        return Ok(value);
    }
    let test = std::thread::current().name().unwrap_or("a test").to_owned();
    let required = require.is_some_and(|value| !value.is_empty() && value != "0");
    if required {
        panic!("{test}: {var} is not set, and {REQUIRE} says every test must run");
    }
    Err(format!(
        "SKIPPED: {test}: {var} is not set. Start testing/docker and load its test.env \
         (testing/docker/README.md). Skipped is not tested."
    ))
}

/// How long the core holds the first key after a shell asks where its cursor is (SSH-234:
/// `SETTLE` and `CONPTY_PROMPT_HOLD` in spelaionssh-core's `settle.rs`, which a test cannot
/// reach).
pub const FIRST_KEY_WAIT: Duration = Duration::from_millis(150);

/// Lines typed at a shell's prompt the moment it shows, judged by what the guide promises
/// (`docs/guide/containers.md`, "Typing at a shell's first prompt"): a shell that runs within
/// [`FIRST_KEY_WAIT`] of its question gets the line whole. A loss counts against the core only
/// when the shell reacted to the line within that wait, which only keys sent too early explain.
/// A loss whose shell reacted later is the shell not running for longer than the wait (a
/// container short of CPU on a busy machine): the limit the guide names, said on the terminal
/// and not failed. If more than half of the rounds are in that case, the machine was too busy
/// to test anything, and that fails too.
#[derive(Debug, Default)]
pub struct FirstKeys {
    rounds: usize,
    beyond: usize,
}

impl FirstKeys {
    /// One line: whether it lost its start, and how long after the shell's question was seen
    /// its first reaction to the line arrived. `output` is what the session printed, for the
    /// message.
    pub fn round(&mut self, round: usize, lost: bool, reacted_after: Duration, output: &str) {
        self.rounds += 1;
        if !lost {
            return;
        }
        assert!(
            reacted_after > FIRST_KEY_WAIT,
            "round {round} lost the start of its line, and the shell reacted {reacted_after:?} \
             after its question, within the wait of {FIRST_KEY_WAIT:?}: the first key went too \
             early. {output:?}"
        );
        self.beyond += 1;
        // Straight to the terminal, as a skip is: `eprintln!` would be captured.
        let _ = writeln!(
            std::io::stderr(),
            "\nround {round} lost the start of its line, the shell reacting {reacted_after:?} \
             after its question: longer than the wait, the limit the guide names\n"
        );
    }

    /// After the last round.
    pub fn finish(self) {
        assert!(
            self.beyond * 2 <= self.rounds,
            "{} of {} rounds found a shell that ran later than the wait: the machine was too \
             busy to test the wait",
            self.beyond,
            self.rounds
        );
    }
}

fn run_or_skip(var: &str) -> Option<OsString> {
    match lookup(var, std::env::var_os(var), std::env::var_os(REQUIRE)) {
        Ok(value) => Some(value),
        Err(message) => {
            // Straight to the terminal: `eprintln!` would be captured, and hidden when the
            // test passes.
            let _ = writeln!(std::io::stderr(), "\n{message}\n");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_knock_ports_follow_the_knock_hosts_port() {
        assert_eq!(
            knock_sequence(24240),
            [(24241, false), (24242, true), (24243, false)],
            "testing/docker's own ports, as CI publishes them"
        );
        assert_eq!(
            knock_sequence(29240),
            [(29241, false), (29242, true), (29243, false)]
        );
    }

    #[test]
    fn a_set_variable_is_returned() {
        let value = lookup("V", Some("127.0.0.1:1".into()), None);
        assert_eq!(value, Ok("127.0.0.1:1".into()));
    }

    #[test]
    fn unset_or_empty_is_skipped() {
        for (value, require) in [(None, None), (Some(""), None), (None, Some("0"))] {
            let message = lookup("V", value.map(Into::into), require.map(Into::into)).unwrap_err();
            assert!(message.starts_with("SKIPPED: "), "{message}");
            assert!(message.contains("V is not set"), "{message}");
        }
    }

    #[test]
    #[should_panic(expected = "V is not set")]
    fn required_and_unset_fails() {
        let _ = lookup("V", None, Some("1".into()));
    }

    #[test]
    #[should_panic(expected = "V is not set")]
    fn required_and_empty_fails() {
        let _ = lookup("V", Some("".into()), Some("1".into()));
    }

    #[test]
    fn a_whole_line_or_a_loss_beyond_the_wait_passes() {
        let mut keys = FirstKeys::default();
        let after = FIRST_KEY_WAIT + Duration::from_millis(1);
        keys.round(0, false, Duration::from_millis(5), "");
        keys.round(1, true, after, "");
        keys.round(2, false, after, "");
        keys.finish();
    }

    #[test]
    #[should_panic(expected = "the first key went too early")]
    fn a_loss_within_the_wait_fails() {
        FirstKeys::default().round(0, true, FIRST_KEY_WAIT, "ed-0-42: not found");
    }

    #[test]
    #[should_panic(expected = "the machine was too busy")]
    fn mostly_losses_beyond_the_wait_fail() {
        let mut keys = FirstKeys::default();
        let after = FIRST_KEY_WAIT * 2;
        keys.round(0, true, after, "");
        keys.round(1, true, after, "");
        keys.round(2, false, after, "");
        keys.finish();
    }
}
