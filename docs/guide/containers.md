# Containers

The Docker or Podman containers of a server, and of this computer, open as sessions like any
other. The app uses the host's own `docker` or `podman`, through the connection it already has:
nothing is installed on the server.

## A host's containers

**Containers** in an SSH tab's menu, **Ctrl+Shift+K**, or **Show or hide the server's
containers** in the palette, opens the panel **Containers of …** beside the session. It lists the
host's containers, each with its name, image and state as text (**Running**, **Exited**,
**Paused**…), and a filter. **Ask again** lists them anew. If the host has neither `docker` nor
`podman` for the account, or the engine refuses the account, the panel says so.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/containers-panel-dark.png">
  <img src="images/containers-panel-light.png" alt="The containers panel beside a session" width="1280">
</picture>

For the selected container:

- **Shell** opens a shell in it (the first of `bash` and `sh` it has) as a session: a tab or a
  pane like any other, with its log and windows.
- **Logs** opens its logs as a session that follows them; **Search the scrollback** searches
  them.
- **Files** opens its files in the explorer ([below](#a-containers-files)).
- **Open in** chooses where these go: **a pane beside** the host's session, or **a tab**.
- **Start**, **Stop** and **Restart** ask first, saying what happens to what runs in it and to
  whoever uses it: stopping `web` on `db-prod` says "Everything running in web on db-prod stops,
  for everyone who uses it, until someone starts it again." On a server whose environment type is
  guarded, they ask a second time, naming the type.

| Keys, in the panel | |
| --- | --- |
| ↑ ↓ Home End | select |
| Enter | open the selected container's shell |
| ↓ from the filter | go into the list |
| Escape | close the panel |

When a container stops, its session says **The container stopped.** A container's tab moves to
another window with its container, like any tab.

### When you close a container's shell

Closing a container's or a pod's tab, quitting the app or installing an update ends its shell
and the program running in it, as closing an SSH session does. A program you left running on purpose (with
`nohup` or `setsid`, or in `tmux`) goes on, and so does every other shell of the container. To
tell its shell from the others, the app starts it with a variable, `SPELAION_SESSION`, which you
see in `env`.

The shell and its program stay in the container, until it stops or you end them there, when the
app cannot reach it any more: the connection was lost, the app was ended by force or the
computer went off, or the server did not do it within a second and a half of quitting (five
seconds of closing a tab), because it did not answer or had not started the shell yet.

## This machine's containers

Where this computer has Docker or Podman, the activity bar has **This machine's containers**
(also **Show or hide this machine's containers** in the palette). It lists them the same way,
with **Shell**, **Logs**, **Start**, **Stop** and **Restart**; their sessions open in a tab of
their own. Their files cannot be browsed yet.

## A host's Kubernetes

**Kubernetes**, in a session's tab menu (or **Show or hide the server's Kubernetes** in the
palette), opens a panel beside the pane that uses the server's own `kubectl` and kubeconfig,
through the connection it already has. It is one tree: the kubeconfig's **contexts** (its
clusters), and under each its **namespaces**, and under each its **pods**, each with its phase
(**Running**, **Pending**…) and the workload it belongs to (a deployment, stateful set, daemon
set or job). A pod with more than one container opens one level more, into its containers. Each
level is asked for the first time you open it, saying so while it waits, and if `kubectl` fails
its message shows in its place. The filter at the top narrows what the tree shows: a pod by its
name, phase, containers or workload, and a namespace or a context by its name. **Ask again**
asks for everything open again.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/kubernetes-tree-dark.png">
  <img src="images/kubernetes-tree-light.png" alt="The Kubernetes tree beside a session, a pod open into its containers" width="1280">
</picture>

A double click on a pod opens a shell in it (the first of `bash` and `sh` it has), in its default
container; on a container, in that container. The right button (or the menu key, or Shift+F10)
opens a pod's or a container's menu:

- **Shell** opens a shell in it.
- **View logs** opens its logs as a session that follows them.
- **Files** opens its files in the explorer, as a container's ([below](#a-containers-files)).
- **Open all pods of …**, on a pod of a workload, opens every running pod of that workload, each
  in a pane of one tab, in one **input group**: what is typed in one goes to all of them, and
  every pane's header says "Input group N · M sessions". On a production or other guarded server
  it asks first, saying that every line reaches all of them at once.

**Open in**, at the bottom, chooses where these go: **a pane beside** the host's session, or
**a tab**. A pod's session is not kept in the saved workspace.

| Keys, in the tree | |
| --- | --- |
| ↑ ↓ Home End | select |
| → ← | open and close a level, or go into it and back to the row above |
| Enter | open a pod's or a container's shell, or open and close a context or a namespace |
| the menu key, Shift+F10 | a pod's or a container's menu |
| ↓ from the filter | go into the tree |
| Escape | close the panel |

## Your own clusters

Where this computer has `kubectl`, the activity bar also has **Kubernetes** (**Show or hide your
Kubernetes clusters** in the palette): the same tree of your own kubeconfig's clusters, without a
server. Its sessions open in a tab of their own. A pod's or a container's menu also has **Forward a
port…**, which forwards a **Port on this computer** (empty, a free one) to the **Pod's port**;
[Forwards](forwards.md#starting-and-stopping-them) lists it and stops it. A service's port cannot be
forwarded from the window yet.

The app uses the `kubectl` on the `PATH` and the kubeconfig it reads by default. To use others, name
them in `[kubernetes]` of your `ssh/settings.toml`, which has no page in Settings
([`../configuration.md`](../configuration.md#sshsettingstoml)).

## Cluster entries

A cluster entry is a file under `clusters/` that names one context, one namespace and which of its
pods it means ([`../configuration.md`](../configuration.md#clusters)). The tree lists each one
after its folder's servers: your own after your servers, a team folder's inside its group. Its row
shows its environment type and namespace, and says when it cannot open as it is: **Not trusted**,
**To review**, **Values missing: N**, **Not valid** or **Unreachable**.

**Open in Kubernetes** (or Enter, or a double click) opens it in the Kubernetes view, its tree
open at its context and namespace and its first pod selected, through the `kubectl` of the server
it names, else your own. A team folder's entry whose file changed since you trusted it shows the
review first, and opens once you accept; a value it needs and you have not given (such as
`${user.kube_context}`) is asked first, once. **New cluster…**, in the menu beside **New
connection**, and **Edit…** save one in your personal folder or a team folder you may save in, as
a server is saved. There is no field for a `kubectl`, a kubeconfig or a credential: those stay in
your own settings and kubeconfig.

## A container's files

**Files** in a host's containers panel browses the container's files and copies them to this
computer, through the host's engine and connection: the line under the list says "in the
container …, through its host's connection …". Everything goes through a shell in the container,
so a container with no `sh` shows none of its files. What needs a program the container's image
lacks is turned off, and the explorer names the program. The rest works as for a server's files
([Files](files.md)).

## A container saved as a connection

A server's file can name one container of its host. Opening that server then connects to the
host and goes straight into the container, with no other step:

```toml
schema_version = 1
name = "Web app"
host = "docker-1.internal"
user = "${user.name}"

[container]
label = "com.example/role=web"   # or: name = "web"; one of the two
engine = "docker"                # docker or podman; absent: docker, else podman
session = "shell"                # shell, or logs
```

The container is looked up each time it opens, by its name or by a label, so a label still
finds it after it was recreated. None, or more than one, fails the session with a message that
names the containers there are. A folder file cannot say it, and a Telnet server cannot have it.
In a team folder it is reviewed like every other field. This is written in the server's file;
the editor has no field for it yet. [`../configuration.md`](../configuration.md#a-container-saved-as-a-connection)
has the rules.

## Typing at a shell's first prompt

Many containers' shells (BusyBox's, in Alpine and most small images) drop the keys that reach
them together with their terminal's answer to "where is the cursor", which they ask at every
prompt. The app holds the first key after a prompt for up to 150 ms so they arrive apart, and
nothing typed is ever sent twice or out of order.

What it cannot cover is a shell that does not run for longer than that after its prompt: a
container held to a very small CPU limit, or one on a machine so busy that its shell waits its
turn. If you type at once into such a shell, up to the first 10 characters of the line can be
lost, and the shell says it does not know the command. Measured with a container allowed 5 ms
of CPU every second, 1 line in 10 lost its start; with the usual limits (a period of 100 ms,
even at 2 ms of it) none did. Type the line again, or wait until the shell answers a key
before typing a long one.
