# Routes and authentication

How a session reaches its server, how it logs in, and how the app knows it is talking to the
right server.

## Network profiles

A route is an optional proxy, then any number of SSH hops (jump servers) in order, then the
server; each hop is reached through the one before. A route is kept as a **network profile**, a
file under `tunnels/` that SpelaionDB uses too, and servers name it in their editor's **Route**
tab. A folder can give one to every server below it; a server that must not use it chooses
**None, whatever the folders say**.

**Network profiles…** (in the side panel's header, in a server's **Route** tab, or in the
palette) lists the profiles, each with how many servers go through it. **New profile…** or
**Edit…** opens a profile:

- **Name:** its file under `tunnels/`, without `.toml`; `/` makes folders. A profile that
  exists keeps its name, since servers name it.
- **Before the route opens:** **Run a program first**, for example one that brings your VPN up: its
  **Program**, its **Arguments**, one per line, and its **Time limit (s)** (30 when empty, at most
  600). It has to end well within that time, or nothing is opened and the tab says why. It runs each
  time the route opens, not for a second tab on a route already open, so it has to be safe to run
  twice. At its time limit, or when you cancel, it is stopped with what it started, unless that was
  started separately on purpose. What it leaves running when it ends well goes on, also once you
  close the app, but then gets an error if it still writes to the program's output, and may end
  because of it. What you open through the same profile while it runs waits for that run and shares
  its result. The route's passwords are read after it, so a command that gives one can need the VPN.
  On Linux and macOS it cannot ask for anything in a terminal: a `sudo` that needs a password fails
  at once. Only your own servers can go through such a profile: not a team folder's, and not an
  agent. What it writes is shown in the tab and kept in no log.
- **Proxy:** **Start the route through a proxy**, then its **Type** (**SOCKS5**,
  **SOCKS4** or **HTTP CONNECT**), host, port, and optionally a **Proxy user** and a **Password
  reference**. SOCKS4 has no password, only a **Proxy user ID**, and cannot reach an IPv6
  address. With no hops, the proxy reaches the server directly.
- **Hops:** each **Hop N** with its host, port, user, the methods to log in with, tried in
  order, a private key file and a password reference: every hop logs in on its own. **Add
  hop** adds one at the end. A route needs a program to run first, a proxy or a hop.
- **Command to reach it:** optional, for a hop the app does not reach by itself, as OpenSSH's
  `ProxyCommand`: a program whose input and output are the connection to that hop, `%h` being
  its host and `%p` its port. Not with a proxy. Variables are never replaced in it, and a team
  folder's profile cannot have one: a repository's file never chooses a program to run.
- **Network:** the connect timeout and the keepalives for the whole route. Empty: 15 seconds to
  answer, a keepalive every 15 seconds, given up after 3.

The app writes only the profile's own fields and keeps every line it does not change, because
SpelaionDB reads the file too. **Delete…** removes the file for both products; a profile a
server goes through is not deleted, and its editor lists the servers that use it. The passwords
saved for its hops and its proxy go with it.

A Telnet device can be reached through the same hops and proxies.

### Port knocking

For a host whose firewall opens its SSH port only after knocks on other ports, a server's
**Route** tab lists them: **Add knock**, each port with its **Protocol** (TCP or UDP), and
**Pause after each knock (ms)** (200 when empty, at most 10000). The knocks go to the first
address of the route: the server, or its profile's first hop. A route that starts with a proxy
cannot knock, and such a server is refused.

### Testing a route

**Test connection**, in a server's editor or a profile's, saves the changes first, then runs the
server's [tool that runs before connecting](tools.md#a-tool-that-runs-before-connecting) and the
profile's program, and reaches the proxy, each hop and the server in order. Each line says
**Reached** (a tool or a program, **Ended well**), **Failed:** with the reason, or **Not tried**: if
the tool or the program fails, nothing of the route is tried. **Cancel test** stops it.

While a session connects, its tab says where it is ("Connecting to hop 2 of 3…"). A failure
names the hop that failed, counted from 1, and why: it could not be reached, it did not answer
in time, its key was not accepted, or the login failed, with the methods that were tried.

