# ADR-021: When a server refuses one more session, ask before a second connection

- **Status:** Accepted
- **Date:** 2026-12-02
- **Decided by the owner:** 2026-12-02, in chat with the coordinator, approving its
  recommendation ("Me parece bien todo lo que recomiendas"): when a server refuses one more
  session channel, the app asks the person before it opens a second connection of the same
  route. How many transfers run at once, and what a waiting transfer does, are this ADR's own
  proposal under that direction, accepted when its pull request was approved (ADR-016).
- **Amends:** ADR-003 (one connection carries every use, up to the server's limit), ADR-010
  (how many transfers run at once per connection)
- **Builds on:** ADR-007 (everything that needs a person goes through `Interaction`), ADR-011
  (the MCP server never prompts)
- **Extended by:** ADR-041 (a session the app holds to show a server's figures is given back
  before the person is asked)

## Context
ADR-003 makes one SSH connection carry every use of a server: shells, the explorer's SFTP,
each transfer's SFTP, commands, forwards. Phase 0 (ADR-003's and ADR-010's evidence) found the
ceiling: **OpenSSH counts the shells, SFTP channels and commands of one connection against
`MaxSessions`**, 10 by default and 1 on some servers. The eleventh was refused as
`ChannelOpenFailure(ConnectFailed)`, the connection stayed usable, and `direct-tcpip` channels
are not counted. The explorer and each transfer want their own SFTP channel (on a busy one, a
listing waits behind the reads), so transfers use those slots quickly.

The transport tells this refusal apart (SSH-14): `TransportError::SessionRefused`, with the
connection still up. What is left is what the core does then. Opening a second connection
means authenticating again: it may ask for a passphrase, a password or a code, and a server's
audit sees a second login. The project's rules say nothing reconnects on its own and agents
get nothing by default.

## Decision
- **One connection first.** Every session channel of a server is opened on its connection
  until the server refuses one. Forwards (`direct-tcpip`) are not counted and never lead here.
- **A refusal is not a failure of the connection,** and nothing reconnects. The core records
  the limit it learned: how many session channels that connection had open when the server
  refused. The limit belongs to that connection and is not written anywhere.
- **The person is asked, through `Interaction`** (ADR-007), in the window that asked, when
  something they started needs a session the connection cannot give: a terminal, the
  explorer, a command they run. The question names the server, says it allows that many
  sessions on one connection and what holds them (terminals, the explorer, transfers), and
  says that a second connection logs in again and may ask for a passphrase, a password or a
  code. The answers are "Open a second connection" and "Cancel". With yes, the core opens a
  second connection of the same route: every hop again, every host key checked again
  (ADR-007), and the channel opens there. With cancel, the action fails with the refusal's
  message. The answer counts for that one request: nothing is remembered.
- **A route's connections share the work.** A later channel to that server goes to the first
  of its connections with a free slot. A connection opened this way closes when its last
  channel closes. Nothing keeps it open, and nothing reopens it. Each has its own
  `ConnectionState`, so one going down does not take the other with it. A session's details
  say which connection of its route it is on.
- **At most two transfers run at once per connection.** This is the fixed number ADR-010
  leaves open, and the reasons come from phase 0:
  - one SFTP channel already reached the link's limit (106 to 119 MiB/s on one machine), and
    two downloads on one channel were no faster than one;
  - a second transfer helps when the first is waiting (small files, a slow server);
  - under OpenSSH's default of 10, a terminal, the explorer and two transfers hold four
    sessions and leave room for more terminals.

  The number never goes above the limit learned for the connection. Where the server allows
  one session, the terminal holds it, and transfers wait.
- **A transfer with no free session waits.** It stays `queued`, and the transfers panel says
  why: waiting for a free session on the server, and how many are in use. It starts when a
  session channel of that route closes, in queue order. It never opens a connection by
  itself, and waiting never fails it. The panel offers "Use a second connection": the
  person's own choice, with the same consequences as the question above. A transfer refused
  as it starts (the limit was learned only then) goes back to the head of the queue, and it
  is not failed.
- **What the app does on its own never asks.** Examples: listing a host's containers,
  following the shell's folder, a check. It reports that the server allows no more sessions
  on this connection, and tries again only when the person acts.
- **Agents get nothing by default.** The MCP server's interaction is `NonInteractive`, which
  answers this question no. An agent's call that finds the connection full is refused at
  once, and the message says:
  - the server's limit;
  - that the agent's other calls hold the sessions;
  - that the agent can call again when one of them ends.

  `spelaionssh mcp` never opens a second connection and never waits for a slot: a queue of
  an agent's calls would hold sessions the person needs. The refusal is audited like every
  call (ADR-011). The command line behaves the same.
- **What the transport offers for this:**
  - `SessionRefused` says how many session channels the connection had open.
  - `Connection::sessions_open()` counts them.
  - `Interaction` gains `confirm_another_connection`. Its default answers no, so the MCP
    server, the command line and any interaction that does not override it refuse, and a
    wrapper forwards it as it forwards the passphrase methods.

  The transport never opens a second connection: the core decides, after asking.

## Alternatives
- **Open a second connection silently:** the simplest for the person, but it logs in again
  without their knowledge. That may prompt in the middle of something else, or count failed
  attempts against an account. It breaks "nothing reconnects on its own", and it hides a
  second login from a server's audit.
- **Only report the limit:** the person would have to close a terminal to open the explorer.
- **A per-server setting for the limit:** a new field in the schema (ADR-017). The limit
  learned from the refusal is enough for now.
- **More transfers at once:** phase 0 found no throughput to gain on one connection, and each
  one holds a session the person may need.

## Consequences
- On a server that allows one session, the second terminal or the explorer always asks.
  Transfers there wait, or use a second connection the person chose.
- A server sees a second login only when the person said yes, and the session's details show
  it.
- An agent working on a full connection gets refusals it must handle, not a slower answer.

## Revisit if
- Measurements over a real network show that more than two transfers on one connection carry
  more.
- People find the question repetitive on servers that allow one session. Then a remembered
  answer per server, written in its file, is a new ADR.
