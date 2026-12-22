# Spike: a server's CPU, memory and disk without running a command

The evidence of [ADR-041](../../docs/adr/0041-server-figures-in-the-status-line.md).
**Throwaway code**: nothing in the product depends on it. It has no Rust and so no Cargo
workspace: one container holds an OpenSSH server and its clients, and nothing is published.

```
docker build -t spelaionssh-spike-server-figures spikes/server-figures
docker run --rm spelaionssh-spike-server-figures
```

- `inside.sh`: every check, with OpenSSH's own `ssh` and `sftp` on one shared connection.
- `held.py`: SFTP version 3 by hand, to open the two files once and read them again from the
  start, as the core could with `russh-sftp`'s `RawSftpSession`.
- `sshd.conf`: the server, with a login that has a forced command, one shut in an empty
  directory with `internal-sftp`, and one allowed a single session.

## Results (2026-12-22, OpenSSH 10.0p2 on Alpine 3.22, Linux 6.6, Docker on Windows 11)

| Question | Answer |
|---|---|
| What an ordinary login reads over SFTP | `/proc/stat`, `/proc/meminfo` and the size of `/` (`statvfs@openssh.com`), the same with `ash`, `bash` and `fish` as its shell |
| A login with a forced command | Nothing can be read. One SFTP channel starts the forced command **once**; five `exec` requests start it **five** times |
| A login shut in a directory without `/proc` | "not found", and nothing else happens |
| A server that allows one session | The channel is refused ("no more sessions"); the first session goes on |
| 30 readings in sshd's log, default level | None, by either way |
| 30 readings in sshd's log, `VERBOSE` | **2** lines for a held SFTP channel, **60** for a command a reading |
| 10 readings when `sftp-server` logs every operation (`-l INFO`) | **7** lines with the two files held open and the disk asked once, **52** opening the files each time |
| Reading an open `/proc` file again from its start | Gives new figures: 9 of 9 readings differ from the one before |
| Traffic of a reading of CPU and memory | 61 bytes sent, 4.2 KB received (SFTP's own, on 24 CPUs) |
| Cost on the server | One `sftp-server` process, under 1 MB, 1 to 2 ms of CPU a reading (200 readings that also opened the files and asked the disk) |

## What it does not show
- `russh-sftp` itself: the requests are the ones it can send, sent here by other clients.
- A server other than Linux with OpenSSH.
- Logging by `auditd` or by a bastion that records sessions.
- The milliseconds a reading took vary by a factor of three between runs on this machine, so
  the ADR does not use them.
