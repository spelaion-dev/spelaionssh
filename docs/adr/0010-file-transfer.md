# ADR-010: Built-in SFTP with an SCP fallback

- **Status:** Accepted, conditional on phase 0 (experiment 2)
- **Date:** 2026-12-01
- **Accepted by the owner:** 2026-12-01

## Context
WinSSHTerm hands file transfer to WinSCP, a separate Windows program. The product must do it
itself on the three systems (FILE-1 to FILE-8), without asking for the password again, and
without the app freezing on a large copy.

## Decision
- The file client speaks SFTP in process, with the `russh-sftp` crate, on another channel of
  the session's SSH connection (ADR-003). Opening the explorer authenticates nothing again.
- Listings and metadata are requests to the core. File contents go between the disk and the
  network inside the core: they never pass through the page.
- A transfer is a job in a queue owned by the core, with one lifecycle enum (queued, running,
  paused, done, failed, cancelled), progress events, cancel, retry and resume. A fixed number
  run at once per connection. What to do when a file exists is asked once per batch.
- Where the server has no SFTP subsystem, the client falls back to SCP for contents and to
  commands through the shell for listings, and says which actions are missing in that mode.
- Editing a remote file downloads it to a private temporary folder, watches it and uploads on
  save; the copy is removed when the session ends.
- Browsing as another user starts the server's SFTP program through `sudo`, where allowed.
- No external program is used or bundled.

## Consequences
- Transfers survive closing the explorer's panel, and are shown in every window.
- A connection that carries large transfers shares its bandwidth with its terminal; if that
  hurts typing, transfers move to a second connection of the same route.

## Revisit if
Experiment 2 shows SFTP and the shell cannot share a connection through hops, or `russh-sftp`
lacks something the explorer needs (then: our own client over the same channel).
