# ADR-022: How a command for an SSH exec channel is built

- **Status:** Accepted
- **Date:** 2026-12-03
- **Accepted by the owner:** 2026-12-03, in chat, after the review that added the probe of
  the server's shell
- **Builds on:** ADR-010 (file transfer and its SCP fallback), ADR-015 (containers and pods,
  "names never become commands"), ADR-021 (every exec channel is a counted session)
- **Clarifies:** AGENTS.md's non-negotiable "a name (a container, a pod, a host) never becomes
  part of a command line", for the commands the core runs on a server

## Context
AGENTS.md and ADR-015 say a name never becomes part of a command line, and that what the core
runs locally (`docker`, `podman`, `kubectl`) gets a list of arguments, never a shell line.
That rule can be kept exactly on the person's machine, where a program is started with an
argument vector.

Over SSH there is no argument vector. An `exec` request carries one string, which the server
hands to the login user's shell to parse. Some features need a command there that names what
the person chose:
- the SCP fallback for a server without SFTP (SSH-57): `scp -f`/`scp -t` and the listing and
  change commands, each naming a path;
- browsing as another user (SSH-59): `sudo -u <user>` naming an account;
- Docker and Podman on a host (ADR-015): `docker exec` naming a container.

"Arguments only" cannot be literal there, and each item would otherwise invent its own
escaping. A mistake would run what a hostile name says, as the person, on their server.

Which shell parses the string is the server's choice, not ours. Quoting that is safe in one
shell is not safe in every shell: tried in a container on 2026-12-03, the file name
`a\'; touch pwned; echo \`, written between single quotes with each quote as `'\''`, ran
nothing under `sh`, `dash`, `bash` and `zsh`, and created `pwned` under `fish`, which reads
`\'` inside single quotes as a quote. Under `tcsh` nothing ran, but a `!` inside the quotes
is replaced from the command's own words, so the command names another file than the one
chosen.

## Decision
A command the core sends on an SSH exec channel is built only from these parts, in this order:

1. **A fixed program, or a fixed script**, written in the code: a constant path or command
   name (`scp`, `stat`, `/usr/lib/ssh/sftp-server`), or a constant script in POSIX `sh`
   (the loop that lists a folder, the lines that add a public key to `authorized_keys`).
   Never one a file, a server or the person chooses, and a script has no part that is not a
   constant or one of the parts below. What a script needs of the person's that is neither a
   name nor a path (the public key to install) it reads from its standard input, never from
   its text.
2. **Fixed options**, written in the code (`-f`, `-c '%f %s %Y'`, `-n`). A number that goes in
   one (a mode for `chmod`, a size) is formatted by the core from a number, never copied from
   text. A constant holds no backslash and no `!` inside quotes, so every shell reads it alike.
3. **Names checked against an allowlist before the server is asked.** An account, a container
   or a pod name is accepted only if it matches what that system allows, written as a narrow
   allowlist (for an account: ASCII letters, digits, `_`, `-` and `.`, at most 32 characters).
   A name that starts with `-` is refused, so it can never be read as an option. A name that
   does not match is refused with its reason, and nothing is sent. A checked name is written
   bare: the allowlist leaves nothing a shell would interpret.
4. **Paths as single-quoted words after `--`.** A path is written as one word between single
   quotes, a quote inside it written as `'\''`, and only after a `--` that ends the program's
   options. A path that is not UTF-8, or holds a NUL, cannot be written and is refused (the
   SFTP way, which has no shell, keeps working with such names).
5. **Nothing else of the person's input.** Text the person typed for another purpose (a
   search, a description), a variable's value or a server's output is never part of the
   command. Where a feature needs more than this, it gets a new ADR first.

One helper in the core builds each kind of part: one that checks a name against its allowlist,
and one that quotes a path (`files::quote` today). Every item that sends a command uses them,
and none writes its own.

**The server's shell is probed before a quoted word or a script is sent.** Part 4 and the
scripts of part 1 are safe only where the login shell reads them as a POSIX shell does. So on
each connection, before the first command that carries a quoted path or is a script, the core
sends a fixed probe with nothing of the person's in it:

