# Projects and tasks

A project is a product the user names: the Git repositories it is made of and
the tasks done on it. You ask a project for a task by saying what it is; you
do not say which repositories, branches or worktrees it takes.

## Projects

A project has a name, a description, its repositories and its resources. A
repository is added by any directory of it, on this computer or a work
machine paired with it, and is known by its machine and its primary checkout
whichever worktree was named;
each has an alias, its directory's name unless another is given, which the
project's tasks know it by. Adding a repository changes nothing in it, the
same repository can belong to several projects, and taking it out of a
project removes only the reference: the repository, its worktrees and the
tasks' work stay. Renaming a project changes nothing else.

A project is archived rather than deleted. An archived project is kept with
its tasks and its [bots](bots.md), is not listed in the tree and takes no new task or repository
until it is brought back; its repositories kept in the tree are listed as
projects of their own meanwhile.

Projects are kept by the work host of this computer, so every window of it
sees the same projects, and they outlive windows and the machines their
repositories are on. A repository whose machine cannot be reached stays in
its project, listed with the work last received from it.

In the window, Add Project below the tree, or `project.open`
([keys](reference/keys.md#actions)) elsewhere than on a project, opens the
sheet making a new project. On a project's row, or a row under it, it opens
the project's sheet: its name and description, its repositories, each added
by any directory of it on the machine chosen (`~` is that machine's home) and
taken out by its ×, and its archive. Archiving from the sheet asks first;
the sheet of an archived project brings it back instead, without asking. On a
project of one repository no project names, it opens the sheet making a new project holding that
repository. A repository is also added from the project's `+`
([adding a repository](tree.md#adding-a-repository)), which can pair with a
new work machine on the way. The same is done
from the command line:

```sh
tsumugi project create --name 'EC Platform' [--description <text>]
tsumugi project add-repo <project> [--dir <path>] [--alias <alias>]
tsumugi project remove-repo <project> <alias>
tsumugi project edit <project> [--name <name>] [--description <text>]
tsumugi project archive <project>      # and unarchive
tsumugi project list | show <project>  # --json for programs
```

A project is named by its name, its id or the start of its id.

### How work finishes

A project's repositories can finish by merging into their main checkouts
(`merge`) or by opening draft pull requests (`pull_request`). The work host
takes the repository's setting, then the project's default, then `merge`
([settings](settings.md#how-work-finishes)). A task that works in several
repositories can finish each one's change its own way.

### Its resources

A project's resources are the paths and addresses kept for the whole
product rather than for one repository: the specification, the design, a
site ([resources](resources.md)). They are kept from the project's Resources
heading, or by a session of its own as a repository's are, opened from
their rows there and removed from their menus, and each task's leader is
told them. A
repository keeps its own resources apart.

## Tasks

A task is a [local issue](local-issues.md) of a project rather than of a
directory: a request saved for the product. A task saved and not started is
listed under the project's Issues; once started it is a session of the
project, listed under its Tasks, and stays there when it ends. `n` on a
project's row or its Tasks heading opens New Task, which takes a title
and the request, as a local issue does, but no directory. The title names
the task wherever it is shown, its leader among them; it is at most twenty-five
characters, however they are written, so it is decided short, and a longer
one is refused. The request takes screenshots, files and links attached as a
local issue's description does ([local issues](local-issues.md)). A task can
be led as one of the project's [bots](bots.md#tasks-led-as-a-bot). Starting
a task saves and queues it with the agent setup and model chosen for its
leader and for the supervised workers the leader starts in the task's
folder or worktrees. Each role starts at Default and can keep its usual
launch choices independently. A worker its leader starts names no launch of its
own gets the worker choices; one that names an agent, profile, model or preset
keeps what it named. The models offered are those the chosen
setup's provider lists on the project's work host. `n` on the Issues
heading saves it without starting it, and
`task.start` ([keys](reference/keys.md#actions)) on an issue's row offers the
same leader and worker choices before starting it. Each task is worked in a folder the
work host keeps for it alone, so the tasks of one project never wait for each
other's directory. From the command line, `tsumugi issue create --project
<project>` saves a task under the same rule for its title, and `tsumugi issue list --project <project>` lists a
project's tasks. An issue an agent of a task saves for its folder or
worktrees is saved as a task of the project too
([local issues](local-issues.md#from-an-agent)).

Opening a saved issue shows its request and offers editing before it starts.

A started task's details show consumption from its leader and the sessions
that worked in the task's folder or its worktrees, including sessions that
have ended. The figures add recorded tokens and estimated costs. They show
how many sessions have no token records and how many have usage that cannot be
priced, so a partial total can be told apart from a complete one.
While the details are open, the total follows ongoing work, including work
resumed in a conversation already counted.

`task.stop` on a task's row ends, after asking, what runs for it: its leader
and the sessions and terminals of its folder and its worktrees, which stay.
`task.hide` takes a task off the lists once nothing works on it, as the X of its
row does ([taking an issue off the
lists](local-issues.md#taking-an-issue-off-the-lists)); while it works it is
stopped first. The row offers whichever of the two applies. A task is deleted
from its details or the command line, never from its row. A task that failed
or was cancelled follows a session started again in its folder: that session
leads it from then on, and the task stands as that session does.

### The leader

A task's session is its leader. It starts in the task's folder and only
reads: it is started read-only, and told the project's repositories, its
resources, the request and how to lead. It changes no file itself. For each repository the
change needs, at the start or whenever the work turns out to need one, it
asks the work host to add that repository to the task, by its alias, with
its `add_task_repository` tool. The work host makes a worktree of it inside
the task's folder, on a branch of the task's own named after its title,
from the repository's current commit, and sets it up as any new worktree is
([worktree setup](worktree-setup.md)); the primary checkout and its
uncommitted changes are left as they are. A repository asked for again is
handed back as it is, one being made is not made a second time, one that
failed is tried again, and one whose worktree is gone since, merged away or
cleared while the task is still at work, is made anew from the repository's
current commit. A repository the project does not have is refused:
only the user adds repositories to a project. So is one on another machine
than this computer, which a task cannot take yet. The leader then has workers
change those worktrees and reports to the user what changed in each.

A task that a session queued has a requester
([local issues](local-issues.md#telling-the-requester)), and its leader is told
who in its first prompt, with how to reach it. The leader calls
`report_done` once the work is taken in or handed off for review, or it
cannot go on, as a [supervised worker](opening-sessions.md#supervised-workers) does,
and the report reaches the requester. It is not needed: the work host tells
the requester how the task ended itself. While `[delegation] ask_opener` is on
([opening sessions](opening-sessions.md#settings)), a leader with a requester
also consults its requester with `ask_opener` on task-scoped technical
judgments, operational or environment blockers, and procedural choices before
asking you, reserving direct questions to you for product decisions, external
or irreversible actions, consent to merge into `main`, or what the requester
told it to ask you; `ask_opener` leaves `report_done` unsettled so the leader
can consult more than once. Whether or not the task has a requester, the leader
answers `worker_question` messages from its supervised workers with `send` when
they fall within the task, or asks you — naming the worker and its question and
choices — and relays your answer back with `send`. A task the user started has no
requester, and a leader's `report_done` or `ask_opener` there is refused as any session's is
that nobody supervises.

A leader starts without asking to trust the task's folder, whichever agent it
is, as a [session started in a folder Tsumugi keeps](opening-sessions.md#starting-up)
is. Claude Code keeps it read-only in its sandbox, which on Linux needs
bubblewrap and socat; without them the task fails naming what to install,
rather than starting a leader that can write. If the leader's program exits on its
own, the task fails and shows the last screen lines when available. Restarting
the leader clears the error and resumes the task. A task keeps its state
while its leader sleeps or awaits restoration, and fails if the leader is let
go instead of restored.

Two tasks that change the same repository do so on different branches in
different worktrees.

A worktree a session in a task's folder or one of its worktrees asks for
([opening sessions](opening-sessions.md)) is made in that task's folder, on a
branch of the task's, from the commit the session is at. The tree lists it
under the task and it is cleared away with its branch when the task ends. Its
branch is merged into the task's branch by the worker that asked for it. The
task delivers its work from the worktree added with `add_task_repository`.
A parallel worktree left behind does not stand the task as unmerged.

A task's leader waits between its turns: while its session lives, the task is
at work. It stands as waiting only while the leader waits on the user, for a
dialog or for a reply, as the leader's session does
([how a session is marked](sessions.md#how-a-session-is-marked)); a leader whose
turn ended with a report, that waits for its workers' reports, or that waits
for its requester's answer after `ask_opener`, leaves the task
running. The task ends when the leader's session does. Losing the session
with its terminal host or its program exiting on its own fails the task.
Ending it from Tsumugi finishes the task as described below. The leader
reports the result and asks to close.

### Finishing a task

The leader is told how each repository finishes. It reviews the workers'
changes and has the [gate](gate.md) run where one is set. For a repository
that finishes by merging, the leader asks you whether to merge its worktree's
branch into the main checkout, then merges with your agreement. For a
repository that finishes by pull request, the leader makes sure the task
hands off a draft through [`open_pull_request`](opening-sessions.md#opening-a-draft-pull-request)
and reports its link and gate result. A worker can make that handoff from
the task's worktree of the repository.

A task's leader ended from Tsumugi leaves the task **Done** once each
repository finishing by pull request has handed off its changes. A
repository with no changes to deliver needs no pull request. Ending the
leader before a required handoff fails the task and names each missing
handoff, so it can be retried. The leader can stay at work to recover from
a refused push or pull request. GitHub can still be reviewing the pull
request after the task is done. A later merge, close or reopen on GitHub
changes the pull request's stage independently of the task.

### Changes shared with another task

Readiness in a task's Details warns when another active project task changes
the same path in the same Git repository, including across projects. It
compares each managed worktree's files with the task's starting point, taking
committed changes, edits and unignored new files together. Each warning names
both issues and opens the change in either task. A stronger warning marks
touching or overlapping changes to lines when both sides can be compared
from a proven common starting point. Other shared changes have a file warning.

The work host sends a notice to both task leaders and to the sessions that
hold their requesters' notices, including the current Home Chat when it
holds a bot requester's notices. A recipient gets one notice when a path
first becomes shared and at most one more if the warning grows stronger.
A warning clears when either task ends or a fresh reading shows the path is
no longer shared. A path shared again after that earns a new notice.
A failed reading cannot establish that a shared change has cleared.
The work host remembers which warnings it sent while it runs, including
when clients reconnect.

### Worktrees left behind

When a task's leader ends, whether the task finished, failed or was stopped,
the work host clears away its worktrees, with their branches, and every
other worktree of those repositories that is done with, as a
[cleanup](resource-limits.md#clearing-away-worktrees) does. A worktree whose
work would be lost stays, and the task is told so: its row in the
tree, the local issues and `tsumugi issue` say `unmerged worktree` beside how it ended
when a worktree stayed with commits the main checkout does not hold, and
`worktree left` beside it when one stayed for another reason, with changes not
committed, locked, detached or holding commits no remote has. They say which of
its worktrees stayed and why. The row keeps the mark of how the task ended, and
adds the mark of what stayed after its title. A worktree handed off by pull
request shows the pull request's stage in place of `unmerged` for the
commits handed off. It can still say why other work in it was kept. The
same cleanup checks protect local work, including after the pull request
is merged or closed. `worktree.merge` on the task's row merges worktrees
that finish by merging, the same way as on a worktree's row. After that
merge the work host weighs the worktree again, so one that holds nothing
that would be lost no longer keeps its task unmerged though its folder stays.
The host periodically checks worktrees left behind, including after a merge
outside Tsumugi. It updates the reasons and removes a merged worktree and
its branch once safe. A worktree a session or terminal still works in is weighed again
once nothing does, and does not stand as unmerged while it waits. A task at
work keeps its worktrees through other tasks' endings, and archiving a
project clears away nothing. A worktree cleared away is made anew from the
repository's current commit if the task's leader, started again, asks for
its repository again.

A task's folder goes once its task is over or deleted and nothing in it
would be lost: when the task ends with every worktree in its folder
cleared away, when it is deleted, and at the work host's start and
regularly after. Each worktree in it is weighed as a cleanup weighs one and removed
through git, with its branch when merged, before the folder goes. A folder
stays while its task is saved, queued or at work, while a session or
terminal works in it, while a worktree in it would lose work, and while it
holds a repository that is not a worktree git lists; the work host's log
says which stayed and why. A task started again after its folder went has
it made anew. `tsumugi cleanup --tasks` lists the folders that could go
and why each other stays; with `--remove` it takes away those that can go.

## Checking a task in the main checkouts

A task can be synced with the main checkouts of its repositories, where the
user's development servers, watchers and databases already run: `task.sync`
on the task's row ([keys](reference/keys.md#actions)), or `tsumugi issue sync
<task>`. Each repository the task has a worktree of then has its main
checkout's HEAD detached at the worktree's commit and its files those of the
worktree, uncommitted and untracked ones too, shown in the main checkout as
its changes. After a quiet spell, a worktree edit can take up to eight
seconds to appear in the main checkout under normal load. Once a change
is found, checks resume every two seconds. What Git ignores there, builds
and caches, is left alone. One task is synced with a repository at a time:
syncing another moves the repository to it.

A main checkout holding work of its own is not synced, and why is told. The
sync runs one way: a change made in a synced main checkout stops that
repository's sync and is kept where it is. Pressing the key again, or
`tsumugi issue unsync <task>`, brings each main checkout back to the branch
and commit it had; one changed while synced is left as it is, and that is
told. The task's row and the repository's row are marked with a sync mark
while it lasts, and the repository's row names the task it shows.

## In the tree

Every row at the top of the tree is a project ([the tree](tree.md#projects)).
Under a project are up to five headings, each folding apart:

- **Tasks**: its tasks once started, each with its leader, what runs in
  its folder, and each worktree made inside it with what runs there and
  its files. A task names its linked pull requests by repository and
  [stage](tree.md#pull-request-stages), including after its worktrees go.
  Each link opens the pull request. A task led as a bot names the bot and
  its requester when it has another ([local issues](local-issues.md#telling-the-requester));
- **Bots**: its [bots](bots.md), each with its Home Chat;
- **Repositories**, once the project has one: each of its repositories by its
  main checkout, with its branch, what runs there, its own issues and resources, followed by each
  of its worktrees made outside tasks with what runs there; one on a work
  machine is marked with it;
- **Resources**: the project's own resources;
- **Issues**: its tasks saved and not started, one closed or cancelled
  without ever being started among them.

A task's folder is not listed again as a directory of its own, nor is one
a deleted task left behind, and a
worktree made in it is not listed in its repository's workspace: the
repository shows its main checkout, with its files and what runs there,
whether or not the task is synced into it. Where the window names a task's
folder or a place in it, as the header, a window's strip and a session's
details do, it names it by the task's title rather than the folder's.
A repository's row says how many
of the project's tasks are at work on it, since they may change the same
files; Tsumugi neither merges nor stops one for another.

A repository or directory that something runs in, or that was added to the
tree, and that no project names is listed as a project of its own, named
after it, with its own rows straight under it; so is Scratch
([scratch sessions](tree.md#scratch-sessions)), last. Adding a directory to
the tree from a project's row adds it to that project as a repository
([adding a repository](tree.md#adding-a-repository)), and
removing a repository's row takes it out of the project; one taken out of
its last project, or of one archived, is listed as a project of its own
again until it is removed from the tree.

## Tests

- task overlaps compare committed and uncommitted net changes in linked worktrees
- task overlaps use a common starting point for adjacent or overlapping old lines
- task overlaps warn at file level for different bases, structural changes and unreadable patches
- task overlaps count a path once per pair of tasks and Git repository
- scanning many shared paths eventually checks each eligible text edit
- task overlaps clear after a verified revert or task end and notify again after a recurrence
- a file taken back to its committed content is read as unchanged, though Git refreshes the index while reading it
- task overlap notices reach shared recipients once, even while readings fail or severity oscillates
- readiness for either task reads the work host's shared warning across connections
- a peer before task overlap warnings reads the existing readiness facts

- a task counts its leader and sessions in its folder and worktrees, including ended sessions
- resuming the same conversation does not count its transcript twice in a task
- a task counts sessions with no token records and sessions whose usage cannot be priced
- a task with no recorded consumption shows no token or cost figures
- a peer before the consumption feature receives no task consumption

- an alias is a plain directory name
- an alias cannot take the name of a file Tsumugi writes
- a project keeps its repositories in the order they were added
- a project refuses a repository or an alias it has already
- one repository can belong to several projects
- renaming a project keeps its id and repositories
- removing a repository takes out only its reference
- an archived project is kept and takes no new repository
- archiving from the sheet asks first and can be taken back
- an archived project's sheet brings it back without asking
- a task keeps its project and an archived or missing project takes none
- a task's title is at most twenty-five characters however many bytes
- an issue an agent of a task saves is a task of its project
- a project lists its tasks and its repositories with what each runs
- a project's repositories fold under their heading
- a project without repositories still has its heading
- a repository with nothing running in it is listed under its project folded
- a repository in two projects is listed under both with what runs in it
- what no project names is listed as a project of its own
- a repository taken out of its project is listed as a project of its own again
- projects are kept by this computer's work host and name repositories of any machine
- a repository of a project on a work machine is marked with it
- a project's resources are told to its tasks' leaders
- a supervised worker a task's leader starts gets the task's worker launch
- a worker's explicit agent, profile, model or preset win over the task's worker launch
- a task saved and not started is listed under Issues and started under Tasks
- a task closed without being started stays under Issues; one closed after
  being started stays under Tasks
- stopping a task asks first and then ends what runs in its folder and worktrees
- a task is taken off the lists only once nothing works on it, and is never deleted from its row
- a task ends when its leader stops being at work
- a task stays at work while its leader waits between turns
- a task's leader reporting the end of a turn leaves the task running
- a task whose leader waits for a reply or on a dialog stands as waiting
- a task whose leader waits for its workers leaves the task running
- a task ends when its leader's session ends
- a task's leader is told how each repository finishes, and a mixed task
  asks for a local merge only for work that finishes that way
- a worker's draft handoff is available to the task's leader without a second write
- a task remains at work after its last draft opens until the leader ends
- a task with pull-request work ends done when its leader ends with every
  changed pull-request repository handed off, even while GitHub review waits
- a task's unused repository needs no pull request, and one with undelivered
  changes names the missing handoff if its leader ends
- a task keeps each repository's pull request link after restart and can
  still read its stage after worktree cleanup
- commits covered by a linked pull request show its stage in place of
  unmerged and unpublished work still has a reason to stay
- a later GitHub merge or close updates the pull request beside the task
  without changing how the task ended or bypassing worktree cleanup checks
- a worktree a task's session asks for is made in the task's folder
- a worktree a task's session asks for starts where the session is
- a worktree asked for outside any task is made where a new worktree goes
- a task's parallel worktree is listed under the task
- a task's parallel worktree is cleared away with its task
- an ended task's merged worktree goes with its branch and is forgotten
- an ended task's work that would be lost stays and says why
- an ended task's worktree a session works in is weighed again later
- an ended task with a worktree left behind is unmerged
- a task's worktree left behind says why until its task works again
- an external merge updates a dirty worktree and clears it once clean
- a worktree left behind and gone since leaves its task
- a task that left a worktree behind is marked after its title and says why, and keeps the mark of how it ended
- a task that left a worktree behind is listed as unmerged with why
- a task whose worktree stayed for another reason than commits not merged is left, not unmerged
- a worktree merged into the main checkout leaves its task unmerged no more though its folder stays
- a worktree merged with changes still not committed is left, and its task stays marked
- the other worktrees done with go too but not those of a task at work
- work merged into the main checkout goes though no remote has it
- work a main checkout holds only while detached is not taken as merged
- a task's worktree forgotten once it is gone is made anew
- a task's worktree gone while its task is at work is made anew
- the folders of every project's tasks are found and nothing else
- a folder is kept for a task that is not over and let go by one that is
- a folder of a task that no longer exists is kept by nothing
- an issue not over whose directory is in a folder keeps it
- a folder a session works in is in use
- an ended task's folder with its merged worktree goes and the worktree through git
- an orphan folder with nothing in it goes
- a worktree with changes keeps its folder and says why
- a worktree with unmerged commits keeps its folder
- a repository that is no listed worktree keeps its folder
- the folder of a task not over or in use is left untouched
- a sweep not asked to remove only tells
- a cleanup of the tasks' folders takes no directory
- a failed task follows a leader started again in its folder
- a failed issue follows its session working again in a worktree or resumed there
- a read-only session names the sandbox programs missing from its path
- trusting a folder marks it and keeps the rest of Claude Code's state
- a work whose program exited says what its screen last showed
- a listed exit fails a worked task until its leader restarts
- a sleeping or interrupted leader keeps its task until restored
- an interrupted leader let go fails its task
- adding to the tree from a named project adds a repository to it
- a directory outside git added from a project is listed as a project of its own
- a task's folder and its worktrees are listed under the task alone
- a folder left by a deleted task is listed as no project
- a task's worktree is not the repository's even while synced
- a session in a task's worktree is revealed under its task
- a row under a task stands for what it lists
- a task's worktree holds its files
- a task's folder is named by the task's title
- a project's repository stands for its main checkout and lists its worktrees beside it
- a repository whose main checkout alone runs beside a task shows it straight under it
- a task of an archived project leaves its worktrees in their repository
- an archived project is not listed and its repositories are listed as projects of their own
- a project without tasks is still listed
- a project without repositories lists no Repositories heading until it has one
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
- a task cannot take a repository of another machine
- the picker adding a repository lists the directories of every machine reached
- pairing from the picker adding a repository lists the new machine's directories
- a task's leader is told who queued the task, and that `report_done` reaches it
- a task's leader that is no one's has no requester to report to
- a leader's report reaches the requester, once
- a task leader with a requester can consult its requester with `ask_opener` without settling `report_done`
- a task leader waiting on its requester after `ask_opener` leaves the task running
- a task leader is told how to answer or escalate `worker_question` messages from its workers, and to consult its requester only while `ask_opener` is on
- a task row names its requester in the tip of the bot mark, and nothing more when the requester is the bot that leads it
- a task queued by a session is one row under its project's Tasks and not a second one under the bot
- a leader led as a bot is told to write its note into its own file of the journal, not the memory
