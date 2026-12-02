# Spike: headless MCP through two hops

Phase 0, experiment 4 (SSH-4). **Throwaway code**: it exists to produce the evidence recorded
in [ADR-011](../../docs/adr/0011-mcp.md), and nothing in the product depends on it. It is its
own Cargo workspace, outside the repository's.

A `spelaionssh mcp` stub on `rmcp` 3.12 (MCP over standard input and output) with two tools,
`list_connections` and `run_command`. `run_command` runs a command on its own channel (no PTY)
of a connection that goes through two bastions, authenticated by a key held in an agent. The
server never asks anything: every hop's host key is checked against the app's own
known-hosts file, and what would need a person is a refusal that says what to do in the app.
Connections are kept for reuse and closed after an idle time.

## What is here

- `compose.yaml`: a `target` behind two bastions, and a `stranger` next to it whose host key
  nobody accepts. Only `bastion1` is published (`127.0.0.1:42231`); the bastions give no
  shell, only `direct-tcpip`. The `keys` service generates the test key into `./keys` on the
  first `up`. Every container generates its own host keys when it starts, so recreating one
  changes its key.
- `connections.toml`: the stand-in for the product's configuration, with the two connections.
- `src/route.rs`: the route (as in `spikes/ssh-hops`), with every hop's host key checked;
  an unknown one goes to `Interaction` (`src/interaction.rs`): `NonInteractive` in the
  server, which refuses; `Terminal` in `trust`, the stand-in for the app's dialog.
- `src/server.rs`, `src/pool.rs`: the MCP server, and the actor that keeps connections.
- `src/bench.rs`: an MCP client on `rmcp`'s child-process transport, which starts the server
  afresh for each repetition and times every call.

## Running it

On Windows, with Docker and PuTTY's Pageant (or the Windows OpenSSH agent: `agent =
"openssh"` in `connections.toml` and `--agent openssh` below).

```sh
docker compose up -d --build --wait
export CARGO_TARGET_DIR="$PWD/target"
cargo build --release
B=target/release/spelaionssh

$B agent add                 # loads keys/id_agent into Pageant through the agent protocol
$B trust target --yes        # "accept the keys in the app": writes state/known_hosts

$B bench --reps 20 --calls 5 --out out/bench.json   # first call vs reused connection
$B bench --connection stranger --reps 1 --calls 2   # unknown host key: refused
$B bench --reps 2 --calls 3 --idle-secs 1 --gap-ms 2500   # idle connections are closed
```

The server alone, for an MCP client: `spelaionssh mcp --config <abs path>/connections.toml
[--log calls.jsonl]`. `--log` appends one JSON line per call (no output), written before the
result is returned.

### From a real MCP client

Codex CLI, with the server given on the command line so no configuration file is touched:

```sh
codex exec --skip-git-repo-check --ephemeral -s read-only -m <model> \
  -c 'approval_policy="never"' \
  -c 'mcp_servers.spelaionssh.command="<abs path>/target/release/spelaionssh.exe"' \
  -c 'mcp_servers.spelaionssh.args=["mcp","--config","<abs path>/connections.toml","--log","<abs path>/out/codex-calls.jsonl"]' \
  -c 'mcp_servers.spelaionssh.default_tools_approval_mode="approve"' \
  --json "Call list_connections, then run_command on target twice, then on stranger ..."
```

Without `default_tools_approval_mode="approve"`, `codex exec` cancels every MCP call ("user
cancelled MCP tool call"): it has nobody to ask.

Claude Code should work the same way (`claude -p … --mcp-config <file> --strict-mcp-config
--allowedTools mcp__spelaionssh__run_command`), with a JSON file that is not a settings file;
it was not run, because its command-line login had expired on the test machine.

### What a person does, and how the server refuses it

```sh
$B agent remove; $B bench --reps 1 --calls 1; $B agent add      # key not in the agent
docker compose up -d --force-recreate --no-deps --wait target   # target's host key changes
$B bench --reps 1 --calls 1                                     # blocked, with file and line
sed -i '/^target /d' state/known_hosts && $B trust target --yes # remove it deliberately
```

## Cleaning up

```sh
$B agent remove
docker compose down -v
rm -rf keys state out target
```
