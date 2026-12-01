# ADR-006: Routes: ordered hops, one proxy, an external command as escape hatch

- **Status:** Accepted
- **Date:** 2026-12-01
- **Decided by the owner:** 2026-12-01 (an explicit chain, not one followed from jump server
  to jump server)

## Context
Servers sit behind one or more bastions, and bastions sometimes behind a corporate proxy
(ROUTE-1 to ROUTE-6). Two models exist: each connection names "its" jump server and the chain
is followed from one to the next (WinSSHTerm, OpenSSH's `ProxyJump` by alias), or each
connection states its whole chain. The first reuses more and hides the real path, with cycles
to detect; the second is explicit and repeats itself.

## Decision
- A route is: an optional proxy, an ordered list of hops, the target. Any number of hops.
- A hop is a reference to a named network profile or to another SSH connection, so a bastion
  is defined once. A route is written in full where it is used: a hop's own route is not
  followed. Folders give reuse: a folder sets the route its connections inherit (ADR-008).
- Each hop has its own user, authentication and host key. Only `direct-tcpip` is requested
  from a hop, never a shell.
- The proxy, SOCKS5 or HTTP CONNECT, reaches the first hop, or the target when there are no
  hops.
- A hop can be an external command whose standard input and output are the transport
  (`ProxyCommand`): it covers FIDO2 keys, Kerberos and bastions we do not speak to natively.
- Telnet targets use the same routes.
- An error names the hop. "Test connection" reports each hop in order.

## Consequences
- No cycles to detect: a route cannot refer to itself through another.
- Changing a bastion's address is one edit, in its profile.

## Revisit if
Users keep long chains that differ only at the end and folder inheritance does not cover it.
