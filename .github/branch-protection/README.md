# Branch protection

ADR-016: `main` and `dev` change only through pull requests whose CI is green, `dev` has a
merge queue, and a pull request that touches a file of `.github/CODEOWNERS` waits for the
owner's approval. These files are that protection, as GitHub's API takes it. Only the owner
turns it on or changes it; an agent prepares the change in a pull request and asks.

| File | What it sets |
|---|---|
| `dev.json` | `dev`: pull requests only, the check "CI passed" green, the code owner's approval for the files of `CODEOWNERS`, linear history (rebase merges), no force push, no deletion. |
| `main.json` | `main`: the same, without linear history (a release is a merge commit from `dev`). |
| `dev-merge-queue.json` | A ruleset with `dev`'s merge queue: each pull request is tested again on top of the current `dev` and of the ones queued before it, and rebased in only if that run is green. |

The only required check is "CI passed", the last job of `.github/workflows/ci.yml`: it passes
only when every other job of that file passed, and fails when a job is missing from its
`needs`. Adding a job to CI never needs a change here. `app_id` 15368 is GitHub Actions, so
only a check reported by Actions counts, not a status anyone with a token could post.

## Turning it on

From the repository's root, with `gh` logged in as an administrator of the repository. Best
after the pull request that adds `CODEOWNERS` is merged into `dev`, since GitHub reads that
file from the base branch.

```bash
gh api -X PUT repos/spelaion-dev/spelaionssh/branches/dev/protection --input .github/branch-protection/dev.json
```

```bash
gh api -X PUT repos/spelaion-dev/spelaionssh/branches/main/protection --input .github/branch-protection/main.json
```

```bash
gh api -X POST repos/spelaion-dev/spelaionssh/rulesets --input .github/branch-protection/dev-merge-queue.json
```

The first two can be run again to apply a change. The ruleset is created once; to change it,
find its id with `gh api repos/spelaion-dev/spelaionssh/rulesets` and use
`gh api -X PUT repos/spelaion-dev/spelaionssh/rulesets/<id> --input …`.

To read what is on:

```bash
gh api repos/spelaion-dev/spelaionssh/branches/dev/protection
```

```bash
gh api repos/spelaion-dev/spelaionssh/rulesets
```

## Checking that it works

1. A pull request against `dev` with a failing test: "CI passed" fails, and
   `gh pr merge --rebase` refuses it ("the base branch policy prohibits the merge").
2. A pull request against `dev` that only touches a file under `docs/adr/`: CI is green, the
   pull request shows "Review required" from the code owner, and `gh pr merge --rebase`
   refuses it.
3. `git push origin dev` from any clone is rejected.

Close both pull requests without merging them.

## One account for the owner and the agents

Today the agents open pull requests with the owner's own GitHub account, and GitHub never lets
the author of a pull request approve it. So a pull request that touches a file of
`CODEOWNERS` cannot get the code owner's approval as a review: **the owner approves it by
merging it with administrator rights** (`gh pr merge --admin`, or "Merge without waiting for
requirements to be met" on the page). That is why `enforce_admins` is `false`, and the merge
queue's ruleset lets administrators bypass it.

The same account can therefore merge anything with `--admin`. What stops an agent is the rule
in `AGENTS.md`: an agent never merges with `--admin` or bypasses a rule. Without `--admin`,
GitHub refuses the merge while a required check fails or the code owner's approval is
missing. To make the approval a real review, and `enforce_admins` `true`, the agents need
their own GitHub identity with the "write" role, not "admin".
