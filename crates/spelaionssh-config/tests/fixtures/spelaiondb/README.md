# SpelaionDB's files

`connection-types.toml` files as SpelaionDB's own tests write them
(`crates/spelaion-config/tests/connection_types.rs` of `spelaion-dev/spelaiondb`, commit
`b45fb1a`; `confirm_agent_writes` and `waive_smart_commit` from the same file and
`type_waivers.rs` at `v0.23.0`), one per kind of layer. SpelaionSSH must load every one of them: the file is shared,
and a field it does not use is still SpelaionDB's.

`tunnels/`: network profiles as SpelaionDB's tests write them
(`crates/spelaion-config/tests/config.rs` and `network_profiles.rs`, commit `5ad624b`): one
hop, a hop with a variable, AWS SSM alone and before a hop, and a Kubernetes profile; and
`socks4.toml`, a SOCKS4 proxy with its user id (`config.rs`, tag `v0.23.0`); `vpn.toml`, a program
before a direct route (`before.rs`, commit `73dc4d56`), and `vpn-then-bastion.toml`, one before a
hop, as `spelaion-common` has them. They must all load here; a server refuses the SSM and
Kubernetes ones, and the ones with a program, by name.