## Logging in

A server's **Authentication** tab, and each hop of a profile, say how to log in:

- **SSH agent:** the system's OpenSSH agent (its socket, or its named pipe on Windows) or
  Pageant on Windows. **Default (SSH agent)** is what a server that says nothing uses. A
  **Private key file** set with the agent is the only key of the agent to offer, so a server's
  limit of attempts is not spent on other keys.
- **Private key:** a key file in OpenSSH's format or PuTTY's `.ppk`. `~/` is your home folder.
  A **Certificate file** names its OpenSSH certificate when it is not beside the key as
  `<key>-cert.pub`.
- **Password:** **Password reference** says where the password is, never the password:
  `keychain` (this server's entry in the system keychain), `keychain:<name>` (an entry every
  server that names it shares), `prompt` (asked every time), `env:<VAR>`, `op://…`
  (1Password) or `cmd:<command>`. Empty, it is asked. `op://` and `cmd:` run a program, so they
  work only in your personal files, never in a team folder's.
- **Keyboard-interactive:** the server's own questions, one-time codes included, asked in a
  dialog (**The server asks**, **Send answer**).
- **Several, in order…:** the methods to try, in the order you put them.

When a password is asked, **Remember it in the system keychain once the server accepts it**
keeps it there. A password you typed is also kept in memory while a connection it logged in is
up, so the same server's other connections (its files on another port, a second connection)
do not ask again. **Settings → Keys and agents → Lock keys** forgets them.

When you change a server or a network profile in the app, a password saved with `keychain` stays
only with the server it was saved for. Change the host, port or user of a server or a hop, or those
or the type of a proxy, and it is forgotten: the new one asks. A hop that only changes its place in
the route keeps its own, or the app says that it will be asked again. If the keychain does not
forget one that would go to another server, nothing is saved and the app says which; nor is
anything saved when a file above the server does not load, and so whether it is another cannot be
told. One that nothing uses any more and may still be there is named too, for you to delete it in
the keychain. A `keychain:<name>` entry is yours, and stays.

This covers a server or a network profile that you change in the app. It does not cover files
changed outside the app, nor a change of a folder's defaults or of a variable: after one of those,
delete the saved password in the keychain if the server is another.

