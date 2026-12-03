# Our team's connections

The SSH and Telnet connections this team shares, for [SpelaionSSH](https://github.com/spelaion-dev/spelaionssh).
Everything is in `.spelaion/`: servers, folders with their defaults, network profiles, the
environment types and the reviewed host keys. Nothing secret is ever written here: a password
is a reference (`keychain:<name>`), each person's values are variables (`${user.name}`), and
each person keeps their own.

## Using it

1. Clone this repository.
2. In SpelaionSSH, the side panel's "Open team folder…": the folder you cloned it into.
3. Read what it holds, then **Trust** it. Nothing of it is used before.
4. Open a connection. The first one asks, in one dialog, for every value you have not given:
   your user name on these servers, the path of your key, the directory password. Each is
   asked once.
5. After every `git pull`, a server that changed waits until you review it, field by field.

## Changing it

Change the files in a branch, with SpelaionSSH's editor ("Save in" this folder) or by hand,
and open a pull request: the `SpelaionSSH check` workflow validates it, and a teammate reviews
it. Run the same check before you commit:

```sh
spelaionssh check --strict .
```

The guide: <https://github.com/spelaion-dev/spelaionssh/blob/main/docs/team-repository.md>.