```
printf %s 'a\'\''b!c'
```

and goes on only when the answer is exactly `a\'b!c`. The probe holds what a quoted path can
hold that shells disagree on: a backslash before a quote, the `'\''` that stands for a quote,
and a `!`. `sh`, `dash`, `bash` and `zsh` give that answer; `fish` and `tcsh` do not. With
any other answer, or none, the features that send such commands are refused on that server,
saying that its login shell does not read quoted names as they need; nothing with a name or a
path of the person's has been sent. What needs no shell (SFTP) keeps working there. A command
made only of a fixed program, fixed options and checked names (part 3) has nothing a shell
could read otherwise, and needs no probe.

**Secrets never go in the command.** A password `sudo` wants is written to the program's
standard input (`sudo -S -p ''`), as a `Secret` exposed only for that write. It is never in the
command line, an environment variable, a log or an error.

**Every item that sends such a command has hostile-name tests** against a real server
(testing/docker). For each name or path it takes, a test:
- tries a name with a quote, `;`, `$(…)`, a backquote, a space and a leading `-`, for example
  `a'b; touch pwned-$(id -u) #`;
- uses that name through every operation that takes it;
- checks that nothing ran: the file the payload would leave is absent;
- checks that a name outside the allowlist is refused before anything is sent.

And an item that sends a quoted path or a script has a test, against a real server whose login
shell is `fish`, that the probe refuses it and that nothing ran.

## Alternatives
- **Double quotes, or a backslash before each special character:** each shell has its own
  list, and `$`, a backquote and `\` stay live inside double quotes. Single quotes have one rule
  in every POSIX shell.
- **Sending names on the program's standard input instead:** possible for some programs, not
  for `scp`, `stat` or `docker exec`, which take their names as arguments.
- **A helper installed on the server that takes an argument vector:** it would have to be
  installed and trusted on every server, which ADR-010 and ADR-015 rule out ("nothing is
  installed on the server").
- **Refusing every name a shell could misread:** it would refuse ordinary file names with
  spaces or quotes, which people do have. Quoting keeps them usable.
- **Asking the server which shell it runs** (`$SHELL`, `$0`): a name says little about how
  a shell and its options read a quote. The probe asks the question that matters.
- **Wrapping every command in `sh -c '…'`:** the outer shell still parses the wrapped text,
  with the same quoting problem one level up.

## Consequences
- SSH-57 (SCP fallback) follows this rule: every path through `quote`, after `--`. Its test
  round-trips a file named `a'b; touch pwned-$(id -u) #`, and nothing runs.
- SSH-59 (files as another user) follows it: a fixed program path, the account checked
  against its allowlist, and the password on standard input. Its tests try `root; id`,
  `-u root`, `root$(id)` and `a b`.
- Docker and Podman on a host (ADR-015) write container names through the same allowlist
  helper. `kubectl` and anything else run locally keep using an argument vector.
- The SCP fallback's code (SSH-57) quotes as this rule says and does not probe yet: SSH-168
  adds the probe and its test with `fish`. Until then a server whose login shell is `fish`
  must not be used without SFTP. Its listing script is POSIX `sh` and fails there, so the
  explorer shows nothing to open, but a path typed or picked elsewhere is still sent.
- The command that installs a public key is a fixed script that reads the key from its
  standard input: it follows part 1, and sends the probe first once SSH-168 gives it one.
- AGENTS.md's non-negotiable is read as: locally, an argument vector; over SSH exec, this rule.
  The pull request that accepts this ADR changes that line of AGENTS.md to point here.
- A server whose login shell is not a POSIX shell (`fish`, `tcsh`, a restricted shell) gets
  no files through commands and no other feature that sends a quoted path: the probe refuses
  it before anything of the person's is sent. It is never trusted on what a later command
  answers.

## Revisit if
- People need these features on a server whose login shell is not POSIX: then how each
  such shell quotes is decided in a new ADR, with its own probe and tests.
- An item needs to pass the person's text other than a name or a path.
