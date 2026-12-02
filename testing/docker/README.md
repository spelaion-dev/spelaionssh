# Test environment

The servers the tests run against: an SSH target, the same target without SFTP, two bastions
in a chain, a SOCKS5 proxy, an HTTP proxy and a Telnet server. Everything listens on
`127.0.0.1` only, on fixed ports.

```
host ──127.0.0.1:24221──► bastion1 ──(mid)──► bastion2 ──(inner)──► target:22
                                                                    target-nosftp:22
                                                                    telnet:23
host ──127.0.0.1:24222──► target
host ──127.0.0.1:24223──► target-nosftp
host ──127.0.0.1:24230──► telnet
host ──127.0.0.1:24280──► proxy, SOCKS5 ──────┐
host ──127.0.0.1:24281──► proxy, HTTP CONNECT ─┴─► bastion2, target, target-nosftp, telnet
```

## Starting and stopping it

With Docker (Docker Desktop on Windows and macOS), from this folder:

```sh
docker compose up -d --build --wait
```

The first `up` builds two small Alpine images and generates the keys into `./keys`; it takes
under a minute. `--build` matters after a change to `server/` or `proxy/`; without it an old
image is reused. To stop it and delete the containers and networks (the keys stay):

```sh
docker compose down
```

## The variables the tests read

Tests never assume the environment is up: each reads the address it needs from a variable,
and **without it the test is skipped** and prints a `SKIPPED:` line saying which variable was
missing. Skipped is not tested. CI's Linux job sets `SPELAION_TEST_REQUIRE=1` as well, which
turns a missing variable into a failure.

| Variable | Default compose | What is there |
|---|---|---|
| `SPELAION_TEST_SSH_BASTION` | `127.0.0.1:24221` | bastion1, the chain's first hop |
| `SPELAION_TEST_SSH_TARGET` | `127.0.0.1:24222` | the target, directly (no hops) |
| `SPELAION_TEST_SSH_NOSFTP` | `127.0.0.1:24223` | the target without the SFTP subsystem |
| `SPELAION_TEST_TELNET` | `127.0.0.1:24230` | the Telnet server |
| `SPELAION_TEST_SOCKS` | `127.0.0.1:24280` | the SOCKS5 proxy |
| `SPELAION_TEST_HTTP_PROXY` | `127.0.0.1:24281` | the HTTP `CONNECT` proxy |
| `SPELAION_TEST_KEYS` | `testing/docker/keys` | the generated keys and `known_hosts`; relative to the repository's root |
| `SPELAION_TEST_REQUIRE` | unset | `1`: a missing variable fails the test instead of skipping it |

[`test.env`](test.env) holds them all. From the repository's root, in bash:

```sh
set -a; . testing/docker/test.env; set +a
cargo test --workspace
```

In PowerShell:

```powershell
Get-Content testing/docker/test.env | ForEach-Object { $k, $v = $_ -split '=', 2; Set-Item "env:$k" $v }
cargo test --workspace
```

In Rust, a test reads them through the `spelaionssh-testing` crate (`testing/support`, a
dev-dependency), which also has the names, users and passwords below as constants:

```rust
let Some(addr) = spelaionssh_testing::address(spelaionssh_testing::SSH_TARGET) else {
    return; // skipped, and said so
};
```

Its `tests/environment.rs` are the smoke tests of this environment: every service answers,
both proxies reach the servers behind them by name and refuse a client without credentials,
and the Telnet server logs in.

## The servers

| Service | Reached at | What it is |
|---|---|---|
| `bastion1` | `127.0.0.1:24221` | OpenSSH, keys only, port forwarding (`direct-tcpip`) and no shell |
| `bastion2` | `bastion2:22`, from bastion1 or a proxy | the same |
| `target` | `127.0.0.1:24222`; `target:22` from bastion2 or a proxy | OpenSSH with a shell and a PTY, SFTP, keys and a password, `MaxSessions` 10 (OpenSSH's default) |
| `target-nosftp` | `127.0.0.1:24223`; `target-nosftp:22` behind | the target without the SFTP subsystem; its health check fails if sshd offers one |
| `telnet` | `127.0.0.1:24230`; `telnet:23` behind | BusyBox `telnetd`, with option negotiation and a login prompt |
| `proxy` | `127.0.0.1:24280` (SOCKS5), `127.0.0.1:24281` (HTTP) | Dante and tinyproxy, both with a user and a password; they resolve names on their side |

- Each hop sees only the next one: `bastion2` does not resolve from the host, and `target`
  does not resolve from bastion1 (a route that skips a hop fails).
- Both targets run an echo service on their own `127.0.0.1:7777`, which only a forward from
  the target reaches.
- SSH user: `spelaion`, on every server. Password `spelaion-test`: the targets accept it, the
  bastions do not. The Telnet login is the same user and password.
- Proxies: user `proxyuser`, password `proxy-pass`. Neither has an anonymous mode.
- Not here yet: keyboard-interactive authentication (Alpine's OpenSSH has no PAM),
  certificates, and proxies without authentication. The items that need them add them.

## Keys

The `keys` service runs [`gen-keys.sh`](gen-keys.sh) on every `up` and makes whatever is
missing in `./keys`, which git ignores. No private key is ever committed: delete `./keys` and
the next `up` makes new ones.

| File | What it is |
|---|---|
| `id_ed25519` | the client's key, without a passphrase |
| `id_ed25519_pass` | with the passphrase `spelaion-test` |
| `id_rsa` | RSA 3072 without a passphrase (the `rsa-sha2` path) |
| `id_agent` | for tests that load it into an agent and never read it from disk |
| `authorized_keys` | what every SSH server accepts for `spelaion`: the four above |
| `hostkeys/<server>/` | each SSH server's ed25519 host key, the same across containers |
| `known_hosts` | those host keys under the names a test reaches them by: `[127.0.0.1]:24221`, `bastion2`, `target`, `[127.0.0.1]:24222`, `target-nosftp`, `[127.0.0.1]:24223` |

The servers only offer their ed25519 host key, so `known_hosts` is complete. A test of a
changed host key writes its own `known_hosts` with another key for the same name.

On Linux the files belong to whoever owns this folder. When the folder looks like root's
(Docker Desktop's mounts of Windows folders, which WSL then sees as root's), the private keys
are left readable by everyone, and OpenSSH's own client refuses them: copy one to a file only
you can read before giving it to `ssh -i`.

## Checking it by hand with OpenSSH

Two hops to the target, from bash (WSL, Linux or macOS), with a private copy of the key:

```sh
K=testing/docker/keys; T=$(mktemp -d); cp $K/id_ed25519 $K/known_hosts $T/; chmod 600 $T/id_ed25519
cat > $T/config <<EOF
Host *
  User spelaion
  IdentityFile $T/id_ed25519
  IdentitiesOnly yes
  UserKnownHostsFile $T/known_hosts
  StrictHostKeyChecking yes
Host bastion1
  HostName 127.0.0.1
  Port 24221
Host bastion2
  ProxyJump bastion1
Host target target-nosftp telnet
  ProxyJump bastion2
EOF
ssh -F $T/config target 'hostname'                                   # a shell, two hops away
echo pwd | sftp -F $T/config -b - target                             # SFTP
echo pwd | sftp -F $T/config -b - target-nosftp                      # fails: no SFTP subsystem
ssh -F $T/config -N -L 17777:127.0.0.1:7777 target & sleep 1; echo ping | nc -q1 127.0.0.1 17777; kill %1
```

`-i` given on the command line does not reach the jump hosts of `ProxyJump`, hence the
config file.
