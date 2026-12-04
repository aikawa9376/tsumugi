# Make the worktrees a task's sessions ask for inside the task's folder

Status: Accepted

## Context

A task's worktrees are made in its folder, so the tree lists them under the
task and the work host clears them away, with their branches, when it ends. A
worker in one of them can ask for a worktree of its own for a line of work in
parallel. That worktree was made where a new worktree is made by default,
beside the user's checkouts, so it was listed under the project's
repositories, nothing cleared it away with the task, and the agent that asked
for it took it for one of the user's.

## Decision

A worktree asked for by a session working in a task's folder or one of its
worktrees is made in that task's folder, on a branch of the task's, from the
commit the session is at. It belongs to the task from then on: the tree lists
it under the task and the work host clears it away, with its branch, when the
task ends, as it does the task's own worktrees. Its branch is meant to be
merged into the task's branch by the worker that asked for it. Only the
task's own worktree of each repository is merged into the repository's main
checkout.

## Alternatives considered

- **Keep making them beside the user's checkouts and tell the agents to
  remove them.** The agents forget, and a worktree there is the user's to
  find among their own.
- **Record each as a task worktree like those added with
  `add_task_repository`.** The task would then have several worktrees of one
  repository, which syncing a task with its main checkouts, one worktree a
  repository, cannot take.

## Consequences

- A worktree a task's worker made that holds work that would be lost stays
  when the task ends, as any worktree does, but does not stand the task as
  unmerged: only the worktrees added to the task do.
- A session outside any task is unaffected.
