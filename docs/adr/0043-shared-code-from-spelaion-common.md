# ADR-043: The SSH transport and the shared files' code come from `spelaion-common`, by tag, after 0.11.0

- **Status:** Accepted
- **Date:** 2026-12-23
- **Accepted by the owner:** 2026-12-23, through the coordinator ("Acepto los dos", for this ADR
  and ADR-044: the five answers below, as recommended)
- **Supersedes, in part:** ADR-003 (that the transport is a crate of this repository). SSH in
  process with `russh`, one connection per server and everything else of ADR-003 stay.
- **Builds on:** ADR-001 of SpelaionAPI
  ([`docs/adr/0001-shared-code.md`](https://github.com/spelaion-dev/spelaionapi/blob/dev/docs/adr/0001-shared-code.md):
  what the three products share, and why), ADR-016 (what waits for the owner), ADR-017 (the files
  shared with SpelaionDB) and ADR-042 (the names of a team folder's keychain entries)

## Context
Three products need the same two things: a way through proxies and SSH hops, and the files a team
shares in `.spelaion/`. The copies have already come apart: a team bastion's password had one name
in SpelaionDB and another here (ADR-042), and a file with SpelaionDB's newer settings did not load
here.
`spelaion-dev/spelaion-common` now holds one copy of each, `spelaion-transport` and
`spelaion-files`, and has its first version, `v0.1.0`.

Both came from this repository, at commit `a854f14c` of 2026-12-22. **They have been apart for one
day, and this repository is ahead.** What follows was read and run on 2026-12-23, with `dev` here at
`171b4839` and `v0.1.0` there (commit `7a27398a`, whose files are those of its `dev`).

### What `v0.1.0` does not have
29 commits here have touched the code that was copied, or files beside it. 17 are only this
product's (imports, settings, agents, servers). The other 12:

| Commit here | What it does | In `v0.1.0` |
|---|---|---|
| `c2431861` | Reads SpelaionDB's newer fields in `connection-types.toml` | Yes, written there apart |
| `e914f66c` | Cleans up after a key change that fails; tells apart two remote forwards on one port; keeps values out of file errors | Yes. The forwards were solved twice, with the same rule and different code |
| `55c933a8` | Lets other crates replace a file atomically | Yes |
| `a5d3f9d3` | Words of a skipped test | Nothing to bring |
| `ae6011ae` | Confirms and pins a new host by its post-quantum hybrid key | **No** |
| `45eecd8d` | Offers the hybrid key a known host proves it has | **No** |
| `b8ad186d` | Says when a server does not answer a new session, and closes one confirmed late | **No** |
| `a4e66e1d` | The same for a terminal, SFTP and remote forwards | **No** |
| `7cd5c72a` | The same for the app's own commands | **No** |
| `a8b2fb3e` | Says how SFTP's program ended, so that SCP is used where it is missing | **No** |
| `45dbf8c1` | SOCKS4 in a network profile | The profile, yes. **Not** the proxy's refusal of an IPv6 address or a name too long before sending anything |
| `bc87d0e7` | A team folder's keychain names (ADR-042) | The new names, yes. **Not** all the old ones, below |

Four of the six transport commits it lacks whole came after the tag. **Moving today does not
compile:** with the tag in place of the crate, `spelaionssh-core` fails with 12 errors, all of them
types and methods of `45eecd8d` and `a8b2fb3e`; the calls of `7cd5c72a` would come next. Taking
those calls out would lose the six changes, and none has been in a release yet.

### Whether the interfaces fit
**The transport's fits**, once it has those commits: it is the same code. Nothing of ours calls what
the copy changed.

**The shared files' was rewritten to know no product**, so it fits less. The first five were run
against `v0.1.0`; the others were read.

| `spelaion-files` | What this product needs |
|---|---|
| `older_name` gives one old name, and only for `repo:` | Up to two, and `ssh-repo:` as well. On Windows it does not give the name that 0.10.0 and earlier wrote (`repo:C:\…`): those passwords would be asked again, against ADR-042 |
| `read_or_move`, when the keychain keeps something else than it was given, leaves it under the new name, and the next read returns it | What was kept is deleted, as `entries.rs` does here |
| `FolderRoot::of` needs the folder on disk | An entry is named from the path in our own files, without looking at the disk |
| `kubernetes.resource` must be `svc/…`, `pod/…` or `deployment/…` | The same is fine: SpelaionDB already refuses the rest |
| In a trust snapshot, a password reference that is not one is not copied | It is copied today. A folder that has one is reviewed once more; such a server cannot connect anyway |
| One crate both reads files and reads the keychain and runs `op` | `spelaionssh-config` must not be able to read a secret: that is why `spelaionssh check` runs anywhere (`docs/contracts.md`) |
| A `Secret` of its own, the same file as the transport's | One type. Two mean copying each password from one to the other in the core |
| `op` and `cmd:` stop after 30 seconds | They wait for ever today |

What a product decides stays here and fits: how layers add up, the environment types' own
snapshot, the file of trust, and an empty value in `[vars]` counting as missing.

### What `cargo deny` checks, and what it does not
Run with cargo-deny 0.20.2, the version both repositories' CI runs, in a throwaway copy:

| What a pull request writes | `cargo deny` with the exception below |
|---|---|
| `tag = "v0.1.0"` | Passes; the whole workspace passes the four checks, licenses and advisories too |
| `branch = "dev"`, or nothing | Error |
| Another repository | Error |
| `rev = "…"` | **Passes**, even for a commit of a pull request that was closed without merging |
| The same tag, with another commit in `Cargo.lock` | **Passes**, and `cargo fetch --locked` takes that commit |

The README of `spelaion-common` says the first four. The last one is new: `deny.toml` alone does not
prove that the code is the tag's.

## The options

| | What it costs |
|---|---|
| **A. Keep the copy here.** | Nothing now. Each fix is taken by hand to two other places, and the table above is one day of it. |
| **B. A submodule.** | Every clone and each agent's worktree needs one more step. The crates become paths, so `Cargo.lock` and `cargo deny` no longer say where they come from or which version. |
| **C. A subtree:** their repository copied into a folder here. | A fix can be made here at once, which is also what is wrong: it is a copy that can be edited, and it comes apart like the one there is. |
| **D. A version, by tag.** | A change takes two pull requests, and a security fix is public a little earlier (below). |
| **E. Only the transport, by tag.** | The easy half. The files are what had already come apart. |

## Decision
**D, after 0.11.0 is released, in two steps: the transport (SSH-310), then the files (SSH-311).**

### 1. How a version is taken
Both crates, one tag, in the root `Cargo.toml` only:

```toml
spelaion-transport = { git = "https://github.com/spelaion-dev/spelaion-common", tag = "vX.Y.Z" }
```

**The exception in `deny.toml`**, written by SSH-310 and not before:

```toml
[sources]
unknown-registry = "deny"
unknown-git = "deny"
# The code the three Spelaion products share (ADR-043), by version tag only.
required-git-spec = "tag"
allow-git = ["https://github.com/spelaion-dev/spelaion-common"]
```

**And one more check in CI's `deny` job**, for the two cases that pass above. It fails unless every
entry of `spelaion-common` in `Cargo.lock` names one same tag, its commit is the one that tag names
in the repository, that commit is on its `main`, and no `[patch]` replaces it. Git and GitHub's
public API answer all of it: asked about the closed pull request's commit, they tell it apart.

### 2. Who approves a new version
- **The first one waits for the owner**: it changes `deny.toml` and CI.
- **Later ones are ordinary pull requests** that say what changed between the two tags. In
  `spelaion-common` a security file already needs an owner who is not its author, and GitHub
  enforces it for administrators too: every pull request that touched one so far had the other
  owner's approval.
- **Only if the whole transport is on that list.** `route.rs`, where each hop's host key check is
  called, and `connection.rs` are not. Pull request 6 changed both and nobody approved it. All of
  `crates/spelaion-transport/src/` goes on it before SSH-310.

### 3. What `spelaion-common` needs first
**For SSH-310**, a version (called `v0.2.0` here; its number is theirs) with:
1. the six commits marked **No**, and the proxy's half of `45dbf8c1`, each with its tests
   (`gained_host_keys.rs`, `unanswered.rs`, and the changes to the others);
2. its own remote forwards (`forwards.rs`), with the time limits of `a4e66e1d` on top. It is the
   only place where the two sides changed the same code;
3. the whole transport in its `CODEOWNERS`.

`ae6011ae` changes what every product that uses the crate pins for a new host, so SpelaionAPI and
SpelaionDB have to want it too.

**For SSH-311**, that version or a later one, with:
1. several old names for an entry, and the check that only one folder can have written a name,
   for any kind of name. The names SpelaionSSH used stay here;
2. what a keychain kept wrongly, deleted;
3. a folder's root made from a path already known, without the disk;
4. the keychain and the programs behind a feature that `spelaionssh-config` does not turn on. CI
   builds that crate alone, so that the promise about `check` is still kept by the compiler;
5. if it can be, one `Secret` for both crates.

### 4. Until the move
- `spelaion-common` is where shared code changes. What 0.11.0 needs in the transport or the shared
  modules is changed here too, and its pull request links the one there. Nothing else goes into them.
- SSH-310 starts by comparing the crate here with the version's, and removes it only when every
  difference is in this list or is a comment.

### 5. A security fix
A public tag cannot point at private code, so **a product with no copy cannot have the fix before it
is public**. `spelaion-common` asks today that it be merged in every product first; that holds only
while there are copies. What is done instead:
1. A report goes to a private advisory of the repository that has the code. One that arrives here
   about shared code is opened there.
2. The fix is written in that advisory's private fork. GitHub runs no CI there, and does not apply
   the branch's protection when it is merged
   ([its documentation](https://docs.github.com/en/code-security/security-advisories/working-with-repository-security-advisories/collaborating-in-a-temporary-private-fork-to-resolve-a-repository-security-vulnerability)).
   So the other owner approves it in the advisory, and its author runs by hand its whole suite, and
   this one's with a local `[patch]` that is never committed. Each product has its pull request
   ready before anything is merged.
3. In one go: merge and tag there, take the version here, release.
4. The commit's subject says what changes, not how it was attacked. The advisory is published once
   the products are released.

**What it costs.** A fix is already public here while a release is built: about 75 minutes, by the
last runs. Taking the version first adds 25 to 45: about two hours in all, and only if everything
was ready before.

An advisory in a dependency of the transport needs none of this: `Cargo.lock` is ours, so
`cargo update` here fixes it unless the code has to change.

### 6. Tests, servers, licenses and advisories
- **The transport's own tests go with it.** There are 277 here and 248 there; the version has to
  have them all. CI there runs them against its servers and fails if one is skipped.
- **The core's tests stay and are what tests a new version here**, against `testing/docker`. They
  also cover that this product builds with its own `Cargo.lock`: `dbus-secret-service` and
  `toml_edit` already differ between the two.
- **The files' tests:** those through `Config` stay, SpelaionDB's sample files with them. Those of
  the copied modules go.
- **`testing/docker` and `testing/support` stay here**, whole: the core needs their servers, and the
  containers and Kubernetes are only here. Both repositories' use the same ports by default, so they
  do not run at once on one machine without `scripts/testenv.ps1`.
- **The PuTTY test keys move to `testing/docker`.** They are in the folder that goes, and
  `compose.yaml`, `gen-keys.sh`, `testenv.ps1` and the core's `install_key.rs` read them there.
- **`cargo deny` goes on covering everything that ships**, the two crates and what they bring
  included. It needs no new license or advisory exception.

## When
**After 0.11.0.** Everything found points there:
- it does not compile today, and what is missing has to be reviewed in another repository, by
  another person;
- 0.11.0 is the first release with those six changes, which are about host keys and lost answers.
  They were tested here as they are;
- it changes nothing that anyone sees, so 0.11.0 loses nothing without it.

What speaks for doing it sooner is that each week adds to the list: four commits in the first day.
So **the code is taken to `spelaion-common` now**, while 0.11.0 is finished, and the move is the
first thing after it.

## What changes in other documents
With this acceptance, done: ADR-003 and its row in the index say what this supersedes.

With SSH-310 and SSH-311:
- **`docs/contracts.md`:** the two crates are drawn outside this repository, with where their
  version is written. "Transport → core" keeps what the core asks of the transport, and points to
  their documents for the rest. "Changing a contract" says that a change there comes first, then its
  version. "Never a secret's value" says which feature is off.
- **`.github/CODEOWNERS`:** the three lines of `crates/spelaion-transport` go. The patterns by name
  stay, for what is left here. `references.rs`, `old_entries.rs` and the core's `entries.rs`, which
  decide which password is read and are on no line today, are added.
- **`docs/architecture.md`, `AGENTS.md`, `docs/agent-map/`, `docs/security-review.md` and
  `SECURITY.md`:** where the code is, how to try a change of it here, and where to report.

## Consequences
- One copy of the code where a mistake costs a password, tested in one place.
- A change to the transport needs two pull requests and a version, and the second waits for the
  first. This product, whose transport changes most, notices it most.
- Another owner approves changes this product needs. If neither can wait, there is no way round it
  here, on purpose.
- With the files, a password program that takes over 30 seconds fails, where it used to wait.

## Not verified
- SpelaionDB's repository was not read again: what it does is taken from `docs/files.md` there and
  from ADR-042.
- That the core's tests pass with the version to come. It does not exist yet; SSH-310 finds out.
- The two hours of point 5 are the sum of the last runs, not a rehearsal.

## Alternatives considered
- **By commit (`rev`) instead of tag:** as exact, but it says nothing of which version it is, and a
  commit nobody approved looks the same.
- **Publishing on crates.io:** SpelaionAPI's ADR-001 rejected it until someone outside wants them.
- **Moving before 0.11.0 without the six changes:** it would take out of the release what was built
  for it.
- **The owner approves every new version here as well:** see the second question below.

## Revisit if
- Most changes to `spelaion-common` turn out to serve only this product: then its transport belongs
  here.
- A security fix has to wait for the other repository. A copy here for that case is a new ADR.
- Cargo or `cargo deny` can prove by itself that a locked commit is its tag's: the check in CI goes.

## What the owner decides
Decided on 2026-12-23: all five, as recommended.

1. Take the transport and the shared files from `spelaion-common`, by tag, with the exception in
   `deny.toml` shown above? **Yes** (recommended) / only the transport / keep the copy.
2. Who approves later versions? **An ordinary pull request, with the new check, once all the
   transport needs approval there** (recommended) / the owner, every time.
3. When? **After 0.11.0, taking the missing code there now** (recommended) / before 0.11.0.
4. Accept that a security fix in shared code is public for about two hours before the fixed
   installers, against about 75 minutes today? **Yes** (recommended) / keep the copy for that reason.
5. Accept SpelaionDB's limit of 30 seconds for a program that gives a password? **Yes**
   (recommended) / ask `spelaion-common` to let each product choose.

## Items that follow
- A new one, first: take to `spelaion-common` what point 3 lists, and make its version.
- SSH-310, the transport ("Needs" that version and the release of 0.11.0).
- SSH-311, the shared files, after SSH-310.
