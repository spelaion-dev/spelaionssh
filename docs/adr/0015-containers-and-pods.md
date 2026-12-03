# ADR-015: Containers and pods are sessions, reached with the platform's own command

- **Status:** Accepted. Its experiment (SSH-91) passed on Windows and on Linux on 2026-12-03;
  a pass on a Linux desktop and on macOS is still the owner's (see "Experiment")
- **Date:** 2026-12-01
- **Accepted by the owner:** 2026-12-01
- **Builds on:** ADR-004 (sessions and views), ADR-008 and ADR-014 (team folders), ADR-011 (MCP)

## Context
The servers a team looks after increasingly run containers: a shell on the host is the first
step, and the second is `docker exec` into a container or `kubectl exec` into a pod, typed by
hand, one terminal at a time. No SSH manager of this kind treats a container or a pod as
something to open, split, type into together with others and share with the team. That is a
difference worth having, and most of it is already built: a session, its views, input groups,
the file explorer, team folders, agents.

Two ways to reach a container or a pod: speak the Docker and Kubernetes APIs in process, or
run the command the user already has. The Docker API needs its socket exposed or forwarded,
which is root on the host for whoever reaches it. The Kubernetes API needs the kubeconfig's
authentication kept up with: certificates, tokens, and the programs that fetch credentials for
EKS, GKE, AKS and OIDC. SpelaionDB reaches Kubernetes by running `kubectl` (its ADR-015) for
that reason.

## Decision
- **A container or a pod's container is a kind of session**, like SSH and Telnet: the same
  lifecycle, views, panes, windows, input groups, session log and, for files, the same
  explorer.
- **Docker and Podman, on a host:** the core runs the host's own `docker` or `podman` through
  the SSH connection it already has to that host, on exec channels: listing, a shell
  (`exec` with a PTY), logs, start, stop, restart, copying files. Nothing is installed on the
  server and no API socket is exposed or forwarded. It works through every hop of the route.
- **Kubernetes:** the core runs `kubectl` (no shell, arguments as a list) with the user's
  kubeconfig, so every way a cluster authenticates works as it does in the user's terminal.
  It runs either on the user's machine, or on an SSH connection (a bastion that has `kubectl`
  and reaches the cluster), which uses the same code as Docker on a host.
- **A session with a program on the user's machine needs a local pseudo-terminal** in the
  core (ConPTY on Windows, a pty on Unix). It is used for `kubectl` and for Docker on the
  user's own machine.
- **Names never become commands.** Container, pod, namespace and context names are checked
  against what those systems allow and passed as arguments, never pasted into a shell line.
- **In a team folder** a cluster is a file like a connection: a context named through a
  variable (`${user.kube_context}`), a namespace, a selector. It holds no credentials: those
  stay in each person's kubeconfig. The `kubectl` program and the kubeconfig file can only be
  set in the personal layer. A cluster entry is under the same trust and review as a
  connection (ADR-014).
- **What can be opened at once:** every pod of a workload, each in a pane, in one input
  group, so one line reaches all of them (ADR-009's rules apply).
- **Agents:** the capabilities of ADR-011 apply to containers and pods the same way, off by
  default, per host or cluster entry, every call audited with the container or pod it ran in.
- **Changing things asks first:** stop, restart and delete are confirmed, twice on a
  production entry.

## Not in the first release
Editing manifests, deploying, Helm, metrics and dashboards: SpelaionSSH opens sessions and
moves files; it is not a cluster manager.

## Consequences
- Kubernetes needs the user's `kubectl`, the one exception to "nothing to install beside the
  app"; without it the app says so and the rest works.
- A host's containers are only as reachable as that host's account allows `docker`.
- The local pseudo-terminal also gives a shell of the user's own machine as a session: the
  owner decided on 2026-12-01 to add it in the same release (WORK-8).

## Experiment (SSH-91)
`spikes/container-exec`, run on 2026-12-03. Results are in its README. Each way in got the
same checks: the size, a resize, `top` and `vi`, Ctrl+C on a `sleep`, a 20 MB flood with the
shell answering after it, and the container killed or the pod deleted under the session.

**What works, everywhere it was run.**
- **Docker over SSH:** `docker exec -it <container> sh` on an exec channel with a PTY, through
  two hops, with the product's own transport. Windows client; the SSH side is the same code on
  every system.
  - A resize reaches the container (window-change, then Docker's own TTY), and Ctrl+C reaches
    the program.
  - The flood ran at 20 MB/s through both hops.
  - A container killed ends the channel at once with exit status 137 (128 + SIGKILL, from
    the `docker` client), and nothing hangs.
  - The command follows ADR-022 with no quoting: a fixed program and options, and the name
    checked against Docker's allowlist and written bare. Hostile names are refused before
    anything is sent.
- **`kubectl exec` and `docker exec` on the person's machine,** in a local pseudo-terminal:
  - on Windows, ConPTY;
  - on Linux, `openpty`, built and run in Alpine containers, not on a desktop.
  Every check passed on both. A pod deleted ends the session about 2 s later (its grace
  period, then `kubectl`); a container killed, at once (0.4 s through ConPTY).
- **The local pseudo-terminal crate is `portable-pty` 0.9** (WezTerm's): one API over ConPTY
  and `openpty`, a list of arguments with no shell, and a resize. It is what the core takes.

**What the core must do, found on Windows:**
- **Answer ConPTY's cursor query.** ConPTY sends `ESC[6n` when it starts and sends nothing more
  until the terminal answers. xterm.js answers, but a local session that has no view yet
  (opened in the background, or by an agent) would wait. The core answers it itself while no
  view is attached.
- **Resolve the program to its `.exe`.** `CreateProcess` through `portable-pty` picked a file
  with no extension on the `PATH` (`Docker\resources\bin\docker`, and a `kubectl` in
  `System32` that is not a program) and failed with "access denied". The core looks the
  program up itself with `PATHEXT` and starts the full path. The person's settings may also
  name the path (the personal layer only, as ADR-015 says).
- **Know the end from the program, not from the output.** ConPTY keeps its output pipe open
  after the program exits, so the session asks the child whether it has ended.
- **Expect ConPTY to rewrite the output.** It turns on win32-input-mode (`ESC[?9001h`) and
  focus reports (`ESC[?1004h`), redraws the whole screen once just after the first prompt, and
  re-encodes what passes through it: 20 MB arrived as 22 MB, at 10–12 MB/s against 16–23 MB/s
  on Linux. Plain VT input works; xterm.js does not speak win32-input-mode and sends VT. The
  core's copy of the screen (ADR-004) must take ConPTY's redraws like any program's.
- **Leave the first moment alone.** The spike waits 1.5 s after the first prompt before it
  types: input sent while ConPTY redrew was not echoed once. The core never types for the
  person; a person who types in that instant may lose a key, which is ConPTY's behaviour.
- **Never touch the person's kubeconfig unasked.** The spike passed its own file both as
  `--kubeconfig` and as `KUBECONFIG`. The machine it ran on has real clusters in its default
  kubeconfig, which the spike never read. The core passes the kubeconfig the person named, or
  none, and never changes the current context.

**Not run:** macOS (there is no Mac; a GitHub runner has no Docker); a Linux desktop (the Linux
run was in containers, with a pty but no desktop terminal); Podman (the same `exec` over SSH as
Docker; its own check comes with the item that builds it). The owner's pass on a Linux desktop
and on a Mac is the first block of the spike's README.

## Revisit if
The experiment shows `exec` sessions are not solid enough through an SSH exec channel or a
local pseudo-terminal on one of the three systems; or users often lack `kubectl`, and then
an in-process client can replace the command behind the same configuration.
