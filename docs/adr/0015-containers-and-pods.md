# ADR-015: Containers and pods are sessions, reached with the platform's own command

- **Status:** Accepted, conditional on its own experiment (SSH-91)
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

## Revisit if
The experiment shows `exec` sessions are not solid enough through an SSH exec channel or a
local pseudo-terminal on one of the three systems; or users often lack `kubectl`, and then
an in-process client can replace the command behind the same configuration.
