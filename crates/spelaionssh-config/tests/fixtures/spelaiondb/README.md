# SpelaionDB's files

`connection-types.toml` files as SpelaionDB's own tests write them
(`crates/spelaion-config/tests/connection_types.rs` of `spelaion-dev/spelaiondb`, commit
`b45fb1a`), one per kind of layer. SpelaionSSH must load every one of them: the file is shared,
and a field it does not use is still SpelaionDB's.
