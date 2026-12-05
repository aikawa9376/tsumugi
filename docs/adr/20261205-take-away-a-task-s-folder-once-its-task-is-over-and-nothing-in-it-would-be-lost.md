# Take away a task's folder once its task is over and nothing in it would be lost

Status: Accepted

## Context

The work host keeps a folder for each task of a project, where its leader
runs and its worktrees are made. Tasks end, fail and are deleted, and their
folders stayed: a project gathers dozens of them, most empty, some holding
whole worktrees whose task is long gone. Clearing away a task's worktrees
when it ends left the folder that held them.

## Decision

A task's folder is taken away once its task is over or no longer exists and
nothing in it would be lost. Every worktree in it is weighed by the rule that
clears away worktrees with nothing to lose
(`20261122-clear-away-only-the-worktrees-that-have-nothing-to-lose-and-ask-nothing.md`)
and removed through git before the folder goes. A folder stays while its
task is saved, queued or at work, while a session or terminal works in it,
while a worktree in it would lose work, and while it holds a repository git
does not list as a worktree, whose loss cannot be told. The folders are
weighed when a task ends or is deleted, and again from time to time, so a
folder left behind earlier, or one that kept a worktree since cleaned, still
goes. A task started again has its folder made anew.

## Alternatives considered

- Keep the folder for as long as its task is kept, so its leader starts again
  in the same place. The folder holds nothing a leader needs that starting
  again does not make, and kept folders were what piled up.
- Remove the folder with everything in it when its task is deleted. A
  worktree in it may hold work no one merged, and removing it outside git
  leaves its repository listing a worktree that is gone.
- Leave it to the user's cleanup alone. What no one asks for is never
  cleared, which is how the folders piled up.

## Consequences

- Task folders no longer outlive their tasks unless they hold work that would
  be lost, and why each stays can be told.
- A deleted task's worktrees with nothing to lose go with its folder and its
  branches, when merged.
- A task's folder may be absent while the task is over, and is made again
  when the task is started again.
