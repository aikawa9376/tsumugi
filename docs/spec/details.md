# The details panel

The details panel tells about what the content's focused window shows, and the
worktree it is in ([content](content.md)). It follows the focus from window to
window and from tab to tab, including tabs shown by moving the cursor in Tree
or Agents while the keys stay in that section. With nothing open in a
worktree, it still tells of that worktree: its change, its branch's pull
request, its changes and its log. With no worktree either, it tells of the
machine shown, and while a pull request's or an issue's row is selected, of
that
([tree](tree.md)). A window showing an image a
session's console drew is described as that session, and one showing a file
in the worktree already described keeps the session described before.
While the keys are in Tree or Agents, the panel follows the cursor too, once it rests: on
a local issue or task, Overview shows the issue, its dependencies and attempts.
It begins with how the issue stands and since when, how urgent it is, when it was
saved and last edited, who queued it, its schedule, project and folder, and what
it used. A time is told by the clock and by how long ago it is; one the work host
did not keep, as of an issue from before it kept any, is left out.
You can act on it there or jump to its session. Selecting the session under
a task shows the session itself. Other rows without a window describe their worktree.
On a repository or worktree row, the default Overview identifies the checkout,
how its branch stands and what runs and listens there. Tabs dedicated to a
session stay out of view until you return to it. Moving into Details keeps
that selection until you focus the console or prompt or switch content tabs.
Actions in Details apply to the worktree on the machine the panel describes.
A confirmation or prompt keeps that target even if the selection moves.

