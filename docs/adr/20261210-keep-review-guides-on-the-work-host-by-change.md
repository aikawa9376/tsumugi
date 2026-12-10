# Keep review guides on the work host by change

Status: Accepted

## Context

A review guide explains a particular diff. The same worktree can show several
changes, and the machine that reads the change may be separate from the
machine that draws the diff.

## Decision

The work host keeps a guide per worktree and change, with the identity of the
diff it explains. The default change is the worktree compared with the
branch's base. Other changes a diff tab can show have identities of their own.
The host judges whether a saved guide still describes its change when a
client reads it.

## Alternatives considered

- Keep a guide in the window. Another client would have to generate its own
  guide for the same work, and closing the window could lose the review.
- Keep one guide per worktree. Reviewing a commit would replace the guide to
  the worktree's current change.
- Write a guide into the worktree. It would itself change the diff under
  review and could be committed inadvertently.

## Consequences

- Desktop and mobile clients can read the same guide and freshness judgment.
- A future agent tool can submit a guide through the same host contract.
