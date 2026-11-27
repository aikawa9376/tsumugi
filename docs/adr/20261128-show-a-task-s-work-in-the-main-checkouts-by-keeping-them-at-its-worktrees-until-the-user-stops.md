# Show a task's work in the main checkouts by keeping them at its worktrees until the user stops

Status: Accepted

## Context

The user checks work by running it: a development server, a build watcher,
a database, set up once in each repository's main checkout. A task's work is
in worktrees elsewhere, and setting all of that up again in every worktree of
every task costs time, ports and disk. Git does not let a branch be checked
out in two worktrees at once. Tsumugi never begins what would lose or tangle
the user's work in a main checkout.

## Decision

The user can sync a task with the main checkouts. Each repository the task has
a worktree of then has its main checkout's HEAD detached at the worktree's
commit and its files kept the same as the worktree's, uncommitted changes
included, following the worktree as it changes. Only one task is synced with a
repository at a time: syncing another moves the repository to it. Syncing is
refused for a main checkout with uncommitted changes of its own. Stopping
returns each main checkout to the branch and commit it had before. The sync
runs one way only: a change made in a synced main checkout stops that
repository's sync and is kept where it is, rather than being overwritten or
sent back.

## Alternatives considered

- Run the checks in each task's worktrees. Every server, port and database
  would be set up again for each task, and the user's own setup in the main
  checkout would stand idle.
- Check the task's branch out in the main checkout. Git refuses while the
  worktree has it, and moving the worktree off it would stop the task's work.
- Copy the files without moving HEAD. The main checkout would show the whole
  task as its own uncommitted changes, and Git tools there would read it
  wrongly.
- Sync both ways. A change made on both sides at once would need merging
  while servers watch the files.

## Consequences

- Which task each repository shows is state the work host keeps and the tree
  shows, so it survives a restart and can always be stopped.
- A main checkout cannot be both synced and worked in; work started there
  while synced stops the sync first.
- What the main checkout's tools write, builds and caches the repository
  ignores, is left as it is when the sync moves or stops.
