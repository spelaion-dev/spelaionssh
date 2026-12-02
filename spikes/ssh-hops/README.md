# Spike: one SSH connection for a shell, SFTP and a forward, through two hops

Phase 0, experiment 2 (SSH-2). **Throwaway code**: it exists to produce the evidence recorded
in [ADR-003](../../docs/adr/0003-in-process-ssh.md) and
[ADR-010](../../docs/adr/0010-file-transfer.md), and nothing in the product depends on it. It
is its own Cargo workspace, outside the repository's.

It accepts every host key and only prints it: host keys are ADR-007's subject, not this
experiment's.

## What is here

- `compose.yaml`: a target behind two bastions. Only `bastion1` is published
  (`127.0.0.1:42221`); `bastion2` is reachable only from `bastion1`, and `target` only from
  `bastion2`. The bastions give no shell, only `direct-tcpip`. The `keys` service generates
  the test keys into `./keys` on the first `up`.
- `compose.baseline.yaml`: also publishes `bastion2` (42222) and `target` (42223), to measure
  the same thing through one hop and none.
- `docker/target`: OpenSSH with a shell, the SFTP subsystem, an echo service on its own
  `127.0.0.1:7777` (what the forward reaches), 1 GiB of random bytes in memory at
  `/data/big.bin`, and `/srv/fixtures`, a folder of awkward files (links, a FIFO, names that
  are not UTF-8, a 5 GiB sparse file, 10,000 entries, files of other owners).
- `src/`: a program on `russh` 0.65 (`ring` backend) and `russh-sftp` 4.0. Each hop is an SSH
  connection carried by a `direct-tcpip` channel of the hop before it.

## Running it

```sh
docker compose -f compose.yaml -f compose.baseline.yaml up -d --build --wait
cargo build --release
B=target/release/ssh-hops-spike

$B three                       # shell + SFTP + forward at once, through two hops
$B connect --runs 20           # time per hop; --auth key|rsa|passphrase|agent-openssh|agent-pageant|agent-env
$B channels --runs 20          # what one more channel costs on a live connection
$B stages                      # where the time of a short command goes
$B download --out out/big.bin --verify      # 1 GiB by SFTP while typing in the shell
$B download --mode exec --no-typing         # the channel's ceiling, without SFTP
$B download --second-connection             # the transfer on a second connection
$B upload [--writes 64] [--write-len 261120]
$B sessions                    # OpenSSH's MaxSessions
$B probe                       # what russh-sftp gives a file explorer

# The same through one hop, and none:
$B --port 42222 --via target:22 download
$B --port 42223 --via "" download
```

Agents hold only the test key `keys/id_agent`, which the program never reads from disk when it
authenticates. It is loaded and removed through the agent protocol itself, and the program
never asks an agent to sign with any other key:

```sh
$B --auth agent-pageant agent add      # or agent-openssh, agent-env
$B --auth agent-pageant connect
$B --auth agent-pageant agent remove
```

Names that are not UTF-8 need `russh-sftp`'s `raw-string` feature, on by default here
(`raw-names`). `cargo build --release --no-default-features` builds without it, to see what
is lost.

For the Linux numbers the program was built and run in a `rust:1-slim` container attached to
the stack's `public` network (`--host bastion1 --port 22`), next to OpenSSH's own client for
comparison.

## Cleaning up

```sh
docker compose -f compose.yaml -f compose.baseline.yaml down -v
```
