# End a project task when its leader's session ends, not when its turn does

Status: Accepted

## Context

A local issue is done when the agent working it finishes its turn. A task's
leader is different: it ends turns all the time without the task being over.
It ends one while it waits for a supervised worker, and it ends the last one
by asking the user, in plain words, whether to merge each branch. Taking the
turn's end for the task's end cleared the task's worktrees away while the
leader was still at work, and left the task standing as done and unmerged
with the user's answer still to come.

## Decision

A project task ends when its leader's session ends, and not before. While the
session lives and has ended a turn, the task stands as waiting on the user:
the leader is waiting for an answer, as a session that asked a question is. A
session ended from Tsumugi, by the user or by the leader once the user agreed
to close it, ends the task as done; one lost with its terminal host, or whose
program exited on its own, fails it. A local issue of a directory still ends
with the turn of the agent working it.

## Alternatives considered

- **End the task at the leader's turn end, and bring it back when the leader
  works again.** The worktrees would be cleared away at every pause and made
  anew, and the task would flicker between ended and at work.
- **A tool the leader calls to end its task.** The leader already closes its
  own session once the user agrees, and `task.stop` ends it for the user, so a
  second way to end a task would only be one more to forget.

## Consequences

- A task whose leader has said its last word stays at work, holding its folder
  and worktrees, until the user answers or stops it. A leader that does not
  ask to close itself leaves its task waiting.
- Everything that reads a task as at work, the tree, `tsumugi issue` and the
  clearing away of worktrees, sees it so without change.
