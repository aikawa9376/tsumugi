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
until it is brought back.

Projects are kept by the work host of their environment, so every window and
command reaching it sees the same projects, and they outlive both.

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

## In the tree

Projects are listed first, each with its Repositories, folded until opened,
and its Tasks. Under each task are the sessions that run in its folder, and
each worktree made inside it with the sessions running there. A task's
folder is not listed again as a directory of its own; a worktree made in it
is still listed in its repository's workspace too. Work that belongs to no
task is listed by its directory, as before ([the tree](tree.md)).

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
- a project lists its repositories folded and its tasks with what each runs
- a task's folder is not listed again as a directory but its worktrees stay in their repository
- an archived project is not listed and a project without tasks still is
- a new session asked on a project or its tasks asks for a task instead
