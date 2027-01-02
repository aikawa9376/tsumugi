# Lessons

A lesson is what a task taught that would keep the next worker from the same
trap: a build trap of the machine, a caveat of a test command, why the gate
failed and how it was passed, a convention review kept asking for. The work
host offers one as a **lesson candidate** in [Catch Up](catch-up.md), and
writes it only where the user approves it.

## When a candidate is made

The work host looks for a lesson at two moments, and at no other:

- a session working a local issue or project task, as its leader or as a
  worker below it, calls `report_done`;
- a commit passes the [gate](gate.md) for a directory whose earlier commit the
  gate failed.

It hands what it knows of the work to a model once: the issue, the report's
summary and files, or the failure and what changed until the pass. The model
is the one that corrects dictation, as in [Android](android.md#dictation),
else the one that writes suggestions, else the default profile's on a small
model. The run waits for nobody, is bounded in time and in what it is given,
and runs one at a time.

Most work teaches nothing, and then nothing is made and nothing is told. A
short report is not looked at. A candidate is not made again for the same
report or the same recovery, nor when its project already holds one with the
same title or words, whether pending, approved or dismissed. A run is skipped
quietly while the [usage guard](resource-limits.md#usage-left) would hold a
start on the model's account, while `lessons.enabled` is off, and when the
model fails or answers in a shape it was not asked for.

A candidate carries a short title, one to three lines of lesson, the task it
came from, the bot leading that task if there is one, and the place the model
recommends.

## Approving and dismissing

Pending candidates are listed in Catch Up with their project, on the desktop
and on Android, until they are settled; acknowledging Catch Up leaves them. Each
can be approved as it is in one step, or opened to edit its title and lesson
and choose its place before approving, or dismissed. A candidate is settled
once: a second approval or dismissal, from any window or device, is refused
as gone and changes nothing.

Approving appends the lesson, with its title, task and date, to one of:

- **Project memo**: the project's memo called *Lessons*, made as a
  [resource](resources.md) the first time. A task of no project goes by its
  folder, and is refused once that is gone;
- **Obsidian**: a note of the project in the `Tsumugi Lessons` folder of the
  [default vault](obsidian-vault.md);
- **Bot memory**: the `MEMORY.md` of the bot that led the task, while no tidy
  of that memory runs.

What is already in the place is never rewritten. A place that cannot be
written, such as an unset vault or a task without a bot, refuses the approval
with the reason and leaves the candidate pending. Dismissing writes nothing.
No candidate, approved or not, ever changes the repository: `AGENTS.md`, the
specs, the settings and every other file of a worktree are left as they are.

## Setting

`lessons.enabled`, on by default, turns the looking off. It is in the work
machine's Settings on the desktop and on Android. Candidates already made stay
until they are settled.

## Tests

- a report of a task's worker or leader is looked at once and a session outside any task is not
- a short report is not looked at
- a gate pass after a failure of the same directory is looked at once, and a first pass is not
- the model's answer of nothing makes no candidate
- an answer in another shape makes no candidate
- a candidate with the title or words of one its project holds is not made again
- the same report or recovery makes no second candidate
- nothing is looked at while lessons are off or the usage guard would hold the model's account
- what the model is given is bounded and given as data
- the model is the dictation one, else the suggestions one, else the default profile's small one
- pending candidates are grouped by project in Catch Up and stay through an acknowledgment
- approving appends to the project memo and makes it the first time
- approving appends to a note of the default vault and refuses without one
- approving appends to the bot's memory and refuses while it is tidied or without a bot
- an approval takes the edited title, lesson and place
- dismissing writes nothing and settles the candidate
- a settled candidate is refused as gone
- an empty or overlong edit is refused and leaves the candidate pending
- a database from before lessons gains them
- catch_up_lists_a_lesson_and_opens_it_to_edit
- an_approved_lesson_leaves_catch_up
- lessonsSettleFromCatchUpAndLeaveTheList