The panel is made of [components](#components), each one piece of what it can
tell. They are arranged into tabs, and into a foot shown under every tab, once
for each thing the panel describes: what a window shows, a project, a bot, a machine, and a
pull request or issue. Tsumugi comes with an arrangement of its own, and you
can make your own ([below](#arranging-the-panel)). Each subject comes
back to the tab it was last left on. Clicking a tab shows it; `1` to `9`, in
the panel, count only visible tabs ([keys](keys.md)). A tab drawn by its
icon alone names itself, with those keys, under the pointer, and tabs wider
than the panel scroll, the one shown kept in sight. With a single tab, no
tabs are drawn.

Elapsed and relative times stay current while you read a list or a row
opened from it. Reopening the panel shows the time that has passed while
it was closed.

As Tsumugi comes, a window's panel has the tabs Overview (readiness, the session, its
change, the branch's pull request, the three newest trees of its timeline,
what runs for it, the ports it listens on, its schedules), Code (changes, log and
turn snapshots), Timeline, Conversation (prompts,
messages, subagents and sessions) and Resources (pinned resources, files,
links, artifacts and images) and History (the conversations kept in the
worktree), over a foot of the machine's load, the conversation's context and
the account's limits. Status shows the connection, waiting changes, ports and
profiles over the machine meters. A GitHub pull request or issue has the tabs Overview (it and
its buttons) and Conversation, with Files for pull requests only, over a
foot of its checks.

Tabs hide when all their components are known to be empty or inapplicable
and return as soon as they have something to show. This keeps Code out of
view outside Git, Timeline until the first entry, and Conversation and
Resources while empty. The first tab (normally Overview) and Status stay
available, as does History for a session in a worktree. The open tab stays in place as
others come and go. If it disappears, the panel returns to the first tab.
Settings always lists the full arrangement.

The Overview of a bot or its Home Chat previews the last reply before
[a switch](bots.md#switching-a-home-chat), with its time and whether a tidy
prompted the switch. Expand it to read the whole reply and open the
ended session's summary without starting another agent.

## Components

- **bot** starts a Home Chat and opens the bot editor. **bot-setup**,
  **bot-files**, **bot-connectors** and **bot-schedules** show its configuration,
  instructions and skills, services and planned work. **history** covers its home.

- **project** shows the name, description, folder and status and opens the
  project editor. **project-sessions**, **project-tasks**,
  **project-repositories** and **project-bots** lead to the corresponding
  work. **project-reports** lists the reports of the project's scheduled runs. In a project, **ports** and **pinned** cover that project.

What only a window shows can be placed only where a window is described; what
is of a machine, anywhere, where it is of the machine of the row
described or else of the one shown; and a pull request or issue where a
window or such a row is described.

- **session** — the session's name, its state as the tree marks it
  ([state tones](sessions.md#state-tones)), any unfinished Git operation, and
  on one line its agent's mark, the latest model and the reasoning effort. A
  long model name is cut short before the effort is; in a very narrow panel the
  effort goes below. Here and in
  session details on the phone, the latest effort reported by Codex, Claude
  Code or Antigravity takes precedence. Otherwise the launch effort is shown
  when known, until the conversation changes models. A session waiting on
  the user or failed shows, beside its state, what its program said of why. Input
  sent through Tsumugi includes answers to approvals and choices; its latest
  time stays with the running session when the window closes. Expand About
  to see start and input times, Auto-nudge, setup, usage, conversation ID and
  where the session runs. About shows the checkout, branch and comparison
  with its base, the remote machine if any, and the session that opened it.
  A task leader or Home Chat shows its bot in the title and gives the bot's
  name in About if it differs from the session name. Each directory appears
  once, with your local home written as `~`. Hovering or copying a path
  gives its full name. About starts folded unless `folded = false` is set.
  Its open state follows you between sessions.
- **change** — the change the worktree is on: its description's first line
  and how many files it changes; a click on it shows the tab that holds
  **changes**.
- **section** — a heading of your own over what follows it.
- **timeline** — the task trees the session's agent recorded of its work
  ([below](#the-timeline)). Each tree folds on its own; `shown` is how many
  of the newest it shows before a row that shows them all. Without a tree it
  takes no room beside other components.
- **running** — what works for the session right now: the subagents still at
  work, its live work processes, and the sessions tied to it that still run.
- **processes** — its live work processes alone.
- **ports** — the web servers among the TCP ports its work processes listen
  on, each by its port, the process that listens and that process's ID, as
  read on the machine the session runs on. Only the session's own processes
  are counted, so another worktree's servers are never listed. A port opens in
  the default browser
  when the session runs on this computer, copies its address as the work
  machine itself reaches it, and is stopped by killing the process that
  listens, as a process of **processes** is. A port of a work machine is
  opened through a forward: this computer listens on a port of its own
  loopback and carries each connection over the paired connection to the work
  machine's loopback, so `localhost` there is never taken for `localhost`
  here. Forwards end with the connection to the work machine, and none opens
  a port on the work machine's network. A port that does not answer HTTP when
  it is first read is left out until it listens anew. Status and a project
  list every port, web server or not, and those of the terminals beside those
  of the sessions: a shell, a saved command or a terminal an agent started.
  A project's terminals are those that run in its directories and those its
  sessions started. The ports of a terminal go once its program has ended. It
  lists nothing where nothing listens.
- **schedules** — what will wake the session: the schedules aimed at it, its
  one-time wake-ups among them, and, when it is a bot's Home Chat, every
  schedule of that bot, memory tidy included. A working directory's queue is
  not listed, and a session with none shows nothing. Failed and waiting ones
  come first, then the enabled ones by their next run, then the paused ones by
  name. Folded, the heading counts them and says how many failed or wait, or
  else when the next one runs. A row says when it runs next, or that it is
  paused or waiting; its tip says what kind it is, when and in which time zone
  it runs, what went wrong and the start of the prompt. Opening a bot's row
  edits the bot; any other opens the schedules of the local issues sheet. A
  one-time wake also has a button, and a right click, that cancel it after
  asking. **bot-schedules** lists a bot's the same way. A layout saved before
  this component existed does not gain it; add it in Settings.
- **about** — a standalone group for older layouts without **session**.
  When both occur in a session layout, reading it drops **about** and
  carries its explicit open default over to **session** if unset. Reading
  leaves the file untouched. The group includes the whole conversation’s
  recorded consumption, its prompt and tool call counts, the profile and the
  login it started from, the workspace and the worktree, and the
  conversation's ID. Copying a fact copies its value. What was not reported
  is left out.
- **sessions** — the other sessions the session worked with: the one that
  opened it and those it opened
  ([sessions that open sessions](opening-sessions.md)) while they run, then
  those it messaged or heard from through Tsumugi, ended ones included,
  newest first, each saying how the two are tied.
- **messages** — the messages it sent and received through Tsumugi, newest
  first, each with who sent it to whom; opening one shows it whole. A message
  stays listed after the sessions on both ends have ended.
- **subagents** — the direct children of a Claude Code, Codex or Antigravity session,
  those still at work, the latest first, then the few that ended last, each
  showing its standing and, where recorded, its assignment, kind and duration.
  OpenCode, Pi and Cursor sessions do not list subagents.
- **artifacts**, **images**, **links** and **files** — what the session's
  conversation brought up, newest first, for Claude Code, Codex, Pi and
  OpenCode alike: the claude.ai artifacts, the images, the other web
  addresses, and the files it wrote or edited, read, or named in a reply
  where such a file exists, each saying how the session came across it. An
  address inside a file it wrote, read or searched is the file's, not
  brought up. The images are those the session's console drew and the image
  files it came across that still exist, together, each beside a small
  picture of it.
- **pinned** — the paths and addresses you keep in the project of what the
  window shows, as its resources ([resources](resources.md)), in the order
  they were kept, each by its title and its note or where it points. Opening
  one shows it in the content, and a path can be revealed or copied like a
  file. Resources, memos among them, can be kept, edited and removed from here
  ([resources](resources.md#keeping-and-opening-them)). It lists nothing where
  the project keeps none; its right-click menu still offers to add one.
- **prompts** — what was said to the session in its turns, newest first, for
  Claude Code, Codex, Pi and OpenCode alike, each with how long ago; opening
  one shows it whole, and copying it copies its text. What Tsumugi or the
  agent put into a turn, as a command's output, is not a prompt.
- **readiness** — whether the branch or task is ready to merge, with a
  summary of the blockers and warnings found by the checks below it. Red
  marks a blocker, yellow a warning and green a check that passed. Each
  check is shown when its source is available.
  - Uncommitted and untracked files are a warning. An unfinished Git
    operation or a file in conflict is a blocker. Commits behind the
    branch's base are a warning. These rows show the tab with **changes**.
  - The [central gate](gate.md) is shown for repositories with a gate set.
    It reports the latest run for the current HEAD. Failure is a blocker.
    Never run is a warning. Queued and running are pending: not ready, but
    drawn as work in progress (blue) because nothing is asked of you. A
    failure opens the Gate terminal when it still holds the run's output.
  - The open pull request's GitHub checks are a blocker if any failed and
    pending (blue, as work in progress) while any remain. Failed checks open their logs as
    **github-checks** does.
  - Open local review comments and unresolved GitHub review threads are
    warnings. The local count includes comments that were sent or are
    outdated and excludes agent notes. The GitHub count is shown when all
    review threads can be read from the pull request. These rows open the
    corresponding [diff review](review.md).
  - A task folder counts the worktrees in it with commits ahead of their
    bases. They are a warning. The row opens Cleanup for the repository of
    the first worktree with commits to merge.
  - The window reads the checks every 3 seconds, and every time a read
    leaves them as they were it waits twice as long, up to 12 seconds. A
    change in them, or a read that follows a failed one, brings back the 3
    seconds. A read that fails keeps showing the checks last read and never
    clears them.
  - The phone's Android app shows the same readiness
    ([mobile readiness](work-protocol.md#mobile-readiness)). The rows, texts,
    tones and summary come from the one judgement the window uses, and a
    check that cannot be read, or has no source (no gate, no open pull
    request), is not drawn here and is never drawn as passed there.
- **changes** — where the branch stands, then the first line of the HEAD
  commit's message in Git, which unfolds to the whole message, and the files
  the worktree changes, each with what is staged of it and what is not
  ([below](#changes)).
  Opening a file shows its diff, which you can comment on ([review](review.md)).
- **log** — the changes that lead to the worktree, drawn as a graph: each
  change is joined by lines to its parents, so forks and merges show. A line
  running off the end leads to a change not listed. Opening a change lists
  the files it changed, and opening one of those shows its diff in that
  change. What can be done with a commit is [below](#log).
- **history** — the conversations the agents kept in the worktree the panel
  describes, the newest first, each by its title with its agent and how long
  ago it was last talked in, and under it what the agent last said, which is
  how it ended. A conversation a session of this machine holds says so.
  Opening one resumes it in a new session as
  [Resume Conversation](sessions.md#resuming-a-past-conversation) does, or
  shows the session that holds it; copying one copies the line that resumes it
  in a terminal. It lists what the agents kept, so it holds for conversations
  that ran outside Tsumugi too, and a conversation whose file cannot be read
  is listed without how it ended.
- **context** — how full the focused session's conversation is
  ([below](#usage)).
- **session-limit**, **week-limit** and **model-limits** — the limits of
  the account of the focused window's agent: the one that resets within
  hours, the one of the week, and the rest, such as a model's own of the
  week ([below](#usage)).
- **cpu**, **gpu**, **memory** and **storage** — the machine's meter of each
  ([below](#usage)).
- **host-processes** — short-lived commands the work host launches, by kind.
- **environment** — how the machine's connection stands, when it last worked,
  its address and key, and what went wrong.
- **environment-waiting** — the changes sent to it whose outcome the user has to
  settle, and the drafts saved from them
  ([remote hosts](remote-execution.md#changes-across-a-lost-connection)).
- **environment-retry**, **environment-pair** and **environment-settings** — buttons
  that try its connection again, while that can be done, pair with it again,
  and open Settings on it.
- **profiles** — each agent profile of the machine whose program is
  found there, with its agent's icon, whether it is the default, whether its
  login is logged in, as that machine says, by a check or else in words, and, for an agent whose account has
  usage limits, what is left of the limits shown for that profile with a link
  to the agent's usage page, the login nearest its shown limits first. A
  login that is logged out, whose usage could not be read or that is set not
  to poll says so in place of numbers ([below](#usage)). A paired phone can
  [sign in to a supported profile](android.md#agent-sign-in) on this machine.
- **github** — the pull request or issue selected, or, of what a window shows,
  the pull request open for the branch its worktree has checked out, as last
  read: its title, a click on which opens it in Tsumugi as **github-show**
  does, where it is on GitHub, who opened it and when it was last updated, its
  labels, assignees and milestone, and of a pull request its branches, how
  much it changes, how its review stands and who it awaits, and how many of
  its checks passed, failed or still run, naming those that failed, each
  opening its log as **github-checks** does, else its checks on GitHub.
  For the selected item, the overview previews its description and shows
  merge readiness and outstanding review threads for a pull request.
- **github-conversation**, **github-files** and **github-checks** — what was
  said on it in Markdown, including where review comments apply; the
  files a pull request changes, with their line counts and viewed status,
  each opening the pull request in Tsumugi; and its checks, those that failed first,
  each opening where it tells more, or, where it failed or runs in GitHub
  Actions, its log ([tree](tree.md#reading-a-checks-log)).
- **github-show**, **github-open** and **github-start** — buttons that open
  it in Tsumugi, open it on GitHub and start a session on it, as its row's
  keys do ([tree](tree.md)).

A value of a table, as the session's, the machine's or a pull request's,
is copied by the button shown while the pointer is over it.

A shell or a draft has no conversation, and what is read of one shows
nothing for it. A component that lists rows lists them under a line that
says what they come to, how many and the first of them, which folds and
unfolds them; one alone in its tab lists them without it.

### Readiness tests

- readiness is a window component and appears first in the default Overview
- unread checks leave no rows, and a fully clear checklist says it is ready
- tracked changes, untracked files and commits behind the base warn
- unfinished operations and conflicting files block
- the latest gate verdict belongs to the repository and commit that ran
- a rerun takes precedence over the preceding verdict while it is active
- failed checks take precedence over pending checks in the pull request summary
- a queued or running gate and pending GitHub checks are pending, drawn blue with the in-progress icon and counted as "pending", not as warnings; a never-run gate stays a warning
- a summary of pending rows alone is pending ("1 pending"); with a warning or a blocker it is that tone and counts the pending rows after them
- unresolved comments and unmerged task worktrees warn
- an idle worktree that belongs to the task counts even when hidden from the tree
- GitHub review counts appear only for a complete list of threads
- the report the phone is sent judges the same facts into the same rows, texts, tones and summary as the window
- a check without a source is not a row in the window and carries no tone and no count in the report
- a failed read keeps the checks last read on show, and before any read leaves nothing drawn
- reads that find the checks unchanged are spaced further apart, step by step, up to a limit
- a change in the checks, or a read that follows a failed one, brings back the first spacing

## Changes

Git lists files even when a name contains invalid UTF-8. Tsumugi shows
replacement characters for those bytes and refuses to stage, unstage or
discard a file by that displayed name, including any other file with the
same spelling.

A row of **changes** says what is staged of its file and what is not, in two
letters as Git does: the index's, then the worktree's. With the keys in the
panel, the selected row's file is staged, unstaged or discarded, and every
change is staged at once ([keys](keys.md)). Staging a file with unstaged
changes, or an untracked or deleted one, puts it in the index; staging one
that is only staged takes it out. A renamed file is one change, staged,
unstaged or discarded with the file it came from. A file in conflict can be
staged, which marks it resolved, and can neither be unstaged nor discarded.

Discarding asks first, because what it loses cannot be had back: a tracked
file goes back to the last commit, staged or not, and an untracked or newly
staged file is deleted. Nothing in the panel discards without that answer.

`c` writes the message of a commit in the prompt: sending it commits what is
staged, and leaving the prompt gives the commit up. A hook or Git refusing
the commit says why with what it printed, and the message stays in the
prompt to be sent again. `C` writes a commit that replaces the last one,
starting from its message. Pull and push work the branch's upstream, and a
first push sets it; a force push overwrites the remote's branch only if
nobody else pushed to it since it was fetched. An amend and a force push ask
first, like a discard.

`R` writes a pull request for the branch in the prompt: its first line is the
title and the lines after it are the body, and above them a `Base:` line
names the branch it merges into, left empty for the repository's default, and
a `Draft:` line says yes or no. It starts from the last commit's message.
Sending pushes the branch, setting its upstream, and opens the pull request
with `gh`, then shows it in a tab of its own ([tree](tree.md)); leaving the
prompt gives it up, sending nothing. A branch that has a pull request open
already is not written one. A push Git refuses, a `gh` that is not installed
or not logged in, and a pull request GitHub refuses fail with their own
words, create nothing the failure came before, and leave the text in the
prompt to be sent again. `A` asks an agent to draft the title and body, and
`M` the message of a commit, each put in the prompt to read and edit before it
is sent ([AI actions](ai-actions.md)). Once the pull request is open, the
pull request is answered and reviewed from its tab
([tree](tree.md#writing-on-a-pull-request-or-an-issue)).

These work wherever the work host runs, and name each file by its path as it
is, whatever characters it holds. When Git refuses, the panel says why.

## Branch and conflicts

**Changes** also says where the branch stands: the branch checked out, or the
commit when none is, the base it is compared with, how many commits it is
ahead of the base and behind it, and the lines it added and took out since the
two parted. Under the working copy's changes, **Committed on Branch** lists the
files the branch committed since then, each opening its diff. What is only
edited in the worktree is not counted there.

The base is the one chosen for the branch, else the branch or commit the
worktree was made from, else the branch the main checkout has checked out,
else the default branch of `origin`, else `main` or `master`. Every place that
shows or hands on a worktree's change, the diff tabs and guides, a phone's
review, a pull request draft and the merge, uses that same base. The main
checkout, with none chosen, has no base to be ahead of: what it shows as its
change is its uncommitted changes alone, so commits it has not pushed are not
taken for a change. `b` writes the base in the prompt, and sending chooses it;
an empty prompt goes back to where the worktree was made from, else the one
found. A base that is not a commit of the repository is refused. The choice is kept in the repository's own
Git configuration, as `branch.<name>.tsumugiBase`, and so is read from a
worktree wherever it is made. When the branch cannot be compared, because no
base is found or the one named does not exist, because the branch has no
commit, or because it and the base share none, as in a clone too shallow to
reach where they parted, the panel says why in place of numbers and lists
nothing as committed.

### Base tests

- A choice is compared with before where the worktree was made from.
- A worktree made from a branch is compared with that branch, and still is
  after the branch moves on or the worktree is rebased.
- A worktree made from a commit, or from a detached checkout, is compared with
  that commit.
- A worktree made from a remote's branch is compared with it.
- Clearing the choice goes back to where the worktree was made from.
- A worktree with nothing recorded is compared with the branch the main
  checkout has checked out, whatever commits that branch has not pushed.
- A branch the worktree was made from that is gone leaves the next in order.
- The main checkout with none chosen shows its uncommitted changes alone, and
  with one chosen shows against it.
- The remote's default branch is the base only where nothing before it names
  one.
- A review, a guide, a pull request draft and the merge read the same base.

A merge, rebase, cherry-pick or revert that Git has not finished shows above
the changes, with how many files it waits on. Its files in conflict are marked
`U`, and are opened in your Neovim, in Diffview where you have it, with `E`.
`m` goes on with it once every file is resolved and staged, naming those that
are not; a rebase that meets another conflict stops there and says so. `Q`
gives it up after asking, putting the worktree back as it was before it began.
`I` opens a draft in the worktree whose prompt asks an agent to resolve the
files in conflict, and `H`, after a hook refused a commit, one that asks an
agent to fix what it complained of; sending either starts that session
([AI actions](ai-actions.md)).

An operation in progress is never broken by what else the panel does: a pull
and an amend are refused while one is unfinished, and a file in conflict can
be neither unstaged nor discarded.

## Log

Opening a commit shows its message, author when known, date, references
and changed files. Its actions include opening the whole diff in a tab.

A commit of the log, selected or opened, can be copied by its full hash,
opened on GitHub in the browser of the worktree, explained, branched from and
applied elsewhere, from its keys or its right-click menu
([keys](reference/keys.md)). Nothing is written to the repository unless the
user has said so, and the log's own rows stay as they were.

- Explaining opens a draft in the worktree whose prompt names the commit and
  asks an agent to read it with `git show`, treating its words and diff as
  data; sending the draft starts the session.
- A branch is made at the commit from a name written in the prompt, without
  being checked out and without an upstream. A worktree starting at the commit
  is asked for in the new worktree dialog.
- Cherry-picking and reverting ask first and make a commit of their own on the
  branch checked out. A merge commit, and any operation Git has not finished,
  are told instead of asked. A worktree whose changes are in the way, and a
  commit already applied (or already undone), fail with that said, and change
  nothing. A conflict is not a failure: the operation stays in progress to be
  resolved and continued, or aborted, as under
  [branch and conflicts](#branch-and-conflicts).
- A repository with no remote on GitHub says so instead of opening a commit.

## Arranging the panel

The arrangement is this computer's, for every machine, kept with its
other display preferences ([settings](settings.md)) and written in
`settings.toml` as the table `[panel]`
([reference](reference/settings.md#panel)). It holds `session`, `environment`, `project`, `bot`
and `github`, each what the panel shows of that subject; one left out is as
Tsumugi has it, and one given replaces Tsumugi's whole.

```toml
[panel.session]
foot = ["context", { component = "cpu", beside = true }]

[[panel.session.tabs]]
title = "Work"
icon = "info-circle"
components = ["session", "change", "running", "files"]

[[panel.session.tabs]]
title = "Code"
components = [
  "changes",
  { component = "log", folded = true },
  "storage",
]
```

- `tabs` lists the tabs in order, at least one. Each has a `title`, an
  optional `icon` naming one of the icons Tsumugi draws by its name in Tabler,
  and its `components`, top first.
- `foot` lists the components shown under every tab; none when left out.
- A component is written by its name, or as a table with its name in
  `component` and how it shows there: `folded` starts it folded or
  unfolded, `shown` is how many rows it shows before a row that shows them
  all, and `beside` puts it beside the one before it on the same line. A
  section's `title` is what it says; a button's `title` is its label,
  `icon` its icon, none when empty, `icon-only` hides its label, and `tone`
  colours it `plain`, `primary` or `danger`. Unset, a component shows as
  Tsumugi has it.

A component placed where it cannot tell anything, an icon Tsumugi does not
have, or a subject with no tab, is refused as any setting out of form is.

The Settings window arranges it too, under All machines in Details
panel, on a picture of the panel for each subject, drawn as the panel
draws itself with sample content: its tabs, each named and given an icon
picked among the icons, and the foot under its name. The components the
subject can be given are listed beside it, each with what it shows, to be
dragged onto a tab or the foot; one placed is dragged to move it, onto the right of another
to put it beside that one, or taken out. Clicking one sets how it shows.
Tsumugi's arrangement can be put back.

Each tab and foot shows only the meters and gauges placed there.
Meters placed next to each other are drawn together, as are the agent's
gauges; components beside each other share their line among those that show
anything.
A work process is one the session started; the agent and its supporting
runtimes are excluded from both the list and kill targets, while work
processes launched through those runtimes remain available. Processes that
cannot be associated with the session are omitted. On Linux a process
that detached from its parent, or one on a machine that cannot list
children, may take longer to appear. Opening one shows its
command, process ID, parent, memory and working directory. Killing one from
its row or its details opens a confirmation dialog. Confirming verifies that
it is still the same process belonging to the session. A zombie has already
exited and must be reaped by its parent.

Opening a session a component lists shows it, wherever it runs; one that runs no
more is listed by its name and says so. Copying one copies its name.

Each group shows its newest few, five unless the settings say otherwise
([settings](settings.md#settingstoml)), and a row that shows the rest;
opened, it shows them all until the group is folded or Tsumugi runs again.

Under Running and in the opened view a subagent is marked as one, with its
kind where known; under Subagents only the kind is shown.
A subagent is named as the session last summed up a message it sent it, or
by its description or name when there is no summary. Opening one shows what it
was started as, what it was asked, the latest steps it took, and, once it
ended, what it reported, where available. Copying one copies what it was asked.

An image of **images**, opened or clicked, is looked at in the lightbox among
the others ([images in the console](content.md#images-in-the-console)).
Opened in a split or a new tab, by the same actions as a file of the tree
([viewers](content.md#viewers)), an image file opens in the image viewer, and
an image the console drew does too, named for its size. The keys stay in the panel, and the panel stays on the session while one
of its images is shown, so the next one can be picked. An image the console
drew is kept while Tsumugi runs, after the console has let it go, the newest
few of each session; it has no file to copy or reveal, and its window says
so once it is no longer kept.

Opening a link of **artifacts**, **links** or **files** hands it to macOS: an address opens in the
default browser, a file in the app that opens it. A right click on a link
also offers to copy it, its address or its file's path, and on a file to
reveal it in the Finder. A click on a group's heading folds the group under it
or unfolds it, and a group stays folded as other sessions are shown. The list
follows the conversation as it goes on, and to the one `/clear` or `/resume`
moves the session to.

Back goes out one level at a time, to the list the shown row was opened from,
with that row selected. A row opens by its keys or a click; the line above a
row opened names what was opened, and a click on it goes back.

## Usage

The limits follow the agent of the focused window, and the account it is
logged in as: that of the login the session runs in, or, for a draft, that
of the profile it starts from. Each reported limit is a bar of what is used,
with what is left and when it resets. On desktop and Android, **Context** shows
the reported usage and percentage when the window size is known. Without a
reported limit, it shows only the latest model call’s input tokens, including
cached input. Cursor transcripts report no token counts.
Shell and Neovim windows show no account limits or
context utilization.

The usage limits are asked of the session's agent while one of its limits
is in sight, again every few minutes, without starting a conversation or spending any of
them. Those of a machine's profiles are asked the same way, on that
machine, only while **profiles** is in sight. An account without such limits, or an agent that does not answer,
shows none; one that stops answering keeps showing what it last said.
For Claude Code, the context
utilization is asked of the agent the same way, again as the conversation
moves on, without changing or continuing the conversation, and only while
a window has the details open on that session. A context that has not changed
is not told again.
The meters show live CPU, GPU and memory usage for the whole machine and
capacity used on the startup volume, in Shell and Neovim windows too. The
machine is that of the row selected in the tree, or else
of what is shown. A work machine samples only the meters some window shows
of it, and nothing while no window has the details open. A meter that
cannot be read is marked unavailable. The meters have distinct colors; high
usage overrides those colors with a warning. Memory and storage include used
and total capacity. CPU and GPU include hardware information when available.
The GPU meter shows the busiest readable device. On Linux it supports
NVIDIA and AMD graphics and includes video memory usage when available.

A limit that has passed 80% used is marked, in every list that shows it,
and **Show usage left** in Settings chooses whether the limits show what is
left or what is used. Each profile chooses which kinds of account limits the
panel shows for it — the session limit, the weekly limit, and per-model or
other limits ([settings](settings.md#profiles)) — in both **profiles** and a
focused session or draft of that profile; **context** and the link to the
agent's usage page are unaffected, and usage is not asked of a focused window
whose limits in sight are all turned off. A profile whose **Poll usage** is
off is never asked: no window or session of its login asks its agent for its
limits, and its rows say it is not polled. A login that is logged out, and
one whose ask got no answer, are shown as such rather than with the numbers
last read.

A conversation shows its recorded input and output tokens, with cache reads
and writes where the agent reports them. The input total includes both kinds
of cache tokens. An agent that reports no tokens has no consumption figures.
Where the recorded model can be priced, the conversation shows an estimated
cost marked as inferred from the local price table.

The details of a started project task show the [task’s total
consumption](projects.md#tasks) where it could be read.

### Tests

- a conversation lists recorded cache reads and writes within total input
- a priced conversation shows its estimated cost as inferred
- a conversation with an unpriced model shows its tokens and omits cost
- a conversation without token records shows no consumption
- a peer before the consumption feature receives the earlier conversation fields

## Turn errors

Conversation shows a recorded turn failure in the error colour, apart from
tool failures. A short preview opens to the full, copyable diagnostic.
A manual stop alone adds no error. When only the console or a hook knows
the reason, as with Cursor's dialogue-only transcript or a Codex
error sent only as a transient event, consult the console. Conversation does
not guess from the wording of a reply.

### Tests

- a turn error survives the wire and divides work
- a planner error follows partial output
- Claude API messages appear once
- Codex errors exclude manual aborts
- Cursor dialogue gives no failure verdict
- Pi errors exclude aborted replies
- OpenCode errors exclude aborted messages
- a failed idle marker keeps the response body once
- a planner error repeated as content stays beside its calls
- a turn error folds escaped text and copies the original

## Following what is read

The components follow what is read again while they are in sight; one in no
tab, or in a tab not shown, is not read. A row opened that
is gone meanwhile, its file changed no more or its change rewritten out of
existence, is gone back from. Showing another worktree, or another tab,
starts it from its list again.

## The timeline

A session's agent records the plan of a goal that takes several steps as a
tree of tasks, through Tsumugi's own tools
([sessions that open sessions](opening-sessions.md#what-a-session-can-do)),
and marks each task as it starts, finishes or is blocked. It is the same for
Claude Code, Codex, Pi and OpenCode, is kept for as long as the session's
record is, and goes on with the session when it is brought back. A session
whose agent never recorded one has an empty Timeline.

An agent that keeps a plan in a tool of its own need not also call Tsumugi's:
that plan is followed onto the timeline as one tree of its items, with their
statuses, as the agent writes it. Claude Code and OpenCode are followed as each
call ends; Codex and Antigravity as their turn ends or their next model call
begins, from their transcripts. A list the agent writes whole replaces the
tree. Moving an item in that list keeps its history and the time the plan
has taken. An unchanged list changes nothing. A tool that creates, changes
or deletes one item changes that task. An item the agent cancelled or deleted is
not shown, and a plan a subagent keeps is not the session's. Pi has no plan tool
of its own and records only through Tsumugi's. Once a session records
with Tsumugi's own tool, only that is shown: the tree followed so far is
removed, and later calls of the agent's own tool add nothing. A session that
reports how its work ended ([sessions that open sessions](opening-sessions.md#what-a-session-can-do))
has its timeline settled to match: its summary becomes the note of each tree
settled, a success completes every task not completed, and a failure blocks
the tasks in progress and leaves those not started.

The Timeline shows this session's unfinished trees first, followed by any work
below it. Completed trees share a folded group with a count. Open it to review
recent work and show more for older trees. Hover over a card to see the
current or blocked step even when folded.

Each tree is a card: its title, its status, a bar showing the share completed,
how many of its leaf tasks are completed and how long it has taken, until it
was completed or until now. Under the card are its tasks, each step under the
task it is a step of, each with a circular mark showing status and progress.
The newest unfinished tree comes first. A completed tree shows its card alone
until it is unfolded, any other its tasks until it is folded, and a card
opened folds or unfolds it. Opening a task shows what it is for, what came of
it, its share, its weight and its leaf tasks completed, and its history,
newest first: each change with how long ago it was made, the status after it,
the task's share before and after it, and the description and note it set. The
timeline follows what the agent records while it is shown.

### Below the session

A session that opened sessions, or queued tasks, shows a separately labelled
rollup of the work below it, so that the user need not open each one to see how
it stands. It lists the sessions it opened and the tasks it queued, each with
the sessions and tasks below it in turn: a task queued by a bot's Home Chat is
below that bot's current Home Chat whichever session queued it, and shows its
leader's session once it has one, and as a task not started until then. A task
marked done or closed leaves the rollup, and so does a session that ended; a
task that failed or was cancelled stays.
While its issue runs, a task stands running though its leader's turn has ended,
as a leader waiting on its workers does. A session
below the shown one is listed once however it is reached, the rollup goes down
four levels, and of the finished children of one node only the eight newest are
listed, the rest said by a count. A session with nothing below it has no
rollup, and its Timeline is as before.

For several nodes, a summary counts those running, done, not started, blocked,
failed and awaiting the user, over everything listed below the
session and the finished nodes left out of the list, and leaves out what is
zero. It also shows the share of the work completed, with a bar: the average of
the shares of the nodes of the session shown, in which a done node and a
finished one left out count whole. Each node below is a card: its kind, its title, how it stands,
the share completed with a bar, how long it has taken until it ended or until
now, and how many nodes are below it. A task's title is its issue's, a
session's its name. How a node stands is one of:

- running: its session works, or it waits for a message
- awaiting the user: its session waits for an answer, or ended its turn waiting
  for the user's reply
- blocked: its agent marked a task of its own blocked
- not started: a task not started yet, queued or open, or kept back by those it
  follows
- done: it ended well, or its agent recorded all its tasks completed
- failed: it failed, was cancelled or was closed unfinished

A card that is blocked or awaiting the user is marked so that it
stands out from the rest. Running, blocked and awaiting cards start unfolded,
and the others start folded. Only cards with content can unfold. Each shows progress
and the current step as on the session's own timeline. Unfold it to see its
children and the steps of its unfinished trees. Open a step for its history.
The finished children left out of a node are said by a row, "N more finished", that shows no more. A click on a
card's title, or its key, shows the session the card stands for in its own tab
as any session is opened. Where that session has ended, it opens
[its summary](sessions.md#an-ended-session) instead, and a task that has no
session yet cannot be opened.
The rollup follows what happens below the session while it is shown.

Siblings split their parent's share of the work by their weights, so
splitting a task into steps leaves its share as it was. A task without steps
may report a completed percentage; its remaining share has its status, except
that pending work with positive partial progress is in progress. At 100% it is
completed. A blocked task remains blocked while its completed share grows. A
completed task counts whole whatever its steps or reported percentage say. A
tree is completed once every leaf task is, or its top task is; blocked while a
leaf task is blocked; in progress once a leaf task is in progress or
completed; and not started otherwise.

### Tests

- a list of items written whole becomes one tree of tasks with the items' titles and statuses
- the same list written again adds nothing to the history, and an item still in it keeps its history
- an item taken out of a list, or cancelled, leaves the tree, and one added joins it
- an item created, changed or deleted by itself changes only its task
- each agent's own plan tool is read into tasks: Claude Code's todo and task tools, Codex's plan, Antigravity's steps and OpenCode's todos
- a call made inside a subagent changes nothing
- a plan followed from a transcript is read as a turn ends or a model call begins, and one already read is not read twice
- a session that never recorded and whose agent kept a plan has a timeline that is not empty
- the first call of Tsumugi's own tool removes the followed tree, and the agent's own tool then adds nothing
- Tsumugi's own tool refuses a task id of the followed tree
- a report that succeeded completes the tasks in progress and not started, and records its summary on the top task of each tree it settles
- a report that failed blocks the tasks in progress with the summary as their note, and leaves those not started
- a report that is refused changes nothing, and a timeline with nothing unfinished is left as it is
- the timeline settled by a report counts the followed tree and the agent's own tasks alike
- a session's rollup holds the sessions it opened and the tasks it queued, each with what is below it
- a task queued by a bot's Home Chat that ended is below the bot's current Home Chat
- a task not yet led is a not started node of its own, with no session
- a session reached twice, or by a cycle, is listed once
- the rollup stops four levels down
- only the eight newest finished children of a node are listed, the rest counted in the node
- the summary counts the finished nodes left out of the list, and leaves out what is zero
- the summary shows the share of the work completed, averaged over the nodes of the session shown and the finished ones left out
- a node's standing is read from its session's state, its issue's state and its agent's tasks
- a node's share is that of its agent's tasks, and a done node's is whole
- a session with nothing below it has no rollup
- a card whose session ended opens its summary, by its title and by its key
- the rollup is built again only when a journal, a session, a task or a standing below changed
- a rollup that comes out as it was is not sent again
- a running, blocked or awaiting node starts unfolded, and a done or failed one folded
- a card opens the session it stands for, and a task not started opens nothing
- a node, a task and a pull request are drawn in the tones of [state tones](sessions.md#state-tones), and a node not started is idle, not the wait of a session waiting on you
- the session's state in the overview is worded and toned as the session's row in the tree is

## In a git repository

The Code tab opens the diff its cursor is on, in a diff tab or in a
normally configured Neovim on the work machine, from its keys or its
right-click menu: the file or the commit selected, else the row opened, else
what is not committed. A right click on a file or a commit offers that one. Neovim uses the user's diffview.nvim when available, including
command-loaded plugins, and otherwise opens a built-in diff without installing
plugins.

Inline diffs use difft on the work machine when it is available, falling
back to Git's unified diff when it cannot be used. A diff tab draws the line
diff and shows difftastic's view of a file on request. It keeps reading its
repository independently of the details panel and follows the disk.

- Changes lists the files changed in the worktree against its last commit,
  staged or not, and each untracked file. An untracked file's diff shows all
  of it as added.
- Log lists the branch's most recent commits.
- Turn snapshots lists the states of the selected session's worktree.

### Turn snapshots

Turn snapshots in Details show how the selected session's Git worktree looked
after each completed turn that changed its files. The list includes the starting
state once the session has a change to compare. It includes changes you made
yourself, whether or not they are staged. Git ignores are respected for
untracked files. Snapshots last while the session, its task and the worktree
are still in use.

Opening the Turn snapshots heading with the panel's keys focuses its list.
Choose any two points to open their diff. Choose a point and confirm to rewind
the worktree files to it. The session's conversation, Git branch, staging and
stash stay as they were. The files present immediately before the rewind are
kept as another point, which you can rewind to in the same way. If an agent is
still in a turn in that worktree, or applying the snapshot would overwrite an
ignored file or change a nested Git checkout, the host refuses the rewind.

#### Tests

- `a_turn_snapshot_keeps_the_worktree_files_and_leaves_git_state_alone`
- `unchanged_turns_are_skipped_and_two_points_can_be_compared`
- `a_rewind_keeps_an_undo_point_and_can_restore_it`
- `a_rewind_refuses_to_overwrite_ignored_files`
- `turn_snapshot_refs_are_private_to_the_worktree_and_can_be_retired`
- `stopping_a_turn_saves_its_worktree_for_details`
- `a_worktree_with_an_agent_in_a_turn_cannot_be_rewound`
- `a_retired_scope_is_recovered_from_the_store_for_cleanup`
- `turn_snapshots_are_sent_only_to_windows_that_can_read_them`
- `opening_the_turn_snapshots_heading_focuses_the_list`
- `a_snapshot_pair_opens_a_diff_in_the_order_selected`

## Diff tabs

A diff tab shows a change: every file of it, one after another, in one
scroll, beside the list of its files. The list marks the file in sight, and
opening a file there moves the stream to it. The list can be hidden. A change
is one of these:

- the worktree against its branch's base, the default: what the branch
  committed since the two parted, together with what is staged, unstaged and
  untracked; the main checkout, with no base chosen, shows its uncommitted
  changes alone ([base](#branch-and-conflicts));
- the worktree's uncommitted changes alone;
- one commit;
- any two revisions you name, the later read against the earlier.

The tab says which change it shows and against what. From the tab you can
switch to another change, or write two revisions to compare. A revision that
is not a commit of the repository is refused, and the tab keeps what it
showed.

Without leaving the keyboard you can move to the next or previous change,
hunk by hunk across the files, and to the next or previous file
([keys](reference/keys.md)). A move that has nowhere to go says so and stays
where it is. `/` searches the stream. Unchanged lines between hunks are
folded, and a fold opens on request, showing its file whole. Where a
[parser](egui-window.md) tells the parts of the file, the fold names the
functions, types or headings that the hunk below it starts in, the innermost
three at most; outside all of them it names the first two that begin in the
folded lines and counts the rest.

The file the cursor is in opens in your Neovim, as the Code tab opens a diff,
with the cursor on the line it is on, from its key or the right-click menu of
the lines; a right click first puts the cursor on the line clicked. A line
only the old side has stands for the nearest line of the new.

A file's lines are drawn in one column, removed lines above added ones, or in
two, the old beside the new. By default the tab draws two columns where it is
wide enough for them and one where it is not, and switches as it is resized.
In two columns of the Files order the tab is aligned unless you turn it off, by
its `Aligned` button, by `A`, or for every worktree by the setting
`Aligned two-column diff`: each side keeps its own lines together, with no empty
rows to pad the shorter one, and a band across the middle joins each change to
what took its place, or to where lines were added or removed. A comment stands
on the side of the line it is about, and pressing a band moves the cursor to its
change. A line above and one below each change run from one side to the other.
The change the cursor or the pointer is in is drawn stronger, on both sides and
between them. Between two headings the longer side scrolls line for line. The
shorter one follows so that what did not change stands level, never moving back
nor more than twice as fast. One that is taller than the tab begins and ends
with the longer one: it leaves no space above its first line, nor below its last
while it has lines to fill the tab. One that fits the tab stands level instead,
with space above and below it where the longer one has more, but it leaves none
between the top of the tab and its first line: it waits there for what it is
level with next. The sides are level a fifth of the way down the tab, and at
most seven lines, which is also where a line of either side is brought when you
move to it.
With it off, and in Guide and difftastic's view, the shorter side of a change is
padded with empty rows. The lines stop at their first and last without
springing past them.
The words that changed inside a line are marked. In two columns, aligned or not,
added lines are green, removed ones red and lines that took others' place blue,
as are their band and marked words; one column keeps red above green. The
colours are the theme's. Lines of code are written in the
[colours of code](egui-window.md), each side told by its whole file, so that a
hunk that starts inside a comment is coloured as one: only the sign and the
ground then say what was added, removed or replaced, and
the words that changed are bold on a darker ground. A file is read for this
when it comes in sight. Until then, where the file changed meanwhile, is over
256 KB or is not UTF-8, and where the work machine is too old to send it, its
code is plain. With Syntax highlighting off, and in files that are not code,
the whole line is in the colour of its change. Long lines scroll across, or wrap to the width of the
tab on request.

A picture that changed is not read as lines: its two versions, as the change
had them, are drawn side by side, with a divider swiped across them, or with
the old faded over the new. A picture that was added or deleted shows its one
side. A file that is binary, renamed, deleted or too large to show says so in
its place, and breaks nothing: the other files, their comments and the keys
stay as they were.

In what is not committed, a hunk or the lines marked in it can be staged,
unstaged or discarded from the stream, as a file can from
[Changes](#changes); discarding asks first, by its key pressed again. A file
added, deleted, renamed or binary is staged whole from Changes.

How a worktree's diffs are drawn — whether the files are listed, how many
columns, whether they are aligned, whether lines wrap and how pictures are
compared — is chosen in any
of its tabs and holds for all of them, and for tabs opened later, while the
window runs. Another worktree keeps its own. Comments and notes on lines stay
pinned to the line diff; none of this moves them ([review](review.md)).

### Guide

The switch above the diff chooses Files or Guide for the worktree. Files
reads the change in file order as usual. Guide reads it in the order of a saved
[review guide](review.md#guided-review). Its list shows sections and their
file and hunk counts and Viewed progress. The diff starts with the guide's
summary. Each section opens with its explanation and contains only the hunks
it names, drawn with the same line diff. Glue and test sections start folded.
Changes the guide leaves out appear at the end.

Comments, agent notes, Viewed, line staging and opening a line in Neovim work
on the same files and lines in either mode. Where there is no guide, Guide
offers Generate guide. A stale guide offers regeneration and keeps the
summary and explanations available while marking the files that changed.

#### Tests

- Files and Guide show the same change in their own order.
- Each guide section shows its own hunks with their original line numbers.
- Glue and test sections start folded and can be opened.
- Section progress follows the viewed marks of its files.
- A comment or note is drawn on the same line in either mode.
- The same line can be staged or opened in Neovim from either mode.
- A missing guide offers generation and a stale guide offers regeneration.

## Keys

In a list, `j` and `k` move, `gg` and `G` go to the first and the last row,
`Enter` or `l` opens the selected row, and `h`, `Escape` or `Backspace` go
back. Over the rows of the components in sight, the same keys move over
their headings and rows and open a link, an image, a message, a process, a
subagent, a file changed or a change of the log; on a
heading, `Enter` or `l` folds or unfolds its group, the keys that go back fold
the group of what is selected, and `y` copies the selected row. In a row
opened, the keys that go back go back to its tab. In Timeline, a tree's card
folds and unfolds as a heading does, `Enter` or `o` on a node of the rollup
opens its session, or folds and unfolds it when it has none, the keys that go
back from a node fold it, or unfold it when it is folded, and from a task fold
its tree. In a diff or a row
opened, `j`, `k`, `gg` and `G` scroll, and in every tab `Ctrl+d` and
`Ctrl+u` scroll by half a page.

## Bot details

An idle bot without a Home Chat shows its setup, files, connectors, schedules
and earlier conversations in Details. Start its chat or edit the bot there.
A running Home Chat keeps its session details and offers direct access to the
bot editor, SOUL.md and MEMORY.md. Editing a bot or project from Details
opens the displayed item without moving focus to the sidebar.
A Home Chat outside Git shows no change and no merge readiness, and the tab of
its code says once that the directory is no Git repository.

## Project overview

Project headings and resources show project details; a member repository's
row shows its checkout.
Folded lists summarize sessions, tasks, repositories, bots, ports and pinned
resources. You can manage resources even without a running session. A list
with nothing in it, such as the repositories of a project that has none, is
left out.

**Reports** lists the project's [reports](schedules.md#reports), the newest
first, each with when it was written and whether it is unread. Folded, it says
how many there are and names the newest. A project without reports shows no
such list. Opening one shows it as a rendered document in a sheet, with its
bot, when it was written, and a way to the session or the issue it came from.

## Status

The last tab gives access to environment health, accounts and machine meters
from any selection. Listening ports identify their session or terminal and
support opening, copying the address and stopping the owning process. Older
layouts with a separate Profiles tab show those accounts in a foldable section
of Status.

Status shows command counts for the last minute and since host startup.
It warns of frequent launches after a full minute without active sessions.
Interactive terminals and user commands are excluded from the counts. On
Unix the separate CPU total covers all children the host has reaped since
startup. Closing Details stops sampling without interrupting the counts.

## Tests

- recent launches expire after sixty seconds but totals remain
- frequent launches warn only after a full idle minute
- host processes can be watched without hardware meters
- Codex and Antigravity list direct children and refresh their steps between parent turns
- legacy profiles tabs merge into Status once
- profiles toggle from their configured fold
- a login that stands is a check alone and any other says so in words
- sidebar details keep the subject of each row
- details keep the sidebar selection until content takes focus
- bot files include only skills with an entry point
- a project without repositories lists no repositories in its overview
- merge readiness is of a repository or a task's folder and of no other directory
- Status keeps the listener owner when another session is selected
- bot layouts round trip alongside legacy Status tabs
- bot history follows its home until Status opens
- project layouts round trip alongside legacy Status tabs
- a project lists its own reports newest first and none when it has none
- folded reports name the newest and say how many are unread
- a report opens in its sheet by a click and by Enter, and closes with Escape
- Status lists the ports of running terminals beside those of sessions
- a project lists the ports of the terminals in it and of those its sessions opened
- a terminal's program is its own work but a session's agent is not
- a window that lists every port has the running terminals read too
- stopping a port kills the process that listens on it
- a server in a terminal is listed in its worktree until it is killed
- a project requests ports while its overview is visible
- status subscribes to all ports only while selected
- web servers go to a window on a session and every port to one that lists them all
- only ports that answer with an HTTP status are web
- a session lists its own and its bot's schedules in order
- a row ends with when it runs or why not
- only a one-time wake can be cancelled
- the summary says what is wrong before what is next
- a port is asked once while the same process listens
- a port another process takes or that listens anew is asked again
- a slow server is listed once it answers without being asked again

- nothing is sampled while no window shows the details
- every resource some window shows is sampled, and the host's own settings
  stand for a window that does not say
- the machine is not looked at every beat while nothing is sampled
- the times shown are told again every 2 seconds while one is told in
  seconds, and every 30 seconds otherwise
- no session is asked its context while no window has the details open, and
  a session whose agent cannot be asked is never asked
- a context that has not changed is not told again, and one whose value or
  conversation changed is
- conversations shown together are each asked at their own pace
- the longer side of an aligned diff scrolls line for line and the shorter,
  where it fills the tab, leaves no room at its ends
- a shorter side that fits the tab is level with what did not change, also where
  lines were added above it, and what several changes near each other leave
  between them is level in turn
- a shorter side that fits the tab leaves no space between the top of the tab and
  its first line, also beside a long addition
- what did not change is level between changes that even out
- scrolling an aligned diff moves no side back nor more than twice as fast
- a long shorter side ends with the longer one at the end of the tab
- a line of either side of an aligned diff is scrolled into view
- lines that took others' place are told from added and removed ones
- a fold names the innermost three parts of the file its hunk starts in, or what
  begins in the folded lines, and nothing for a file that changed since
