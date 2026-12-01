//! A chain of hops to a target (proxies, per-hop authentication, `known_hosts`) that yields an
//! authenticated SSH connection to the target, or a byte stream to it for Telnet; independent
//! of the rest of SpelaionSSH, so another product can use it (ADR-003).
