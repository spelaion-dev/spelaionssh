# ADR-025: A typed password serves the same server's other connections while it is logged in

- **Status:** Accepted
- **Date:** 2026-12-03
- **Accepted by the owner:** 2026-12-08, in chat
- **Amends:** ADR-021 (that a second connection asks again for a password)
- **Builds on:** ADR-007 (everything that needs a person goes through `Interaction`), ADR-008
  (secrets by reference, read when connecting, kept in memory only), ADR-011 (agents)

## Context
Some uses of a server need a connection of their own, through the same route:

- the files on another port (`[files] port`, FILE-9, SSH-123);
- the second connection ADR-021 opens, after asking, when the server refuses one more
  session.

A new connection logs in again. It finds what the core already has:

- the secrets the server's file names: the keychain, an environment variable, a secret
  manager (ADR-008);
- the agent;
- the keys the person unlocked: `UnlockedKeys` keeps a typed passphrase, in memory, until
  "Lock keys", the app closes or the key's idle limit passes (AUTH-8, SSH-134).

A password the person typed at a prompt, and did not ask to keep in the keychain, is not
there. It served the login it was typed for and is gone. So:

- **opening the files of a server whose files use another port asks for the same password a
  second time, a moment after it was typed for the shell;**
- the same happens on ADR-021's second connection.

Keeping it would mean holding a server's password in memory longer than today. A server's
password is not like a key's passphrase:

- **it opens the server itself**, where a passphrase only opens a local file;
- **it is often shared**: the same password on many servers, or a team's password (TEAM-4).

## Options
1. **Keep nothing (today).** Every new connection asks for a typed password again. It holds
   nothing longer than its login, but the person types the same password twice in a moment,
   on exactly the servers that set `[files] port`.
2. **Keep it while that server is logged in with it.** The password stays in memory only
   while the connection it opened is up, and serves only new connections the person opens to
   the same hop of the same server.
3. **Keep it until the app closes, with an idle limit, like an unlocked key.** Fewer
   questions, but a server's password would outlive every connection to it, for hours.
4. **Offer only the keychain.** Where the server's file names the keychain, the password
   dialog already offers to remember it there (SSH-155). That does not help a server whose
   reference is a prompt, which is the case here, and it is a lasting choice for what the
   person typed for a moment.

## Decision
**Option 2.**

- **What is kept.** A password typed at a password prompt, once the server accepted it, is
  kept in the core's memory as a `Secret` (it prints as `***` and cannot be serialized).
  - Nothing else is kept: not keyboard-interactive answers, which may be one-time codes, and
    not a password the server refused.
  - It is never written to a file, a log, an event, an audit entry or the page.
  - `spelaionssh mcp` is another process and never sees it.
- **What it serves.** It is kept for one hop of one connection entry: the `ConnectionKey`,
  the hop counted from 1, its host and its user. It answers that hop's password prompt on
  another connection of the same entry, and nothing else.
  - **It serves:** the files on another port, and ADR-021's second connection.
  - **It never serves:** another server, even one with the same host or user; a quick
    connection; a connection an agent asked for (`Asker::Agent`). ADR-021 already refuses
    agents a second connection.
- **How long.** It lives as long as a connection it logged in is up: the one it was typed for,
  and any it later answered for.
  - It is forgotten when the last of those connections closes.
  - It is also forgotten when the person uses "Lock keys", which now locks typed passwords too.
  - Nothing reopens a connection to keep it alive, and no connection is kept open for it.
- **A refusal forgets it.** If the server refuses it on another connection (the password
  changed), it is forgotten and the person is asked, as today.
- **Nothing reconnects on its own.** It answers only a connection the person started, after
  any question ADR-021 asks first. The second connection's question still says it logs in
  again; it no longer promises to ask for the password when one is kept.

## Consequences
- On a server with `[files] port`, the files open with no second question after the shell's
  password was typed. The item that builds this tests it against testing/docker with a
  password prompt: open the shell, type it once, open the files on another port, and nothing
  more is asked.
- A server's password stays in memory for as long as the person uses that server, and no
  longer. A memory dump of the app while it is connected would hold it. It already holds the
  live connection, and while that connection is up, whoever has the dump has the server.
- The same store holds unlocked keys' passphrases and typed passwords, with different
  lifetimes. "Lock keys" clears both, and the keys page counts typed passwords apart, by
  server, never showing one.
- Tests that try to get around it are part of the work:
  - a kept password never reaches another server's prompt, nor a different hop of the same
    one;
  - an agent's connection never gets one;
  - closing the last connection forgets it;
  - nothing of it is in what the core serializes.

## Revisit if
- People ask to keep typed passwords across reconnects: that is the keychain's job, and the
  person's choice (SSH-155).
- A hop's prompt is not a plain password but the server calls it one, and a kept answer sends
  a stale one-time code.
