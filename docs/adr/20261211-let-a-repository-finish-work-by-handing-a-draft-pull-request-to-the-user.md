# Let a repository finish work by handing a draft pull request to the user

Status: Accepted

## Context

Some repositories require review before a change reaches their main branch.
The user needs to see the agent's work before asking the team to review it.
A task that ends by merging into the main checkout skips that handoff.

## Decision

A repository can opt in to ending work by handing the user a draft pull
request. The work host may publish the branch and open the draft for an
agent only with that opt-in and, where the repository has a gate, after the
commit to be published passes it. The user decides when to post comments,
mark the pull request ready and ask the team for review.

A task that ends this way is done once its leader has handed off its work
and the leader's session ends. GitHub's later review, merge and close are
the pull request's own states.

## Alternatives considered

- Always merge into the main checkout. Repositories that require a pull
  request would still need someone to move the work back onto its own branch.
- Open a pull request ready for review. The team could be asked to look at
  work before the user has reviewed it.
- Keep the task at work until GitHub merges the pull request. A task would
  keep its leader waiting through the team's review, even when the user has
  the work and can ask another session to address a comment.

## Consequences

- A task can hand over a change for review without changing the main
  checkout.
- The task can end with the draft still open, and the user can follow the
  pull request from the task after its leader has gone.
