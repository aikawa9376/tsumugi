# Lead each task of a project by a read-only session that has a worktree made for each repository it changes

Status: Accepted

## Context

The user asks for a change to a product, "add editing to the member page",
without knowing or wanting to say which repositories it takes. Several such
requests to the same product are worked at once. A local issue already keeps a
request on the work host and has a session work it; a leader session already
starts workers, waits for them and merges their branches; a session already
can be started read-only; and every review, gate, merge and cleanup Tsumugi
has works on one worktree of one repository.

## Decision

A task is a local issue of a project rather than of a directory. Starting a
task starts a leader session of its own, so tasks of one project run side by
side and none waits for another. The leader runs read-only, in a folder the
work host keeps for the task, and reads the project's repositories and
material to decide what the change takes. It changes no file itself. When it
needs to change a repository of the project, at the start or at any later
point, it asks the work host to add that repository to the task: the work host
checks that the repository belongs to the project and makes a worktree of it
in the task's folder, on a branch of the task's own, set up as any new worktree
is. The leader then has workers change each worktree, and integrates their
work as a leader does.

## Alternatives considered

- Let the leader change the files itself in a folder holding every worktree.
  The folder is no Git repository, so review, the gate, merging and the agents'
  own Git handling would each need to be taught which repository is meant; and
  the leader would need a read-only session to plan in, replaced by a writing
  one once the worktrees exist.
- Have the leader hand in a plan naming the repositories before any worktree is
  made. A repository found to be needed later would need a second way in, so
  adding one at a time is the only way.
- One leader per project, working every task. Tasks would wait on each other
  and share one conversation.
- Let the leader choose paths and branches and run Git itself. The work host
  could no longer keep a task's worktrees apart from the user's checkouts and
  from other tasks'.

## Consequences

- Two tasks changing the same repository do so on different branches in
  different worktrees, and neither sees the other's uncommitted work.
- A task can exist before, and without, any worktree. Its worktrees are
  Tsumugi's to clear away once the task ends, as any worktree with nothing to
  lose is; one holding work that would be lost stays until the user merges or
  deletes it knowingly, and until then its task stands as unmerged, saying
  which worktree stayed and why. The leader offers to merge each branch
  before the task ends, so taking the work in is the usual way a task ends.
- Only an agent Tsumugi can start read-only can lead a task.
- A change one agent must make across two repositories at once needs a worker
  given both worktrees.
- Everything that works on a worktree works on a task's worktrees unchanged.
