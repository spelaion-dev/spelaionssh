# ADR-010: Built-in SFTP with an SCP fallback

- **Status:** Accepted (phase 0's experiment 2 met its condition: see "Phase 0 evidence")
- **Confirmed by the owner:** 2026-12-02
- **Date:** 2026-12-01
- **Accepted by the owner:** 2026-12-01
- **Amended by:** ADR-021 (at most two transfers at once per connection; a transfer with no
  free session waits in the queue)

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

## Phase 0 evidence
Experiment 2 (SSH-2), run on 2026-12-01 and 2026-12-02. Neither "Revisit if" happened: **SFTP
and the shell share one connection through two hops, and `russh-sftp` 4.0 has what the
explorer needs**, with the gaps listed below, none of which needs a client of our own. The
setup, the versions and what was not tested are in ADR-003's evidence; the code is in
`spikes/ssh-hops/`. Everything ran on one machine, so **no figure includes network latency
or loss**: they are ceilings of the software, not what a user sees over a real link.

**A 1 GiB download while typing.** 1 GiB of random bytes read from the target's memory with
`russh-sftp`'s `File`, through two bastions, while about 18 keys a second were typed into a shell
on the same connection, each waiting for its echo. Three runs wrote the file to disk and
compared its SHA-256 with the target's: identical each time.

| Download of 1 GiB, MiB/s | Windows client | Linux client |
|---|---|---|
| SFTP through two hops, typing | 90, 114, 106 (to disk); 114 | 162, 144 |
| SFTP through two hops, not typing | 109, 119 | 139 |
| A command's output (`cat`), two hops: the channel without SFTP | 115 | 165 |
| SFTP through one hop / no hop, typing | 120 / 112 | |
| SFTP with `aes256-gcm`, two hops / no hop, typing | 126 / 128 | |
| SFTP, two hops, one read at a time (`max_concurrent_reads = 1`) | 24 | |
| OpenSSH's `sftp` client, two hops (its time includes connecting) | 102 | 149 |
| OpenSSH's `sftp` client, no hop | 126, 134 | |

`russh-sftp` reads ahead with 16 requests of 255 KiB by default, and that is what makes it
as fast as OpenSSH's client: one request at a time is five times slower. Two hops cost
nothing measurable here against none: the machine's loopback and Docker's port forwarding
are the limit.

**Does the shell stay responsive?** Yes. Echo of a key, 90 to 160 keys per run:

| Echo of a key, Windows client, two hops | Median | 95th percentile | Worst |
|---|---|---|---|
| Idle | 1.7 to 2.4 ms | 1.9 to 7.7 ms | 2.0 to 22 ms |
| During the download, same connection | 8.3 to 9.2 ms | 21 to 24 ms | 29 to 45 ms |
| During the download, on a second connection | 2.1 ms | 3.4 ms | 4.9 ms |

On the Linux client: 1.2 ms idle, 5.1 to 5.3 ms during the download (worst 14 ms), and
1.1 ms with the transfer on a second connection. So the decision's fallback works as written,
and on this evidence it is not needed: sharing the connection adds 7 ms to a key. A link
with real latency and a full send window was not tried, and is where it could matter.

**Uploads need a setting changed.** 128 MiB uploaded through two hops, SHA-256 compared:

| Upload of 128 MiB, MiB/s | Windows client | Linux client |
|---|---|---|
| `russh-sftp` defaults (16 writes of 32 KiB in flight) | 42 to 50 | 25 |
| `max_concurrent_writes = 64` | 89 | 174 |
| `max_write_packet_len = 261120` (the server's limit) | 91 | 156 |
| Into a command's input (`cat >`): the channel without SFTP | 96 | 122 |
| `russh-sftp` defaults, one hop / no hop | 115 / 121 to 156 | |
| OpenSSH's `sftp` client, two hops (its time includes connecting) | 49, 51 | 80, 87 |

With its defaults an upload through two hops is two to seven times slower than it can be, and
keys typed meanwhile echo in up to 51 ms. Either setting removes it. Downloads need none.

**What `russh-sftp` 4.0 gives the explorer**, checked against OpenSSH's `sftp-server`
(protocol 3 with `posix-rename`, `hardlink`, `fsync`, `statvfs`, `limits`, `expand-path`,
`lsetstat`, `copy-data`, `home-directory` and `users-groups-by-id`):

| Need | Result |
|---|---|
| List | Works. 21 entries in 6 ms; 10,000 in 260 ms. |
| Stat | Works: `stat` and `lstat`, links told apart, a broken link reported as such, a 5 GiB size right, raw mode bits kept (setuid, sticky, file type). |
| Rename | Works. Plain rename fails onto an existing file, as protocol 3 says; `posix_rename` replaces it. |
| Permissions | Works: `chmod` including setuid, modification time, `chown` (refused with `PermissionDenied` for a user, as it should). |
| Links | Reading a link and making a hard link work. **Making a symbolic link fails against OpenSSH** (see below). |
| Resume | Works both ways: an upload continued by opening without truncating and seeking to the size already there, a download by seeking; append mode and `fsync` too. Bytes compared. |
| Names that are not UTF-8 | **Only with the crate's `raw-string` feature.** With it, such names are listed, read, created and renamed byte for byte. Without it a name is a lossy `String` and using it again gives `No such file`. |
| Errors | `NoSuchFile`, `PermissionDenied` and `Failure` arrive as status codes from the session's methods. |
| Cancel | Dropping a `File` in the middle of a download leaves the session answering 18 ms later. |
| Free space, home, real path | `statvfs`, `expand_path`, `canonicalize` work. |
| As another user (FILE-8) | Works: `sudo -n /usr/lib/ssh/sftp-server` on an exec channel, with `SftpSession` on that channel, read a file only root can read. |

**What it lacks, and what each costs us:**
- **`symlink(path, target)` fails against OpenSSH**, whose server reads that request's two
  arguments in the opposite order from the draft; with the arguments swapped it works. Our
  code must swap them when the server is OpenSSH.
- **`read_dir` returns only when the whole listing has arrived** and drops the server's
  `longname`. Its `RawSftpSession` lists in batches (the first 100 of 10,000 entries after
  5 ms), which is what a big folder needs: the explorer's listing is ours, on the raw session.
- **Owner and group come as numbers only.** Their names need `users-groups-by-id@openssh.com`,
  which has no method but works through `RawSftpSession::extended`. `lsetstat` (changing a
  link itself) and `copy-data` (a copy on the server) have no method either; they were not
  tried.
- **`FileType` is file, folder, link or other.** FIFOs, sockets and devices have to be read
  from the mode bits, which are kept.
- **Errors through `File`'s read and write are `io::Error`s with only the message**: the
  status code is lost there.
- **Times are whole seconds in 32 bits**, as protocol 3 has them.
- **Deleting a folder that is not empty** is refused by the server: walking the tree is ours.

**What the design has to take into account:**
- **The explorer and each transfer want their own SFTP channel.** With a download running on
  the same channel, listing a folder takes 144 ms (worst 214 ms) instead of 6 ms: the
  server answers requests in order, behind the reads already asked for. A second channel of
  the same connection is ready in 5.5 ms and needs no authentication. Two downloads on one
  channel gave 107 MiB/s together, no more than one.
- **Channels are a counted resource**: OpenSSH's `MaxSessions` (10 by default) counts every
  SFTP channel with the shells and commands of the connection (ADR-003's evidence). The
  number of transfers at once per connection has to fit under it, or go to a second
  connection.
- **A request can block an SFTP channel for good.** Opening a FIFO for reading never
  returned: the request timed out in the client and every later request on that channel
  timed out too, because the server's process was stuck. A new SFTP channel on the same
  connection worked at once. The explorer must not open what is not a regular file, and a
  channel whose request timed out has to be replaced.

**Not tested here:** the SCP fallback and listings through the shell; editing a remote file;
the queue, pause and retry; transfers of whole folders; servers other than OpenSSH; a real
network; macOS.
