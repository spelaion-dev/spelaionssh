# ADR-023: Personal connections move between machines in a passphrase-encrypted file

- **Status:** Accepted
- **Date:** 2026-12-03
- **Accepted by the owner:** 2026-12-03, in chat, after the review that made the import
  check a server with the folder files that will be above it
- **Builds on:** ADR-008 (an export encrypted with a passphrase moves personal connections and
  their secrets; team folders move with their repository), ADR-014 (a team folder's trust),
  ADR-017 (the personal folder's files and keychain entries)
- **Follows:** SpelaionDB's ADR-088, with the same algorithms, parameters and checks, for
  SpelaionSSH's own files

## Context
Moving to a new computer means adding every personal server again and typing every password
again (SEC-3). A team folder already moves with its repository. Personal servers live in the
personal folder (`servers/`, with their `_folder.toml`, and `tunnels/`), and their passwords
in the system keychain, which no other machine reads. The file that carries them holds
passwords: it is encrypted with something the person chooses and remembers, a changed file is
refused rather than read, and the passwords end up in the new machine's keychain, never in a
plain file. ADR-008 keeps secrets in the keychain; this file is not a place to keep them: it is
made on request, moved by the person, and read only by an import that puts each secret back
into the keychain.

## Decision
1. **What it carries.** The person's chosen personal servers (all by default), every personal
   `_folder.toml` above them, and every personal network profile they name; each as its text on
   disk with its id, folder or name. With them, the value of every keychain entry those files
   name: a server's own entry (`ssh~/<id>/password`), a named `keychain:<name>`, a profile's
   hop and proxy entries. A `prompt`, `env:`, `op://` or `cmd:` reference is carried as written,
   with no value. An entry that does not exist is left out, and asked on the new machine.
   Never in it: a team folder's anything, `known_hosts` (the new machine asks each server's
   key, and a changed key still blocks), the trust file, `user.toml`, settings, the audit, keys.
2. **The format** (`.spelaion-ssh`), binary: 8 bytes of magic `SPSSHCON`; 1 byte of version,
   `1`; Argon2id memory in KiB, iterations and lanes, each 4 bytes little-endian; a 16-byte
   random salt; a 12-byte random nonce; then the AES-256-GCM ciphertext with its 16-byte tag.
   Every byte before the ciphertext is the cipher's associated data: changing one fails
   authentication as a change to the ciphertext does. The plaintext is one UTF-8 JSON document
   (`version`, `app_version`, `exported_at`, `servers`, `folders`, `profiles`, each with its
   text and its secrets by role). A file over 32 MiB is refused before any work.
3. **Argon2id** (version 0x13), 64 MiB, 3 iterations, 4 lanes (RFC 9106's second recommended
   setting), a new 16-byte salt from the system's random source for every export, a 32-byte
   key. The parameters are in the header so a later version can raise them; an import accepts
   memory from 19 MiB to 1 GiB, 1 to 10 iterations and 1 to 16 lanes, and refuses anything else
   as a file it cannot read. The export asks for the passphrase twice and refuses one shorter
   than 12 characters; the import takes any length.
4. **AES-256-GCM**, a 12-byte random nonce, one message per key (a new salt per file).
5. **The crates:** `argon2` 0.6 and `aes-gcm` 0.11 (RustCrypto, `MIT OR Apache-2.0`), already in
   `Cargo.lock` through russh, kept at the versions it brings; `getrandom` 0.4 for the salt and
   nonce; `zeroize` for the key, the passphrase and the plaintext.
6. **A wrong passphrase and a changed file fail the same way**: "the passphrase is wrong, or the
   file was changed after it was exported". A bad magic, an unknown version, parameters out of
   bounds, a truncated file or a plaintext that is not the document read "this is not a
   SpelaionSSH connections file, or a newer version made it". Nothing is written in either
   case. No error, log or report holds the passphrase, a secret or the decrypted text.
7. **The import checks everything before it writes anything.** Every file goes through the
   same loading as a file on disk, and every id, folder and name through the same rules. An
   import never brings anything that runs a program or reads a secret from elsewhere: a server
   or profile whose password is `cmd:`, `op://` or `env:`, a profile hop with a `command`, or a
   `${env:…}` variable is listed as not imported, with why. A `keychain:<name>` is imported only
   when the file carries its value and this machine keeps no other secret under that name; an
   item's own entry the file carries no value for is cleared, so an old password is never sent
   to a host the file chose. An existing server, folder file or profile with the same id is
   skipped unless the person chooses to replace it.

   **A server is checked as it will be used**, not as its text alone: with the folder files
   that will be above it once the import is done, which are the file's where the import writes
   them and this machine's everywhere else (a folder file kept instead of replaced, or a
   directory the file brings nothing for). So a default of this machine never gives a server
   the file chose a named secret, a password from a program or the environment, or a
   `${env:…}` value: such a server is not imported. A server below a folder file that is
   refused, or that could not be written, is not imported either.

   **The preview shows where each server connects** (its host, as written) **and says when it
   forwards the person's SSH agent**, its own setting or a folder file's: that host could use
   the person's keys while connected, and it is a host the file chose. It is said, not
   refused: forwarding the agent to one's own bastion is an ordinary thing to move.
8. **Secrets go to the keychain, never to a file.** Each item is written whole or not at all:
   its secrets first (written and read back), then its file atomically; when a step fails, the
   entries it changed get their old values back and its file is not written. The report names
   each item and how it went.
9. **Only the person, only in the app.** Export and import are actions of the desktop app. The
   MCP server has no tool for either; agents never see the file, its passphrase or its contents.
   The app keeps no copy of the file and never remembers the passphrase.
10. **Where the code lives:** sealing and opening the format, and gathering and writing the
    items with the keychain, in the core (`spelaionssh_core::transfer`), since the
    configuration never holds a secret's value; the configuration gives the personal files'
    texts and loads and writes them. Any change there has tests that try to get around it: a
    round trip, a wrong passphrase, every header byte and the ciphertext changed, a truncated
    file, parameters out of bounds, an item that runs a program, a named secret already kept,
    a keychain failure halfway through an item, and a server that would take a secret, a
    program or a variable from a folder file this machine keeps.

## Consequences
- A new machine gets its personal servers, folders, profiles and passwords from one file and
  one passphrase; the first connection to each server asks its key again.
- Anyone with the file and its passphrase has those passwords: the export says so, and that
  the file should be deleted once imported.
- Servers that run a program for their password, or reach a hop by a command, are added again
  by hand on the new machine. That is deliberate.
- A file made by SpelaionDB is not read here, nor one of ours there: the two products' files
  carry different things (its connections, our servers).

## Revisit if
People ask to keep machines in sync rather than move once; or Argon2id's setting is too slow on
their machines (the header lets a later version change it, and older files keep reading).
