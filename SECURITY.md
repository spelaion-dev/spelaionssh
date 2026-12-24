# Security

SpelaionSSH holds the keys to people's servers: their SSH keys, their passwords in the
system's keychain, the host keys they accepted, and, if they turn it on, access for AI agents.
This page says how to report a weakness and what the project promises.

## Reporting a vulnerability

Report it privately, through GitHub: on the repository's **Security** tab, choose **Report a
vulnerability**. Please do not open a public issue, a pull request or a discussion for it.

Say what is affected (the version, the system), what an attacker can do, and how to reproduce
it. A report is read by the maintainer, who answers in the report itself, says whether it is
accepted, and publishes a GitHub security advisory with the fixed release. If you want to be
credited in it, say so.

The code that opens the SSH connections (hops, proxies, logins, host keys), and the one that reads
the files the products share and the passwords they name, is shared with the other Spelaion
products and lives in
[`spelaion-common`](https://github.com/spelaion-dev/spelaion-common). A weakness in it can be
reported [there](https://github.com/spelaion-dev/spelaion-common/security/advisories/new), or
here if you are not sure: the maintainers take it to the right place. Its fix becomes public a
little before the SpelaionSSH release that has it.

## Supported versions

SpelaionSSH is in early releases (0.x). Only the latest release gets security fixes; the app
updates itself from signed GitHub releases when you choose to.

| Version | Fixes |
|---|---|
| Latest 0.x release | Yes |
| Older releases | No: update to the latest |

## What is promised

Each of these is a barrier the code keeps, with tests that try to get around it. A way around
any of them is a vulnerability:

- **Host keys** (ADR-007): a server's key is checked at every hop of a route; a key seen for
  the first time is shown and must be accepted; a key that changed is a blocking error that no
  button accepts.
- **Secrets** (ADR-008): passwords, passphrases and other secrets are never written to logs,
  configuration files, the session log, the audit, events, error messages or results given
  to an agent. They live in the system's keychain or nowhere.
- **Team folders** (ADR-014): nothing of a team's folder is used until it is trusted and
  unchanged since; a repository's file can never choose a program to run, nor turn agent
  access on.
- **Agents** (ADR-011): an agent gets nothing by default; every call is recorded in the audit
  before its result is returned. `docs/mcp-security.md` is the MCP server's threat model,
  each claim with the test that proves it.
- **Updates**: an update is installed only if SpelaionSSH's signing key signed it.
- **Commands** (ADR-022): nothing a person or a server names becomes part of a shell command
  line; no external SSH or file-transfer program is run.

## Out of scope

- What an account on a server can do: SpelaionSSH reaches what that account may reach. Give
  agents an account restricted to what they need (`docs/mcp-security.md`).
- Another program running as the same person on the same machine: it can read what that
  person can, the personal folder and the keychain included.
- The installers are not yet signed by the operating systems (`docs/releasing.md`).
