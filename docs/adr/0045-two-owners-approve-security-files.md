# ADR-045: Security files and decisions wait for the owner who is not their author

- **Status:** Accepted
- **Date:** 2026-12-23
- **Decided by the owner:** 2026-12-23 (in every product, a pull request that touches a file of
  `CODEOWNERS` waits for the other owner)
- **Supersedes, in part:** ADR-016 (who approves a pull request that touches a file of
  `.github/CODEOWNERS`, and who accepts an ADR). The rest of ADR-016 stands.

## Context
ADR-016 made those pull requests wait for "the owner", when there was one. The owner and the
agents share one GitHub account, and GitHub never lets an author approve their own pull request.
So the approval could not be given as a review, `dev`'s protection did not require it, and the
rule depended on each agent remembering it.

There is a second owner now, `@frglez`, with a role that can approve. ADR-016 named this case
under "Revisit if": "then approvals of security files are by the other owner". SpelaionDB,
SpelaionAPI and spelaion-common already work this way.

## Decision
- **Every pattern of `.github/CODEOWNERS` names both owners**, `@petilolz` and `@frglez`. A new
  pattern does too.
- **A pull request that touches one of those files waits for the approval of an owner who is not
  its author.** One approval is enough, given as a review on GitHub. A pull request an agent
  opens counts as the owner's whose account it used.
- **An ADR is accepted the same way:** `docs/adr/` is in the list.
- **GitHub enforces it on `dev`:** `require_code_owner_reviews` is on in its branch protection.
  The rest of the protection does not change: no approval is required for any other pull request,
  administrators are held to the same rules, and merges go through the merge queue.
- **`main` does not require it:** it only receives releases from `dev`, whose changes were
  approved there.

## Consequences
- A pull request on a security file or a decision takes as long as the other owner takes. If they
  are away it waits, urgent or not: nobody merges around it with `--admin`.
- Everything else is merged as before, by its author once CI is green.
- GitHub asks for the review by itself when the pull request is opened.
- An approval is not withdrawn when more commits are pushed after it (`dismiss_stale_reviews` is
  off), so GitHub does not ask again about what came later.
- This stops a rule from being forgotten, not a person who administers the repository from
  turning the setting off. Changing the protection is still the owner's decision
  (`.github/branch-protection/README.md`).

## Alternatives considered
- **A GitHub identity for the agents**, so that the owner approves their pull requests: the owner
  decided against it on 2026-12-02 (SSH-115).
- **Name the second owner and leave the setting off:** GitHub would ask for the review and still
  let the pull request be merged without it.
- **Require one approval on every pull request:** it would stop the work CI already reviews
  (ADR-016).

## Revisit if
There is one owner again (nobody could approve that owner's pull requests), or a third one joins.
