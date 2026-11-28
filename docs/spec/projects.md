# Projects and tasks

A project is a product the user names: the Git repositories it is made of and
the tasks done on it. You ask a project for a task by saying what it is; you
do not say which repositories, branches or worktrees it takes.

## Projects

A project has a name, a description and its repositories. A repository is
added by any directory of it, and is known by its primary checkout whichever
worktree was named; each has an alias, its directory's name unless another
is given, which the project's tasks know it by. Adding a repository changes
nothing in it, the same repository can belong to several projects, and
taking it out of a project removes only the reference: the repository, its
worktrees and the tasks' work stay. Renaming a project changes nothing else.

A project is archived rather than deleted. An archived project is kept with
its tasks, is not listed in the tree and takes no new task or repository
until it is brought back; its repositories kept in the tree are listed under
Personal meanwhile. Personal, which every environment has, is not one the
user makes: it is never archived, renamed or deleted, takes no repository
and no task, and is not listed by `tsumugi project list`.

Projects are kept by the work host of their environment, so every window and
command reaching it sees the same projects, and they outlive both.

In the window, `project.open` ([keys](reference/keys.md#actions)) on a
project's row, or a row under it, opens its sheet: its name and description,
its repositories, each added by any directory of it (`~` is the work
machine's home) and taken out by its ×,
and its archive. On Personal, or a row under it, it opens the sheet making a
new project; once made, its repositories are added on the same sheet. The same
is done from the command line:

```sh
tsumugi project create --name 'EC Platform' [--description <text>]
tsumugi project add-repo <project> [--dir <path>] [--alias <alias>]
tsumugi project remove-repo <project> <alias>
tsumugi project edit <project> [--name <name>] [--description <text>]
tsumugi project archive <project>      # and unarchive
tsumugi project list | show <project>  # --json for programs
```

A project is named by its name, its id or the start of its id.

## Tasks

A task is a [local issue](local-issues.md) of a project rather than of a
directory. `n` on a project's row or its Tasks heading opens New Task, which
takes only the request: its first line names the task. Starting it saves the
task and queues it at once, and each task is worked in a folder the work host
keeps for it alone, so the tasks of one project never wait for each other's
directory. From the command line, `tsumugi issue create --project <project>`
saves a task, and `tsumugi issue list --project <project>` lists a
project's tasks.

### The leader

A task's session is its leader. It starts in the task's folder and only
reads: it is started read-only, and told the project's repositories, the
request and how to lead. It changes no file itself. For each repository the
change needs, at the start or whenever the work turns out to need one, it
asks the work host to add that repository to the task, by its alias, with
its `add_task_repository` tool. The work host makes a worktree of it inside
the task's folder, on a branch of the task's own named after its title,
from the repository's current commit, and sets it up as any new worktree is
([worktree setup](worktree-setup.md)); the primary checkout and its
uncommitted changes are left as they are. A repository asked for again is
handed back as it is, one being made is not made a second time, and one that
failed is tried again. A repository the project does not have is refused:
only the user adds repositories to a project. The leader then has workers
change those worktrees and reports to the user what changed in each.

Two tasks that change the same repository do so on different branches in
different worktrees. Stopping, finishing or archiving a task deletes none of
its worktrees.

## Checking a task in the main checkouts

A task can be synced with the main checkouts of its repositories, where the
user's development servers, watchers and databases already run: `task.sync`
on the task's row ([keys](reference/keys.md#actions)), or `tsumugi issue sync
<task>`. Each repository the task has a worktree of then has its main
checkout's HEAD detached at the worktree's commit and its files those of the
worktree, uncommitted and untracked ones too, shown in the main checkout as
its changes; and it follows the worktree as it changes. What Git ignores
there, builds and caches, is left alone. One task is synced with a
repository at a time: syncing another moves the repository to it.

A main checkout holding work of its own is not synced, and why is told. The
sync runs one way: a change made in a synced main checkout stops that
repository's sync and is kept where it is. Pressing the key again, or
`tsumugi issue unsync <task>`, brings each main checkout back to the branch
and commit it had; one changed while synced is left as it is, and that is
told. The task's row and the repository's row are marked with a sync mark
while it lasts, and the repository's row names the task it shows.

## In the tree

Every row at the top of the tree is a project, and each environment has one
of its own, Personal, for whatever its other projects do not list
([the tree](tree.md#projects)). Under a named project are two headings, Tasks
and Repositories, each folding apart; under Repositories is each of its
repositories, listed as a workspace is, with what runs in it. Under each
task are the sessions that run in its folder, and each worktree made inside
it with the sessions running there. A task's folder is not listed again as a
directory of its own; a worktree made in it is still listed in its
repository's workspace too. A repository's row says how many of the
project's tasks are at work on it, since they may change the same files;
Tsumugi neither merges nor stops one for another.

Adding a directory to the tree from a named project's row adds it to the
project as a repository ([adding to the tree](tree.md#going-to-a-session-or-starting-one)),
and removing a repository's row takes it out of the project. A repository
taken out of a project, or of one archived, stays in the tree under Personal
until it is removed from there.

## Tests

- an alias is a plain directory name
- an alias cannot take the name of a file Tsumugi writes
- a project keeps its repositories in the order they were added
- a project refuses a repository or an alias it has already
- one repository can belong to several projects
- renaming a project keeps its id and repositories
- removing a repository takes out only its reference
- an archived project is kept and takes no new repository
- a task keeps its project and an archived or missing project takes none
- a project lists its tasks and its repositories with what each runs
- a project's repositories fold under their heading
- a project without repositories still has its heading
- a repository with nothing running in it is listed under its project folded
- a repository in two projects is listed under both with what runs in it
- what no named project lists is listed under Personal
- a repository taken out of its project is listed under Personal again
- every environment lists a Personal project that cannot be archived or renamed
- adding to the tree from a named project adds a repository to it
- a directory outside git added from a named project goes to Personal
- a task's folder is not listed again as a directory but its worktrees stay in their repository
- an archived project is not listed and its repositories go to Personal
- a project without tasks is still listed
- a new session asked on a project or its tasks asks for a task instead
- a task's branch is named after its title and kept apart by its id
- a worktree is made where and on the branch it is asked for from the primary checkout
- a task's worktree is made once and handed back once it is
- a task's worktree that failed is claimed again without its error
- a task's leader is told the repositories, how to add one to the task and the request
- a synced main checkout has the worktree's commit and files and goes back
- a main checkout with work of its own is not synced
- a change made in the synced main checkout is kept and stops the sync
- a main checkout is synced with one task at a time and keeps where it stood
- a task is given a repository and synced by its name
- the project sheet changes the project selected and makes one elsewhere
- a task's worktree's setup is told its task and ports of its own
