# Keep turn snapshots as private Git commits and rewind only the worktree

Status: Accepted

## Context

After a session changes files, the user needs to compare earlier states and
recover one without losing the state they were just looking at. Changes may
have come from the user or from tools outside the agent's own file writer.

## Decision

Keep the Git worktree's tracked files and its unignored untracked files,
including the user's edits, as private commits scoped to the worktree and
session. Write the tree through a temporary index and retain the commits by
private refs. Keep the branch, the user's index and the stash as they are.
An unchanged turn needs no new snapshot. Retire the refs with the session,
its task or its worktree.

Rewind only the worktree files and keep the current state immediately before
applying a rewind, so the user can undo it. Refuse a rewind while an agent is
working there. The desktop Details panel is where the user sees the points,
compares them and asks to rewind. The phone is outside this decision's scope.

## Alternatives considered

- Use the agent's own undo or remember each agent tool write. Neither covers
  the worktree's whole state across agents, shell commands and the user's edits.
- Stash the worktree or commit its contents on the current branch. Both put
  Tsumugi's recovery points into Git history the user manages themselves.
- Rewind the conversation too. That requires agent-specific control over
  conversation history, and the user may want the agent to remember its work.

## Consequences

- Snapshots can be compared with the repository's ordinary Git diff.
- Snapshots have the same file representation as a Git tree and depend on
  the repository's object store.
