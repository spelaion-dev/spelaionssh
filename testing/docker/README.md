# Test environment

The servers the tests run against: an SSH target, the same target without SFTP, two bastions
in a chain (the second also shaped like an old server on two more ports), a SOCKS5 proxy, an
HTTP proxy and a Telnet server. Everything listens on `127.0.0.1` only, on fixed ports.

```
host ──127.0.0.1:24221──► bastion1 ──(mid)──► bastion2 ──(inner)──► target:22
                                              bastion2:2200, :2201
                                                                    target-nosftp:22
                                                                    telnet:23
host ──127.0.0.1:24222──► target
host ──127.0.0.1:24223──► target-nosftp
host ──127.0.0.1:24230──► telnet
host ──127.0.0.1:24240──► knock (only after knocking :24241/tcp, :24242/udp, :24243/tcp)
host ──127.0.0.1:24280──► proxy, SOCKS5 ──────┐
host ──127.0.0.1:24281──► proxy, HTTP CONNECT ─┴─► bastion2, target, target-nosftp, telnet
host ──127.0.0.1:24282/24283──► the same two, without authentication
host ──127.0.0.1:24250──► dockerhost (also behind bastion2, as "dockerhost")
host ──127.0.0.1:24251──► dockerhost's Docker daemon (TLS, client certificate only)
```

## Starting and stopping it

With Docker (Docker Desktop on Windows and macOS), from this folder:

```sh
docker compose up -d --build --wait
```

The first `up` builds two small Alpine images and generates the keys into `./keys`; it takes
under a minute. `--build` matters after a change to `server/` or `proxy/`; without it an old
image is reused. A server recreated that way usually comes back at another address, sometimes
one that was another server's, and the SOCKS proxy (Dante) keeps the addresses it resolved:
Compose restarts the proxy whenever it recreates or restarts a server behind it
(`depends_on` with `restart: true`), so the proxies never reach a server at a stale address.
If one ever reports that it could not reach a server the others reach, `docker compose
restart proxy`. To stop it and delete the containers and networks (the keys stay):

```sh
docker compose down
```

The smoke test of the app on Windows starts what it needs of this environment itself, and
removes only what it started: `scripts\full-smoke.ps1` (CONTRIBUTING.md). It uses this file's
project (`spelaionssh-testing`) on its default ports, and never runs `docker compose down`. It
refuses when that project was brought up from another folder; then give it an environment
(below) with `-TestEnv`.

## Several environments at once

Several sessions test at the same time, each in its own worktree. A compose project belongs to
the folder its `up` ran in: an `up` of the same project from another worktree recreates its
containers with that worktree's `./keys`, under whoever is using them (their host keys change,
and a running smoke test fails on "the server key has changed"). And archiving a session
deletes its worktree with its ignored files, `./keys` among them, under the containers that
mount it. So a session never runs `docker compose up` here on a project another session uses.

An **environment** is a copy of this folder with a name, a compose project, host ports and keys
of its own, kept outside every worktree. `scripts\testenv.ps1` (Windows PowerShell 5.1 or
PowerShell 7) brings one up, from the checkout it runs in:

```powershell
powershell -NoProfile -File scripts\testenv.ps1 up -Name ssh-267 -Kube   # -Kube: with k3s and kubehost
powershell -NoProfile -File scripts\testenv.ps1 status -Name ssh-267     # each service, and k3s pods stuck Pending
powershell -NoProfile -File scripts\testenv.ps1 list
powershell -NoProfile -File scripts\testenv.ps1 down -Name ssh-267 -Purge
```

- It lives in `%USERPROFILE%\.spelaionssh-testenv\<name>` (or `SPELAION_TESTENV_HOME`): a
  copy of this folder with its own `keys`, and `test.env` with its variables. Not under
  `AppData`, which an app installed from a package may see a private copy of, and Docker
  Desktop then could not mount.
- Its compose project is `spelaionssh-<name>`. Its ports are this folder's with their first
  three digits replaced (`SPELAION_TESTENV_PORTS` in compose.yaml): `-Ports 251` puts bastion1
  on `127.0.0.1:25121` and the target on `127.0.0.1:25122`. Without `-Ports`, the first of 250
  to 299 that no other environment has and whose ports are free (none listened on, none in a
  range Windows keeps for Hyper-V). `known_hosts` names the servers by those ports.
