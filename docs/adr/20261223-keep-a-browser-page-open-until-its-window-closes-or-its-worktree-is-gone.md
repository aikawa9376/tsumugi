# Keep a browser page open until its window closes or its worktree is gone

Status: Accepted

## Context

A page holds what a reload cannot bring back: its scroll position, unfinished
input, the in-memory state of the application under development and the notes
taken on it. Each worktree has a layout of its own, put away when another
worktree is selected, and Orca restores a worktree's browser tabs as the user
left them. Once a worktree is deleted, nothing leads back to its layout, and
its pages stay behind among other work.

## Decision

A browser page stays open, hidden while its worktree's layout is put away,
until its own window closes or the work host confirms that the directory it
hangs under no longer exists. A worktree's absence from the host's listing is
not that confirmation. Pages are told apart by their own identity, never by a
window number, which the layouts of different worktrees each count from the
start.

## Alternatives considered

- Close a page with the layout it is in and load its last address when the
  worktree comes back. The state above is lost, and a development server may
  answer differently the second time.
- Keep one view for each machine and point it at the address of the
  worktree shown. Two worktrees would share one history and one set of
  unfinished input, and could not show different pages at once.
- Close a page as soon as its worktree is no longer listed. A listing names
  the worktrees where something runs, so the end of a session, or of the
  terminal host, would take the pages of a worktree that is still there.
- Leave the pages of a deleted worktree to the user. They gather, use memory
  and belong to nothing the tree can list.

## Consequences

- Memory grows with the pages open in all worktrees; only closing a page
  releases it, or a page's going unviewed for long enough that its view is
  freed
  (`20261123-free-a-browser-page-that-has-gone-unviewed-for-hours-and-load-it-again-where-it-was-when-it-is-shown.md`).
- A page kept hidden still runs its scripts, so what a page asks of the
  workspace is answered only while its window is the one shown.
- The pages of a worktree outlast it for as long as its work host cannot be
  asked.
