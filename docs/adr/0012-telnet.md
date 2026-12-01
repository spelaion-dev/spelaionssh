# ADR-012: Telnet as a second session kind

- **Status:** Accepted
- **Date:** 2026-12-01
- **Accepted by the owner:** 2026-12-01

## Context
Network equipment and old systems still speak Telnet, often reachable only through an SSH
bastion (ROUTE-6, TERM-9). Telnet has no encryption and no authentication of its own.

## Decision
- Telnet is implemented in the core, over the byte stream a route gives: directly, through a
  proxy, or through SSH hops.
- Options negotiated: echo, suppress go-ahead, window size and terminal type. Anything else is
  refused. Subnegotiation input is bounded.
- The character encoding is a setting of the connection, UTF-8 by default.
- A Telnet session is a session like any other: the same lifecycle, views, input groups and
  log. It has no file explorer, no forwards and no agent access.
- The app stores no Telnet password and types none: the user answers the server's prompt.
- The connection editor states that Telnet is not encrypted.

## Consequences
- Agents cannot use Telnet connections in the first releases.

## Revisit if
Users need automatic login on Telnet equipment; that is a scripted-login feature with its own
handling of secrets.
