# Teams

A team keeps its servers, folders, network profiles, environment types and host keys in the
`.spelaion/` folder of a git repository, and every member opens that folder in the app. What
differs per person, a user name or a password, is named there and kept by each person, never in
the repository. Setting up a team's first repository, from the template to a second person
connecting, is [`../team-repository.md`](../team-repository.md); this page is what the window
does with it.

## Opening a team folder

**Open team folder…** (the side panel's header, or **Open a team folder…** in the palette) takes
the folder that holds `.spelaion/`, usually the repository's root. **Open folder** lists its
connections as a group of the tree, beside your personal ones, marked **Not trusted**.
Several team folders can be open at once; a connection sees its own folder and your personal
one, never another team's. A folder outside git, on a network share, opens the same way.

The group's menu has **Trust** or **Review changes…** when the folder waits for you, **Open
read-only** or **Allow saving here**, and **Close folder**. Closing a folder keeps its trust, so
opening it again asks nothing you accepted.

## Trust, and the review after a pull

**Nothing of a team folder is used until you trust it.** Until then the group says that none of
its connections opens, and offers **Trust**. Trust it only if you trust who can change its
repository. Trusting records what every server, folder file, profile, environment type and host
key looks like now.

When the folder changes on disk (a `git pull`, a shared folder), the app notices within seconds,
without a restart. **A server whose file changed, or whose folder file, profile, environment
type or host key changed, is not used until you review it.** The group says **Changes to
review: N** and offers **Review changes…**, which lists each item, **New**, **Changed** or
**Removed**, field by field, with **Before** and **After** as written. **Accept** accepts one
item; **Accept all (N)** every one. A change that turns legacy algorithms on is marked
**Weakens the connection**. Nothing of an item is used, and none of your secrets is sent for
it, until you accept it; if its file changes again while you read it, nothing is accepted and
you read it again. A session already open goes on.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/teams-review-dark.png">
  <img src="images/teams-review-light.png" alt="The review of a team folder's changes" width="1280">
</picture>

A folder that cannot be reached (a share that is down) stays in the tree, its servers listed as
you last trusted them, marked **Unreachable**, and none opens until it is back.

## The team's snippets

A team folder can share saved lines in its `snippets/`. Each is reviewed as a server is: a
snippet that is new or changed, its name included, is an item of **Review changes…**, and is
neither listed nor sent until you accept it. Accepted, it is in Settings' **Snippets**, under
the team folders', and in the command palette as **Send team snippet: …**, sent as your own are
after the window shows each session's line. A team's snippet has no keys and no button: to put
one on a key, add its line to your own snippets.

## Saving in a team folder

A new server's **Save in** offers your personal folder and every team folder you trust and may
save in; **Move to…** moves a server between them. What you save from the app is yours, so it
needs no review on your machine; your teammates review it in the repository. A server that
changed in the folder since you trusted it is never saved over, deleted or moved out until you
review the change. Cluster entries are saved the same way (**New cluster…**, **Edit…**).

**Open read-only** keeps a folder from ever being offered as a place to save: its servers open
in the editor with nothing to change (**View…**). **Allow saving here** undoes it.

## Variables and named secrets

A team's files write what differs per person as a variable, such as `user = "${user.name}"`,
and a password the team's servers share as a named secret, such as
`password = { secret = "keychain:directory" }`.

Before a connection opens, one dialog, **Values for …**, asks for every value it needs that you
have not given: its variables, written as plain text in your `user.toml` (for names and paths,
never passwords), and its named secrets, kept in your system's keychain. **Save and connect**
saves them and connects. A second connection that names the same values asks nothing.

**Settings → Variables and secrets** lists your **Variables**, to **Change** or **Remove**, and
the **Named secrets** your connections use, each **Kept** or **Not given**, to change or remove.
A secret's value is never shown again. Changing a named secret once changes it for every
connection that names it. SpelaionDB, from its version 0.22 on, finds the same ones for the same
folder, and the passwords of the folder's bastions and proxies, so each is typed once for both
products.

## Host keys

A team folder's `known_hosts`, reviewed by the team, is checked before your own, so a newcomer's
first connection to a bastion is already verified. **A key that differs from it is a blocking
error**, even when your own file has the right one ([Routes and
authentication](routes.md#host-keys)). It may pin a server's post-quantum hybrid key
(`ssh-mldsa44-ed25519`), and then only that key proves the server; teammates who open the folder
in SpelaionDB need its version 0.21.0 or later. When a server the file pins by a classical key
proves it also has a hybrid one, its session says so and **Copy the line** gives what to add to
the file. The app never writes that file, and an entry
added or changed by a pull is not used until you review it. **Settings → Known hosts** shows
it, read only.

## What a team folder can never do

Even trusted, a team folder's file never chooses a program to run and never turns agent access
on. So a team's file cannot hold a local shell, a password read through `cmd:` or `op://`, a
hop's `command`, or a tool's program (it only names tools); it cannot choose where a session log
goes or which editor opens a file; and agent access is only ever in your own `ssh/agents.toml`
([Agents](agents.md)). Secrets are never in the repository, in clear or encrypted.

## `spelaionssh check`

`spelaionssh check` validates a team folder without trust, secrets or a keychain, so it runs in
the repository's CI and before a commit:

```bash
spelaionssh check            # the repository in the current directory
spelaionssh check --strict path/to/repository
```

It fails on a file that does not load (an unknown field among them), a profile the folder does
not have, a malformed variable, an invalid secret reference, a password written in a file, a
private key in the repository, and an `agents.toml` or a `tools.toml` in it; it warns about a
`known_hosts` line SSH would not read, a guarded server with agent forwarding, and legacy
algorithms turned on. `--strict` makes warnings fail too. Each problem is printed as
`<file>:<line>:<column>: error: <message>`; it exits with 0 when the folder passes, 1 when it
does not, and 2 when there was nothing to check. The template's workflow runs it on every pull
request ([`../team-repository.md`](../team-repository.md#5-check-every-change)).