- **`testing` is the shared environment**: compose project `spelaionssh-testing`, on the
  default ports (242xx), which `test.env` in this folder names. One session (the coordinator)
  brings it up and keeps it; the others use it as it is. A copy of one's own (named after the
  item, `ssh-267`) is for a change to this folder (a server, a key, a port), for a smoke test
  while another runs on the shared one, or when the shared one is unhealthy.
- `up` refuses an environment whose last `up` was from another checkout that still exists and
  whose containers are there, unless `-Force`; `down` too, and `down` of `testing` always needs
  `-Force`. `up` and `down` wait for no one: while a smoke test uses the environment they
  stop at once (the lock below).
- Cost, measured on 2026-12-20 with `-Kube`: no image of its own (the same files give the same
  layers, under the copy's own tags), about 150 MB of disk in containers and volumes, about
  850 MB of memory (k3s 580 MB, Docker in Docker 170 MB), and 50 s for an `up` once the images
  are built. Bring yours down with `-Purge` when its item is done: that removes its containers,
  volumes, the image tags built for it, its folder and keys.

The tests read an environment's variables from its `test.env`, the same as this folder's with
its ports and an absolute `SPELAION_TEST_KEYS`, and the smoke test's `SMOKE_*` after them:

```powershell
Get-Content "$env:USERPROFILE\.spelaionssh-testenv\ssh-267\test.env" | ForEach-Object { $k, $v = $_ -split '=', 2; Set-Item "env:$k" $v }
$env:SPELAION_TEST_REQUIRE = '1'
cargo test --workspace
powershell -NoProfile -File scripts\full-smoke.ps1 -TestEnv ssh-267   # or SPELAION_TESTENV=ssh-267
```

With `-TestEnv` the smoke script starts, changes and removes nothing of the environment: it
checks that the services it reaches run there, and gives the smoke its ports, keys and compose
project. It holds the environment's lock while it runs (a named mutex,
`spelaionssh-testenv-<project>`), so one smoke test at a time uses an environment (two would
share its servers' state: a login's `~/.profile`, the files a step leaves), smoke tests of
different environments run at the same time, and `testenv.ps1 up` or `down` never recreates
an environment under a running smoke.

By hand, without the script (in WSL or on Linux), an environment is this folder with another
project name and ports; its `known_hosts` follows the ports:

```sh
COMPOSE_PROJECT_NAME=spelaionssh-mine SPELAION_TESTENV_PORTS=251 docker compose up -d --build --wait
sed 's/=127\.0\.0\.1:242/=127.0.0.1:251/' test.env > mine.env   # and its keys: ./keys
```

That copy's keys are this folder's `./keys`: give each worktree only one such project.

### Moving the shared environment