A value that differs per person in a team folder (a user name, a key's path) is a variable, and
a password the team's servers share is a named secret: see [Teams](teams.md#variables-and-named-secrets).
No password is ever written to a file.

### Passphrases

An encrypted key asks for its passphrase in **Unlock private key**, naming the key file:

- **Keep this key unlocked until SpelaionSSH closes:** every later connection that uses the
  same file opens without asking, until you lock it, the app closes, or the key goes unused
  for longer than **Settings → Keys and agents → Lock an unused key after, in minutes**.
- **Remember it in the system keychain:** kept in the system keychain under the key file's path
  (shared with SpelaionDB), written only once it unlocked the key.
- With neither ticked, the passphrase serves that connection only.

**Lock keys**, in **Settings → Keys and agents**, locks every unlocked key at once; the next
connection that needs one asks again.

### The keys page

**Settings → Keys and agents** (also **Keys and agents** in the palette) lists your key files:
the ones servers name, the default ones (`~/.ssh/id_ed25519`, `id_ecdsa`, `id_rsa`,
`id_mldsa44_ed25519`) and those you added with **Add a key file**. For each, its type and size
(**Ed25519**, **ECDSA P-384**, **RSA 3072**, **ML-DSA-44 + Ed25519**), its public fingerprint, the servers that use it,
whether it is unlocked (**Lock**), whether it is in an agent, and whether its passphrase is in
the keychain (**Forget passphrase**). From there:

- **Load into the agent…** hands the key to the running agent, after a question that says any
  program that can reach the agent can then log in with it.
- **Generate a key…** makes a new key:
  - **Type:** **Ed25519** (the default, and the one to choose unless a server needs another),
    **Post-quantum hybrid** (`ssh-mldsa44-ed25519`: ML-DSA-44 and Ed25519 together), **ECDSA**
    on the P-256, P-384 or P-521 curve, or **RSA** of 2048, 3072 (the default) or 4096 bits.
    Nothing smaller, and no DSA. The hybrid key works with OpenSSH 10.6 or later, Bitvise 9.67
    or later and Go's SSH, not with older OpenSSH, Dropbear, libssh or PuTTY. It logs in from
    its file, or from an agent that holds it: it is never offered to Pageant or KeePassXC, which
    cannot, and it is not saved as PuTTY's `.ppk`.
  - **Comment:** `user@computer` is proposed.
  - **Passphrase**, typed twice; the eye shows what you typed. With both fields empty, the
    dialog warns that anyone with a copy of the file can log in with it, and you must confirm.
  - **Where to write it**, with **Browse…**: `~/.ssh/id_ed25519`, `id_mldsa44_ed25519`,
    `id_ecdsa` or `id_rsa` by type, or the first free `_2`, `_3`….
  - **Files to write:** the private key as OpenSSH (on by default) and as PuTTY's `.ppk`
    (version 3), the public key as OpenSSH's `.pub` (on by default) and as RFC 4716's
    `.rfc4716.pub`.
  - **Advanced settings**, folded: OpenSSH's bcrypt rounds (16), and the `.ppk`'s Argon2id
    memory (8192 KiB), passes (as many as fit in a tenth of a second, as PuTTY chooses) and
    parallelism (1).

  Nothing existing is written over, and every file is read back before the key is shown. The
  key is then shown with its type and size, its SHA-256 and MD5 fingerprints, its randomart and
  its public line, with **Copy public key**, **Save public key as…** (OpenSSH or RFC 4716),
  **Load into the agent…** and **Install on a server…**. Its path can be kept as one of your
  variables, so a team folder's servers that name that variable use it.
- **Load a key…** opens an OpenSSH or PuTTY key file (its passphrase is asked if it has one)
  and shows it the same way, with **Change comment…**, **Change passphrase…**, **Save as
  OpenSSH…** or **Save as PuTTY…**, and **Save public key as…**. A key keeps its format when its
  comment or passphrase changes; a conversion writes a new file and keeps the old one.
- **Copy public key**, **Change passphrase…**, and **Save as OpenSSH…** for a `.ppk` key.
- **Install on a server…** picks an SSH server and, after a question that names the server and
  the account, adds the public key to that account's authorized keys. A guarded server asks a
  second time. A server that already accepts the key is left as it is.
- **Remove from the list** forgets a key you added; the file is not touched.

**Agents** says whether an agent is running and which keys it holds. SpelaionSSH starts and
installs none: start the system's OpenSSH Authentication Agent or Pageant on Windows, or
`ssh-agent` in your session elsewhere, then **Check again**.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/routes-keys-page-dark.png">
  <img src="images/routes-keys-page-light.png" alt="The keys page" width="1280">
</picture>

## Host keys

**A server's key seen for the first time** is shown with its fingerprint in **Trust this
server's key?**, naming the connection, the host, the port and the hop. Compare it with the one
its administrator gives you, then **Trust and connect**. The key goes to the app's own
`known_hosts`, in your personal folder.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/routes-host-key-prompt-dark.png">
  <img src="images/routes-host-key-prompt-light.png" alt="The question for an unknown server's key" width="1280">
</picture>

A new server that has a post-quantum hybrid key (`ssh-mldsa44-ed25519`, which OpenSSH 10.6 and
later make) is confirmed with that key, shown as **post-quantum hybrid**. From then on it is the
only key that proves that server: one that shows only a classical key is blocked, as a changed
key is.
SpelaionDB reads the same file, and hybrid keys in it since its version 0.21.0: an older one
refuses a server pinned this way until you update it.

**A server you already trust by its classical key** keeps it, and nothing is asked before
connecting. If it also has a post-quantum hybrid key and proves it, its session says so above
the terminal, with that key's fingerprint, and **Add the key** adds it beside the old one in the
app's own `known_hosts`. From the next connection on, that server is asked for the new key
alone, and SpelaionDB older than 0.21.0 refuses it. Nothing is added unless you do it, and an
agent's connection never offers it. To go back, remove the key on the known hosts page.

- When a team folder's `known_hosts` decides for the server, the session offers **Copy the
  line** instead, for your team to review and add to its file.
- When your own `~/.ssh/known_hosts` decides, nothing is offered: the app never writes it.

**A server's key that changed is a blocking error.** The session does not connect, nothing is
sent to the server, and its tab says **The key of … has changed**, with the file and line that
hold the stored key. There is no button that accepts the new key. Check the new key with the
server's administrator; only then remove that line yourself and open the session again. **Open
known hosts…** in that error opens the known hosts page searching for the host. A key marked as
revoked is refused the same way.

The app reads your own `~/.ssh/known_hosts` and never writes it. A team folder's reviewed
`known_hosts` is checked before your own, so a newcomer's first connection is already verified,
and a key that differs from it blocks ([Teams](teams.md#host-keys)).

### The known hosts page

**Settings → Known hosts** (also **Known hosts** in the palette) shows what the app trusts
about servers. Only the app's own file changes here, and nothing connects while you change it.

- **Keys accepted in the app:** each key you trusted. **Remove…** shows the line that goes and
  asks first. Removing a key is the only way to reach a server whose key really changed: the
  next connection asks for its key as a first-time one, with its fingerprint.
- **Trusted certificate authorities:** a server whose host certificate one of these signed for
  its hosts is verified with no first-time question. **Add authority…** takes the hosts it
  speaks for (names, `*.example.com`, `[host]:2222`) and its public key, as OpenSSH writes it.
- **Revoked keys:** never accepted for their hosts, whatever another line says.
- **Your known_hosts** and **A team folder's known_hosts**, read only.

A search field finds hosts, key types and fingerprints.

## Legacy algorithms

Old equipment may speak only key exchanges and ciphers that current servers have dropped.
**Legacy algorithms**, in a server's **Route** tab, also offers them (SHA-1 key exchanges,
CBC ciphers, 3DES) after the modern ones, for that server alone and never for its profile's
hops. **It weakens the connection**, and the editor says so: someone on its path who can break
those algorithms could read or change it. Turn it on only for equipment that speaks nothing
newer.

Turning it off does not cut what is already open; whatever you open next on that server connects
again, without them.

A session that ends up using one names it above its terminal for as long as it lasts. A server
that has nothing in common with the app is refused with what it offered. Quick connect has the
same switch for one session ([Connections](connections.md#quick-connect)). In a team folder,
turning it on is marked in the review as a change that weakens the connection.

## The key exchange padlock

The app offers every post-quantum key exchange it can speak before any classical one. Beside a
connected session's status, a padlock says what the route agreed:

- closed and green: every hop's key exchange is post-quantum;
- closed and amber, with an exclamation mark: one hop's is not (an older server, network
  equipment);
- open and red: the session uses a legacy algorithm.

Pointing at it says what the colour means, then, for each hop, its key exchange, the host key
the server proved itself with and how you logged in, each post-quantum or not:

- a host key or a key of yours is post-quantum when it is a hybrid key (`ssh-mldsa44-ed25519`);
- a certificate is post-quantum only when the authority that signed it has a hybrid key too,
  and a host key is not post-quantum while a classical certificate authority is trusted for
  that host, since that authority could vouch for any key;
- a password, or the server's questions, has no key of yours, and says so.

Only when every part of every hop is post-quantum does it add that the session is post-quantum
throughout; a password counts neither for nor against. The colour is the key exchanges' alone,
and the tab's tooltip and the connection log name them too. It never blocks anything, and it
never means a connection is safe against a quantum computer.

## The connection log

A tab's menu has **Connection log**: what each hop of the route negotiated, which ways of
logging in were tried, and why the session stopped. It holds no password or answer. **Save to a
file** writes exactly those lines to a new file in your personal folder's `ssh/logs/`, and says
where. A missed keepalive is not in it: the SSH
library does not report them.
