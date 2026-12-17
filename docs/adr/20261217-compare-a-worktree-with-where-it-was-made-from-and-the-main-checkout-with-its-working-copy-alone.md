# Compare a worktree with where it was made from, and the main checkout with its working copy alone

Status: Accepted

## Context

A worktree's change was read against the remote's default branch, or else
`main`. A local `main` ahead of the remote with commits not yet pushed put all
of them into every worktree made from it, and into the main checkout's own
change. The phone and the guide drafts also bypassed the base the user chose,
so one worktree showed different changes in different places.

## Decision

Every reader of a worktree's change takes its base from one resolution, in
this order: the base the user chose, else where Tsumugi made the worktree
from, else the branch the main checkout has checked out, else the remote's
default branch or the usual names. Where the worktree was made from is
recorded in the repository's Git configuration, apart from the user's choice,
as the branch it was made from, or as the commit where there was no branch;
clearing the choice goes back to it. The main checkout, with no base chosen,
has no base: its change is its uncommitted changes alone.

## Alternatives considered

- Keep the remote's default branch first. Work that is merged and not pushed
  is the usual state of a local `main`, and it is then every worktree's change.
- Record where the worktree was made from in the same key as the user's
  choice. Clearing the choice would then lose it, and what the user chose
  could not be told from what Tsumugi did.
- Record the commit always. A branch it was made from moves on, and the change
  would keep showing what that branch took in after the worktree parted.
- Compare the main checkout with the remote's default branch. Its unpushed
  commits are not a change someone is making there.

## Consequences

- A worktree made before this decision has nothing recorded, and takes the
  main checkout's branch, which is where it is merged into.
- Every place that reads a worktree's change, and the merge, agree on the
  base, so a review, a guide and a pull request draft read the same change.
- The main checkout is compared with a base only where the user chose one.
