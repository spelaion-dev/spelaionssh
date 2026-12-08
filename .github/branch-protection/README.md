# Branch protection

ADR-016: `main` and `dev` change only through pull requests whose CI is green, `dev` has a
merge queue, and a pull request that touches a file of `.github/CODEOWNERS` waits for the
owner's approval. These files are that protection, as GitHub's API takes it. Only the owner
turns it on or changes it; an agent prepares the change in a pull request and asks.

| File | What it sets |
|---|---|
| `dev.json` | `dev`: pull requests only, the check "CI passed" green, linear history (rebase merges), no force push, no deletion, and administrators held to the same rules. |
| `main.json` | `main`: the same, without linear history (a release is a merge commit from `dev`). |
| `dev-merge-queue.json` | A ruleset with `dev`'s merge queue: each pull request is tested again on top of the current `dev` and of the ones queued before it, and rebased in only if that run is green. |

**What is on (2026-12-02).** The owner turned on `dev.json` and `main.json` as they are here:
CI is required, and no review is. The code owner's approval for the files of `CODEOWNERS` is
not required while the owner and the agents share one GitHub account (below): requiring it
would only force merges with `--admin`. `CODEOWNERS` still marks those pull requests for the
owner to read.

**The merge queue (2026-12-03).** The owner turned on `dev-merge-queue.json`, also as it is
here. A pull request whose "CI passed" is green is added to the queue with GitHub's
`enqueuePullRequest` mutation (`gh pr merge` does not work here: it asks for auto-merge, which
the repository does not allow):

```bash
gh api graphql -f query='mutation($id:ID!){enqueuePullRequest(input:{pullRequestId:$id}){mergeQueueEntry{state position}}}' -f id=$(gh pr view <n> --json id -q .id)
```

GitHub runs CI again on top of the current `dev` and of the pull requests queued before it, and
rebases it in only if that run is green. Nobody needs to rebase
right before merging any more, and two pull requests that pass apart but break together cannot
both land, which happened once on 2026-12-03 before the queue was on.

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
2. `git push origin dev` from any clone is rejected, an administrator's included.

Close the pull request without merging it. Once the code owner's review is required again
(SSH-115), a pull request that only touches a file under `docs/adr/` shows "Review required"
and `gh pr merge --rebase` refuses it until the owner approves.

## One account for the owner and the agents

Today the agents open pull requests with the owner's own GitHub account, and GitHub never lets
the author of a pull request approve it. So a pull request that touches a file of
`CODEOWNERS` cannot get the code owner's approval as a review. That is why the review is not
required today, and why `enforce_admins` can be `true`: nobody needs `--admin`, and GitHub
refuses any merge whose "CI passed" is not green, from any account. The merge queue's ruleset
lets administrators bypass it; an agent never does (AGENTS.md: never `--admin`).

Requiring the code owner's approval as a real review would need the agents to have their own
GitHub identity with the "write" role, not "admin". The owner decided on 2026-12-02 that they
do not (SSH-115, cancelled), so the review stays off.
