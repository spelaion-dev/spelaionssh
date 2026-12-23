# Security review

What was reviewed, what was found and where each finding went. A later review adds a section
on top; this one is kept as it was.

Since ADR-043, part of the code named below is in
[`spelaion-common`](https://github.com/spelaion-dev/spelaion-common): the transport (`auth.rs`,
`proxy.rs`, `keygen.rs`), `Secret`, and the keychain and the password programs that were the
core's `secrets.rs` (`keychain.rs` and `secret_programs.rs` of `spelaion-files`).

## 2026-12-09 (v0.2.0 and `dev` after it)

Done by an agent, reading the code; nothing in it was tried against a running app by a person.
`docs/mcp-security.md` is the MCP server's own threat model, with a test for each claim, and is
not repeated here.

### Every place a secret passes
Secrets are passwords, key passphrases, keyboard-interactive answers, keychain values, proxy
passwords, the sudo password of the explorer, the export passphrase and the X11 cookie.

- **The type.** `Secret` (then `crates/spelaion-transport/src/secret.rs`; since ADR-043,
  `spelaion-secret` in `spelaion-common`) prints as `***` and
  cannot be serialized (tested). The page's `SecretText` (`apps/desktop/src-tauri/src/prompts.rs`)
  can be read from the page, never sent to it.
- **Each `expose()` outside tests** hands the text only to what needs it, and no error made
  there repeats it:
  - russh's password and keyboard-interactive authentication, and the key decoder (`auth.rs`);
  - the SOCKS5 and HTTP proxy handshakes (`proxy.rs`);
  - the key generator and passphrase change (`keygen.rs`);
  - the local X display (`x11.rs`);
  - sudo's input, never its command line (`files.rs`, tested by `files_as_user.rs`);
  - the keychain (`secrets.rs`): keyring-core's errors were read and none prints the value;
  - Argon2 and the sealed export (`transfer/`).
- **Plain strings.** Every password field in the transport and the core is a `Secret`. The
  `String` fields named for passwords in the configuration and the page hold references
  (`keychain`, `env:`, `op://`, `cmd:`), never values. A password written as text in a file is
  refused with a fixed message.
- **Logs and files.** The product crates have no `tracing` or `log`. The connection log holds
  hosts, methods and fingerprints, tested with `holds_none`. The session log holds what the
  server printed, never what the person typed. Every file's parse error goes through
  `FileProblem::from_toml`, which never quotes the line.
- **The audit and MCP results.** An entry holds the request and a summary, never the output or
  a file's content. An agent's own command is audited as it wrote it: a secret the agent
  itself writes inline is stored, by design (`docs/mcp-security.md`).
- **Command lines.** No secret is a process argument. `op read` gets the reference.
  `docker`, `podman` and `kubectl` get paths. Before-connect and external tools have no
  placeholder for a password (a test refuses `{password}`).
- **The page.** It never uses `localStorage`, `sessionStorage` or `console`. Prompt answers,
  missing values, named secrets and the export passphrase are read from the field and the
  field is emptied. Finding 2 is the exception.

### Dependencies
- `cargo deny check`: advisories, bans, licenses and sources all pass. CI runs it on every pull
  request (`deny.toml`).
- `npm audit` in `apps/desktop`: 0 vulnerabilities, with and without dev dependencies. CI does
  not run it (finding 5).

### What needs the owner's approval
`.github/CODEOWNERS` lists the security files: host keys, authentication and the SSH agent
client, secrets and their redaction, the connection log, the trust of team folders, the
before-connect tools, agent access, the audit, the MCP server and its threat model, updates,
the Tauri capabilities and the content security policy, `deny.toml`, CI and `SECURITY.md`.
GitHub does not enforce that approval yet: the owner and the agents share one account, so
requiring it would only force merges with `--admin` (`.github/branch-protection/README.md`).
It is a rule the agents keep (ADR-016, `AGENTS.md`), and `CODEOWNERS` marks those pull
requests for the owner. It becomes enforced once agents have an account of their own.
(Since ADR-045, 2026-12-23, there are two owners: the one who is not the author approves, and
`dev`'s protection requires it.)

### Findings
None is blocking: no realistic path takes a secret to a log, a message, an event, the audit, an
MCP result or a process argument. Each finding has an item.

| # | Finding | Weight | Item |
|---|---|---|---|
| 1 | When a password program (`op read`, `cmd:`) fails, up to 300 characters of its error output go into the error, and through an agent's call into the audit and the MCP refusal. Its standard output, where the password is, is never kept; a script that prints a secret to its error output would leak it. | Minor | SSH-222 |
| 2 | The key dialogs (generate, change passphrase, save as OpenSSH) hold passphrases in React state, and do not clear them when cancelled. The rest of the page reads secrets from the field. | Minor | SSH-223 |
| 3 | `Secret` is not wiped from memory when dropped, and a few plain copies are left: keyboard-interactive answers, the proxy's handshake, the sudo line, the export's and the import's documents. | Defence in depth | SSH-224 |
| 4 | When sudo's credentials are cached, the explorer's password line is passed on to the SFTP program, which discards it. | Defence in depth | SSH-225 |
| 5 | Nothing checks the page's npm dependencies for advisories in CI. | Minor | SSH-226 |
| 6 | GitHub's private vulnerability reporting, which `SECURITY.md` points to, is turned off in the repository's settings. | Owner's setting | The owner turns it on |
