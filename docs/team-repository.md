# A team's repository of connections

How a team keeps its SSH and Telnet connections in a git repository that every member opens in
SpelaionSSH, from an empty repository to a second person connecting (TEAM-1 to TEAM-10,
ADR-014). The template is `templates/team-repository/`: copy it to start.

## What goes in it, and what never does

A team folder is a directory with a `.spelaion/` in it, usually the root of a repository:

```
our-connections/
├── README.md
├── .github/workflows/spelaionssh-check.yml   the check on every pull request
└── .spelaion/
    ├── servers/                one file per server; directories are folders
    │   ├── _folder.toml        defaults for every server below it
    │   ├── prod/
    │   │   ├── _folder.toml    production's defaults: its type, its route
    │   │   └── web-1.toml
    │   └── staging/db.toml
    ├── tunnels/bastion.toml    a network profile: proxy and jump servers, in order
    ├── snippets/restart.toml   a saved line the team sends, reviewed as a server is
    ├── connection-types.toml   the environment types and what each asks first
    └── known_hosts             the reviewed host keys
```

Every file is described in [configuration.md](configuration.md). SpelaionDB reads
`tunnels/`, `connection-types.toml` and `known_hosts` too, in the same format.

**Never in the repository**: a password, in clear or encrypted; a private key; anything that
turns agent access on; a program to run. `spelaionssh check` refuses each of them, and the app
refuses the last two even from a file it trusts: a repository's file never chooses a program
to run (`cmd:`, `op://`, a hop's `command`) nor lets an agent in.

A git repository is the recommended home, because git is where a team reviews its changes. It
is not required: any folder with a `.spelaion/` opens the same way, a network share included.

## 1. Start from the template

```sh
git init our-connections
cp -r spelaionssh/templates/team-repository/. our-connections/
cd our-connections
```

Replace the example servers with yours. A server needs its `host`; what every server shares
(the user, the ways to log in, the route) goes in a `_folder.toml` above it, once. Or open the
folder in the app (step 4) and use its editor, choosing this folder in "Save in": it writes the
same files, keeping their comments and order.

## 2. What differs per person: variables

A value that is each person's own, such as their user name or the path of their key, is a
variable: `user = "${user.name}"`, `identity_file = "${user.key}"`. Each person gives its value
once, the first time a connection needs it; the app keeps it in their own `user.toml`, outside
the repository. Variables are for names and paths, never for passwords: they are written as
plain text.

## 3. Passwords: keys first, then named secrets

The documented way for a team is to need no password at all:

- **Keys in an agent**: `auth = ["agent", "key"]`, with each person's key path as a variable.
- **SSH certificates** from your team's authority: a server's `certificate`, or the
  `<key>-cert.pub` beside each key; and `@cert-authority` in `known_hosts` for the hosts.

Where a server takes only a password, the file **names** a secret and never holds it:

```toml
auth = ["password"]
password = { secret = "keychain:directory" }
```

Each person types the directory password once, when a connection first needs it; it goes to
their system's keychain, under this repository's name for it, and every connection that names
`directory` uses it. Change it once in Settings → Variables and secrets, and every connection
has the new one. A password the whole team shares lives in your team's password manager: each
person copies it from there once. A team's file cannot read the manager itself, since that
would mean the repository choosing a program to run on every member's machine.

## 4. Host keys

Put the hosts' keys in `.spelaion/known_hosts`, from a source you trust (your administrators'
published fingerprints, or `ssh-keyscan` on a network you trust, compared with them), or a
`@cert-authority` line for a host CA. A newcomer's first connection to those hosts is then
already verified. A key that differs from the reviewed one is a blocking error, never a
question with a button to accept it.

## 5. Check every change

`spelaionssh check` validates the folder without trust, secrets or a keychain, so it runs in
any CI. The template's workflow runs it on every pull request; run it before you commit too:

```sh
spelaionssh check --strict .
```

It fails on a file that does not load (a snippet with keys, a button or a tab among them), a
route that names a profile the folder does not have,
a malformed variable, an invalid secret reference, a password in a file or a command, a private
key anywhere in the repository, and agent access; `--strict` fails on its warnings too (a
production server with agent forwarding, a broken `known_hosts` line). Each finding names the
file, line and column.

Commit, push, and protect the main branch so that a change needs a pull request, a green check
and a teammate's review.

## 6. The first person: open, trust, connect

1. In SpelaionSSH, the side panel's folder button, "Open team folder…", and the folder you
   cloned the repository into. Its connections are listed as a group, marked "Not trusted".
2. **Trust** it, once you have read what it holds and trust who can change the repository.
   Trusting records what every server, folder file, profile, snippet, type and host key looks
   like now.
3. Open a connection. One dialog asks for every value you have not given: your variables, and
   the named secrets not yet in your keychain. Then it connects.

## 7. The second person

The same three steps on their machine: clone, open the folder, trust it, open a connection.
They are asked for their own user name, key and directory password, once, and connect. A
second connection that names the same values asks nothing.

## 8. After every pull: review

When someone changes the repository and you pull, or a shared folder changes on disk, the app
notices within seconds. A server whose file changed, or whose folder file, profile, type or
host key changed, is not used until you review it, nor is a snippet whose file changed (its
name included): the group says "Changes to review", and the
review shows every item field by field, before and after, to accept one by one or all
together. Nothing of a changed item is resolved, and none of your secrets is sent for it,
before you accept it. A session already open goes on; the changed server is not reconnected
until then.

What you save from the app's own editor into the folder needs no review on your machine: it is
yours. Your teammates review it in the pull request, and then on their machines.

## Several folders, read-only, out of reach

- Several team folders can be open at once, each trusted on its own; a connection sees its own
  folder and your personal one, never another team's.
- A folder can be opened read-only (its group's menu): never offered as a place to save, its
  servers viewed in the editor and not changed.
- A folder that cannot be reached (a share that is down) stays in the tree, its servers listed
  as you last trusted them, and none opens until it is back.
