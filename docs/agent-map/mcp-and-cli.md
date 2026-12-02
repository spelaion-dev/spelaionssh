# MCP and CLI

`crates/spelaionssh-mcp` and `apps/cli`: the `spelaionssh` binary, with `check` for a team
repository's CI and `mcp`, the server agents talk to (ADR-011, ADR-014).

## State
Empty. `check` arrives with SSH-87; the audit and agent access in the core with SSH-60; the
server and its first tools with SSH-61, its non-interactive policy with SSH-62, the file
tools with SSH-63, the threat model with SSH-65.

## `spelaionssh check`
- It uses `spelaionssh-config` alone and reads only the repository: never the personal
  folder, a secret or the keychain. It needs no trust, so it runs in any CI.
- Errors exit with 1; warnings only with `--strict`. One fixture per error and per warning.

## `spelaionssh mcp`
- Over standard input and output, with the `rmcp` crate. No daemon, no network listener, and
  it works with the app closed. It loads the same configuration as the app.
- It drives the core like any adapter, with `NonInteractive`: an unknown host key, a
  passphrase that is not in the keychain, a team server that changed since it was trusted or
  a missing variable is a refusal that says what to do in the app. It never prompts.
- A server is invisible to agents unless the person's `ssh/agents.toml` turns a capability on
  for it: run commands, read files, write files. Each is checked alone, in the core.
- A command an agent runs has its own channel, no PTY and no view. Its input is
  `InputOrigin::Agent`: it never reaches an input group.
- Results are bounded in size and in time, hold no secret, and are marked as data returned by
  a server, never as instructions.
- Every call is audited before its result is returned.
- No classifier decides whether a shell command is harmless: it cannot be done. The boundary
  is the server account's own permissions; a list of allowed commands is a convenience and
  is described as one.

## Tests
A test client over stdio: listing shows only what was granted; each capability refused on its
own; each limit reached; a refused call in the audit. Every claim of the threat model names
the test that proves it.