To move `spelaionssh-testing` from a worktree to the environment `testing` without changing its
keys (every session's copy of them stays good), when no session is running tests on it:

```powershell
$from = '<the worktree it runs from>\testing\docker\keys'
$to = "$env:USERPROFILE\.spelaionssh-testenv\testing\testing\docker\keys"
New-Item -ItemType Directory -Force $to | Out-Null; Copy-Item "$from\*" $to -Recurse -Force
powershell -NoProfile -File scripts\testenv.ps1 up -Name testing -Kube -Force
```

`-Force` because its containers were brought up from that worktree: `up` recreates each of
them once, from the copy, with the same keys. Afterwards that worktree can go.

### When the shared environment is unhealthy

`scripts\testenv.ps1 status -Name testing` names the services that are not running and
healthy, and the k3s pods stuck Pending. Fixing them is the shared environment's owner's: one
service at a time, `docker compose -p spelaionssh-testing ... up -d --no-deps <service>` from
its folder, never recreating the others; `docker restart spelaionssh-testing-k3s-1` when its
pods stay Pending. Meanwhile, test on an environment of your own.

## The variables the tests read

Tests never assume the environment is up: each reads the address it needs from a variable,
and **without it the test is skipped** and prints a `SKIPPED:` line saying which variable was
missing. Skipped is not tested. CI's Linux job sets `SPELAION_TEST_REQUIRE=1` as well, which
turns a missing variable into a failure.

| Variable | Default compose | What is there |
|---|---|---|
| `SPELAION_TEST_SSH_BASTION` | `127.0.0.1:24221` | bastion1, the chain's first hop |
| `SPELAION_TEST_SSH_TARGET` | `127.0.0.1:24222` | the target, directly (no hops) |
| `SPELAION_TEST_SSH_NOSFTP` | `127.0.0.1:24223` | the target without the SFTP subsystem (it has `scp`, for the SCP fallback) |
| `SPELAION_TEST_SSH_ONE_SESSION` | `127.0.0.1:24224` | the target's server allowing one session per connection |
| `SPELAION_TEST_SSH_SNTRUP` | `127.0.0.1:24225` | the target's server offering only the post-quantum key exchange `sntrup761x25519-sha512` |
| `SPELAION_TEST_SSH_CLASSICAL_KEX` | `127.0.0.1:24226` | the target's server offering only the classical key exchange `curve25519-sha256` |
| `SPELAION_TEST_SSH_HYBRID` | `127.0.0.1:24270` | the hybrid server (OpenSSH 10.6) with only its post-quantum hybrid host key, `ssh-mldsa44-ed25519`, and that key's host certificate |
| `SPELAION_TEST_SSH_HYBRID_BOTH` | `127.0.0.1:24271` | the same server with its hybrid and its classical (ed25519) host keys |
| `SPELAION_TEST_SSH_HYBRID_CLASSICAL` | `127.0.0.1:24272` | the same server with only its classical host key |
| `SPELAION_TEST_TELNET` | `127.0.0.1:24230` | the Telnet server |
| `SPELAION_TEST_SSH_KNOCK` | `127.0.0.1:24240` | the knock host: SSH only after the knock sequence, knocked at the three ports after this one (24241/tcp, 24242/udp, 24243/tcp). A compose project that moves the host's ports keeps them together: `127.0.0.1:29240:22`, then `29241:24241/tcp`, `29242:24242/udp` and `29243:24243/tcp`, and this variable says `127.0.0.1:29240` |
| `SPELAION_TEST_SOCKS` | `127.0.0.1:24280` | the SOCKS5 proxy |
| `SPELAION_TEST_HTTP_PROXY` | `127.0.0.1:24281` | the HTTP `CONNECT` proxy |
| `SPELAION_TEST_SOCKS_OPEN` | `127.0.0.1:24282` | the SOCKS5 proxy without authentication |
| `SPELAION_TEST_HTTP_PROXY_OPEN` | `127.0.0.1:24283` | the HTTP `CONNECT` proxy without authentication |
| `SPELAION_TEST_SSH_DOCKER` | `127.0.0.1:24250` | a host of containers: its own Docker daemon (Docker in Docker, privileged) with `app` running (labels `tier=web`, `team=ops`), `idle` created (`tier=batch`) `talker` running and printing a line a second (`team=ops`), `limited` running held to 2 ms of CPU every 100 ms (`docker update --cpus 0.02`, SSH-234), and `cycler` running, which only the containers test stops, starts and restarts (SSH-251); for the files of a container (SSH-97), `files` (every busybox program, `/data/hello.txt`), `lean` (only `sh`, `stat`, `cat` and `readlink`) and `bare` (no shell at all), all running; accounts `spelaion` (may use `docker`), `spelaion-denied` (gets Docker's "permission denied"), `spelaion-noengine` (no engine on its `PATH`), `spelaion-podman` (a stand-in `podman` that answers with Podman's JSON and records its arguments in `/tmp/podman-calls`), `spelaion-rootless` (the real Podman, rootless, no `docker`; its containers `web` running and `batch` created) and `spelaion-podman-docker` (the same Podman, and a `docker` that runs it, as Fedora's and RHEL's `podman-docker` does; its container `web` running and printing a line a second, SSH-400) |
| `SPELAION_TEST_DOCKER_TLS` | `127.0.0.1:24251` | dockerhost's daemon for this machine's `docker` (SSH-98): `DOCKER_HOST=tcp://…`, `DOCKER_TLS_VERIFY=1` and `DOCKER_CERT_PATH=keys/dockertls`, the client certificate `gen-keys.sh` makes. The daemon takes no other client, and a test never reaches the machine's own engine |
| `SPELAION_TEST_KUBE` | `127.0.0.1:24260` | a one-node Kubernetes cluster (k3s), **only with `docker compose --profile kube up -d --wait`**. Accounts are static tokens (`kube/tokens.csv`): `spelaion-admin` (a cluster administrator) and `spelaion-reader` (may read `spelaion-apps` only). `kube/fixtures.yaml` puts a deployment, a stateful set, a daemon set and a finished job in `spelaion-apps`, a deployment in `spelaion-secret`, and in `spelaion-forward` a web server (`busybox httpd`, answering `spelaion-echo`) behind the service `echo` on port 80, and in `spelaion-panes` a deployment `trio` of three pods (SSH-100: opened together in panes). The tests write their own kubeconfig; none of yours is read. The tests also need `kubectl`: the one on the `PATH`, or `SPELAION_TEST_KUBECTL` |
| `SPELAION_TEST_SSH_KUBE` | `127.0.0.1:24261` | a host that has `kubectl` and reaches the k3s (also behind bastion2, as `kubehost`), **only with `--profile kube`**: accounts `spelaion` (the cluster's administrator), `spelaion-reader` (may read `spelaion-apps` only) and `spelaion-nokubectl` (no `kubectl` on its `PATH`), each with its own kubeconfig |
| `SPELAION_TEST_SOCKS4` | `127.0.0.1:24284` | SOCKS4 and SOCKS4a without authentication: OpenSSH's dynamic forward through the target, so names resolve and connections start on the target's side (`127.0.0.1` there is the target's loopback) |
| `SPELAION_TEST_KEYS` | `testing/docker/keys` | the generated keys and `known_hosts`; a relative path is taken from the repository's root (an environment's `test.env` gives an absolute one) |
| `SPELAION_TEST_REQUIRE` | unset | `1`: a missing variable fails the test instead of skipping it |
| `SPELAION_TEST_SSH_AGENT` | unset (not in `test.env`) | any value: the test of a forwarded agent runs (`tests/session_options.rs` of the core), with the agent of this computer, which must be running: on Unix the one of `$SSH_AUTH_SOCK`, on Windows OpenSSH's service or Pageant. CI's Linux job starts an agent and sets it. The tests that put keys into one are `spelaion-common`'s |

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
| `bastion1` | `127.0.0.1:24221` | OpenSSH, keys only, port forwarding (`direct-tcpip`) and no shell; host keys of three types (ed25519, ECDSA P-256, RSA) |
| `bastion2` | `bastion2:22`, from bastion1 or a proxy | the same, with only an ed25519 host key |
| `bastion2`, legacy algorithms | `bastion2:2210` to `bastion2:2217`, from bastion1 or a proxy | old equipment that speaks only what the `legacy_algorithms` switch adds (ADR-019): 2210 only the legacy key exchanges (`diffie-hellman-group14-sha1`, `group-exchange-sha1`, `group1-sha1`) and only the legacy ciphers (`aes256-cbc`, `aes192-cbc`, `aes128-cbc`, `3des-cbc`); 2211 to 2213 one of those key exchanges each, in that order, with the modern ciphers; 2214 to 2217 one of those ciphers each, in that order, with the modern key exchanges |
| `bastion2`, old MACs | `bastion2:2200` and `bastion2:2201`, from bastion1 or a proxy | the same server shaped like an old one: AES-CTR ciphers only, so a MAC must be agreed; 2200 offers only `hmac-sha1` and `hmac-md5`, 2201 only `hmac-md5` (no client of ours should agree one) |
| `target` | `127.0.0.1:24222`; `target:22` from bastion2 or a proxy | OpenSSH with a shell and a PTY, SFTP, keys and a password, `MaxSessions` 10 (OpenSSH's default); a host certificate for its ed25519 key, shown only to a client that asks for certificates |
| `target`, one session | `127.0.0.1:24224`; `target:2222` behind | the target's server (same host key, users and password) with `MaxSessions 1`: a second shell, SFTP channel or command on one connection is refused |
| `target`, one key exchange | `127.0.0.1:24225` (`target:2230` behind) and `127.0.0.1:24226` (`target:2231`) | the target's server (same host key, users and password) offering one key exchange (AUTH-10): 2230 only the post-quantum `sntrup761x25519-sha512`, as OpenSSH 9.0 to 9.8, which have no ML-KEM; 2231 only the classical `curve25519-sha256` |
| `target-nosftp` | `127.0.0.1:24223`; `target-nosftp:22` behind | the target without the SFTP subsystem; its health check fails if sshd offers one |
| `hybrid` | `127.0.0.1:24270` (`:22`), `127.0.0.1:24271` (`:2222`), `127.0.0.1:24272` (`:2223`) | OpenSSH 10.6 on Alpine 3.25 (the other servers are OpenSSH 10.0 on 3.22), keys only (`id_ed25519`), for post-quantum hybrid host keys (ADR-029): 22 shows only its `ssh-mldsa44-ed25519` key, and that key's host certificate from `host_ca` (a classical authority) to a client that asks for certificates; 2222 that key and a classical ed25519 one, as `ssh-keygen -A` leaves a server; 2223 only the classical one. Besides `keys/authorized_keys` it reads the account's own
`~/.ssh/authorized_keys`, where `tests/hybrid_user_key.rs` installs a hybrid user key the key
generator made (SSH-220). Its keys are `keys/hostkeys/hybrid`, made by the `hybrid-keys` service (`hybrid/gen-keys.sh`, OpenSSH 10.6's `ssh-keygen`); no line of `keys/known_hosts` names it, so the tests write their own |
| `telnet` | `127.0.0.1:24230`; `telnet:23` behind | BusyBox `telnetd`, with option negotiation and a login prompt |
| `knock` | `127.0.0.1:24240`, knocked at `127.0.0.1:24241`/tcp, `:24242`/udp, `:24243`/tcp | the target's sshd (same host key, password and key) behind a gate: port 22 lets one connection through after the three knocks in that order, the last less than 30 s before, and closes any other before sshd sees it. `knock_sequence` in `spelaionssh-testing` |
| `proxy` | `127.0.0.1:24280` (SOCKS5), `127.0.0.1:24281` (HTTP); without authentication `127.0.0.1:24282` (SOCKS5), `127.0.0.1:24283` (HTTP) | Dante and tinyproxy, with a user and a password, and each again without; they resolve names on their side. On `127.0.0.1:24284`, SOCKS4/SOCKS4a without authentication: OpenSSH's dynamic forward through the target (`proxy/start.sh`) |

- Each hop sees only the next one: `bastion2` does not resolve from the host, and `target`
  does not resolve from bastion1 (a route that skips a hop fails).
- The targets allow remote forwards too (`AllowTcpForwarding yes`, SSH-67); the bastions only
  local ones.
- The targets accept the environment variables `LANG` and `SPELAION_*` (`AcceptEnv`, SSH-71), so
  a test sees one set and another refused, and allow agent forwarding (OpenSSH's default).
- The targets forward X11 (`X11Forwarding yes`, SSH-72), with `xauth` for sshd's cookie and
  `xset` as a client to try it. The X server is the test's own, on this machine.
- Both targets run an echo service on their own `127.0.0.1:7777`, which only a forward from
  the target reaches.
- Every server has `vim` and `htop`, the full-screen programs the core's copy of the screen
  is tested with.
- A second user, `spelaion-sudo`, with the same keys and password, for browsing files as root
  (SSH-59): `spelaion` may start `/usr/lib/ssh/sftp-server` through `sudo` with no password,
  `spelaion-sudo` only with its password; neither may run anything else through `sudo`.
  `/root/secret.txt` holds `secret` and only root can read it.
- Two more users with the same keys and password, whose login shell is not a POSIX one:
  `spelaion-fish` (`fish`) and `spelaion-tcsh` (`tcsh`). The app sends them no quoted path and
  no script (ADR-022): its files by commands and its key install are refused for them.
- Four more users with the same keys and password and no startup file of their own, whose
  startup file gets the follow-the-terminal snippet (SSH-279): `spelaion-bash` (`bash`, its
  `~/.bash_profile` reading `~/.bashrc` as Debian's and Red Hat's skeletons do),
  `spelaion-zsh` (`zsh`) and `spelaion-ash` (BusyBox `ash`, `~/.profile`) for the core's tests
  (`SSH_USERS_BY_SHELL`), and `spelaion-follow` (`ash`) for the app's smoke test. Each test
  removes the file it wrote.
- The targets read each user's own `~/.ssh/authorized_keys` too, after `/keys/authorized_keys`:
  the keys the app installs on a server (SSH-136). A test leaves it absent when it ends.
- SSH user: `spelaion`, on every server. Password `spelaion-test`: the targets accept it, the
  bastions do not. The Telnet login is the same user and password.
- OpenSSH's per-source penalties are off on every SSH server (`PerSourcePenalties no`, in
  `server/sshd_*.conf`). The tests drop many connections before authenticating on purpose (a
  refused or changed host key, a banner check), all from the same few addresses, and with
  OpenSSH's defaults (9.8 and later) a few runs back to back made the servers refuse those
  addresses for minutes (`Disconnected` during the handshake). Everything else keeps OpenSSH's
  defaults.
- Each server may use up to 512 MB (`mem_limit`). With 64 MB, the target's page cache filled
  its memory during the transfers tests on CI, and the kernel killed the sshd of a test's
  connection: the client saw its channels end mid-upload (russh-sftp says "sender dropped"),
  and the server's log said only `mm_reap: preauth child terminated by signal 9`. That line
  in a server's log means the kernel killed it for memory, not that the client closed it.
- Proxies: user `proxyuser`, password `proxy-pass` on 24280 and 24281; 24282 and 24283 ask for nothing (their SOCKS5 offers only "no authentication", their HTTP proxy no `Proxy-Authorization`).
- bastion1's three host keys: a client asking with the default order (ed25519 first, as
  OpenSSH's and `russh`'s do) is shown the ed25519 one; asking for ECDSA or RSA first shows
  that one. The server never chooses.
- bastion2's old-server listeners are the lines of SpelaionDB's `testing/docker` (its SDB-562
  and ADR-097), for a hop whose server has only SHA-1 or MD5 MACs.
- target's host certificate is signed by `keys/host_ca` for the names `target`, `127.0.0.1`
  and `localhost`, with no end date. A client that trusts `host_ca.pub` with a
  `@cert-authority` line is shown it; OpenSSH's client asks for certificates by default and,
  with no such line, checks the key inside against `known_hosts` as before.
- The targets trust `keys/user_ca.pub` for user certificates: `id_cert` logs in with
  `id_cert-cert.pub`, and not without it.
- Not here: keyboard-interactive authentication (Alpine's OpenSSH has no PAM). The
  transport's tests use a small SSH server of their own for it.

## Keys

The `keys` service runs [`gen-keys.sh`](gen-keys.sh) on every `up` and makes whatever is
missing in `./keys`, which git ignores. None of its private keys is ever committed: delete
`./keys` and the next `up` makes new ones.

| File | What it is |
|---|---|
| `id_ed25519` | the client's key, without a passphrase |
| `id_ed25519_pass` | with the passphrase `spelaion-test` |
| `id_rsa` | RSA 3072 without a passphrase (the `rsa-sha2` path) |
| `id_agent` | for tests that load it into an agent and never read it from disk |
| `id_ecdsa` | ECDSA P-256 without a passphrase |
| `id_rsa_pem`, `id_rsa_pkcs8` | `id_rsa` as PKCS#1 PEM (AES-128-CBC) and as encrypted PKCS#8, both with the passphrase `spelaion-test` |
| `id_ecdsa_pem`, `id_ecdsa_pkcs8` | `id_ecdsa` as SEC1 PEM and as PKCS#8, without a passphrase |
| `authorized_keys` | what every SSH server accepts for `spelaion`: `id_ed25519`, `id_ed25519_pass`, `id_rsa`, `id_agent`, `id_ecdsa`, and the PuTTY test keys of `ppk/` (`ppk_rsa.pub`, `ppk_ed25519.pub`) |
| `hostkeys/<server>/` | each SSH server's ed25519 host key, the same across containers; bastion1 also has `ssh_host_ecdsa_key` (P-256) and `ssh_host_rsa_key` (3072) |
| `user_ca`, `user_ca.pub` | a user certificate authority, which the targets trust (`TrustedUserCAKeys`) |
| `id_cert`, `id_cert-cert.pub` | a key that is in no `authorized_keys`, and its certificate from `user_ca` for `spelaion`: it logs in to the targets only with the certificate |
| `host_ca`, `host_ca.pub` | the authority of target's host certificate; no `known_hosts` line names it |
| `hostkeys/target/ssh_host_ed25519_key-cert.pub` | target's host certificate, from `host_ca` |
| `known_hosts` | every one of those host keys under the names a test reaches them by: `[127.0.0.1]:24221` (its three types), `bastion2`, `[bastion2]:2200`, `[bastion2]:2201`, `[bastion2]:2210` to `[bastion2]:2217`, `target`, `[127.0.0.1]:24222`, `[127.0.0.1]:24225`, `[127.0.0.1]:24226`, `target-nosftp`, `[127.0.0.1]:24223` |

`known_hosts` holds every key every server can show, so it is complete whatever type a client
asks for. A test of a changed host key writes its own `known_hosts` with another key for the
same name.

The PuTTY keys are test values committed in `ppk/`, private halves included, byte for byte (two
have Windows line endings, which its `.gitattributes` keeps): the core's `tests/install_key.rs`
logs in with one. The `keys` service mounts that folder read-only and reads only the `.pub` files.
`spelaion-common`, whose transport's tests log in with every one of them, has the same files.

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
