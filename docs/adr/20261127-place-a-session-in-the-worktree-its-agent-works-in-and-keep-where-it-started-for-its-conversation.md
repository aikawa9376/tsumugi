# Place a session in the worktree its agent works in, and keep where it started for its conversation

Status: Accepted

## Context

A session was placed once, in the directory it was started in. An agent that
makes a worktree and moves into it, as Claude Code does with its own worktree
tool, kept being shown, described and served as if it worked where it began:
the tree listed it under the first worktree, the details told of that
worktree's branch and change, and the gate, merging and the worktree tools
acted on it. The agent's own files, its conversation among them, stay where
the agent first ran, and resuming it anywhere else does not find them.

## Decision

A session is placed in the worktree its agent works in now, as the agent's
hooks tell it, among the worktrees of the repository it was started in.
Everything that takes a session's place takes that one. The directory it was
started in is kept beside it, and what reads or resumes the agent's own
conversation reads and resumes it from there.

## Alternatives considered

- Keep the place it started in and only let the details follow the agent.
  The tree and the details would then disagree on where a session is, and the
  tools an agent calls would still act on a worktree it has left.
- Follow every directory the agent goes to. An agent looks into other
  repositories and temporary folders without working there, and its session
  would jump about the tree with each look.
- Read the directory from the agent's conversation as it is written. Not
  every agent records it, and a session would move only once the transcript
  is read, not when its agent moves.

## Consequences

- A session has two directories: where it works, which is its place, and
  where it started, which its conversation needs.
- An agent whose hooks do not tell where it works stays where it started.
- A session brought back, or resumed, starts again where it started, and is
  placed again once its agent tells where it works.
