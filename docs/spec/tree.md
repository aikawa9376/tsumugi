# The tree

Every row at the top of the tree is a [project](projects.md): one the user
named, with its Tasks, Bots, Repositories if it has any, Resources and Issues, or a
repository or directory no project names, listed as a project of its own
with what runs in it straight under it ([details](sessions.md)). Projects are
not divided by [machine](remote-execution.md#machines): a project's
repositories can be on this computer or any work machine paired with it, and
no machine has a row of its own. Below the tree, Add Project makes a new
project ([projects](projects.md#projects)).
Sessions started outside Tsumugi are not listed; their conversations can be
resumed in Tsumugi ([resuming](sessions.md#resuming-a-past-conversation)).

While the tree is quiet, Tsumugi reuses recent Claude Code and Git readings.
It still checks for changes in session state as often as when work is under
way. In idle worktrees, counts of edited lines, file marks and warnings about
shared task edits update less often. A manual
refresh asks for fresh readings.

The sidebar's Agents tab offers a separate view of session states and the
parents that started them, without unfolding directories
([the agents panel](agents-panel.md)).

## How a row reads

Every row starts with one mark of the same width, after its indent: an arrow
or the icon of its kind, how its work stands, or a small dot where there is
nothing to say, fainter for what was never started. Names at one depth start
together, under hairlines that show what sits under what. A session or a task
that works, waits for you or failed takes two lines: its name, how long it has
worked and its state, then what runs it and where, or who started it. Every
other row stays one line. A heading that holds nothing is faint and folded,
and the cursor still reaches it.

## Active only

The button beside the filter leaves only what needs watching: the bots, tasks
and sessions that work, wait for you or failed, each under its project, or
under the folder it runs in where no project names it. A session or a bot
that only started such work stays above it. The filter searches what is left,
and folding there does not change how the whole tree is folded. A row under
the cursor or in the focused window stays after its work ends, until the
cursor leaves it. The terminal in the focused window stays visible too.
The choice is kept for the next run of the window, and at
first the whole tree is listed.

## Projects

A project's row summarizes the project's sessions, terminals and Neovims and
how they stand, folded or open, across all its work even while the tree is
filtered. Its menu holds what is done to the project: a new session or task,
adding a repository, its sheet, folding, and muting its notifications
([muting](notices.md#outside-the-window)). A project of one repository no
project names offers making a project of it.

A repository of a named project is listed under its Repositories heading
whether anything runs there or not, and a repository in two projects is
listed under both, with what runs in it under each. Its row stands for its
main checkout: it names the branch checked out there, and lists that
checkout's files and what runs in it straight under it, counting nothing
else. Each other worktree of it is listed beside it, as a row of its own
named by its branch, with its own files and what runs in it. A worktree
in a task's folder and everything running there appear under that task
alone while Tasks lists it, even during sync into the main checkout.
Otherwise the worktree stays with its repository.
The task groups work in its folder by kind; each of its worktrees holds its
own files and groups the work running there by kind. These groups and
worktrees fold like those of a repository.
What no project names is listed as a project of its own, by the repository or
directory it runs in. A repository taken out of its last project is listed as
a project of its own again while it is kept in the tree
([below](#workspaces-and-worktrees)); one added to a project leaves its own.

A session's row is marked as every window marks a session
([how a session is marked](sessions.md#how-a-session-is-marked)); the rows of
the Agents panel, the tabs, the strips of the windows and the board's cards
and the counts beside the headings agree with it. A bot's row stands for its Home Chat while the bot has just one: the row
carries the session's code, state mark, unread bold and badges, opens it, and
offers the session's own actions beside the bot's (restart, mark as unread,
stop), so the same name is not listed twice. A bot with several Home Chats
lists each under its row as "Home Chat" with its code, and one with none
starts a Home Chat when opened
([the Home Chat](bots.md#home-chat)).

The rows of a project's tasks and issues keep the title first. How the work
stands is the mark before the number, told by its shape and colour (open,
queued, starting or running, waiting, done, failed, closed) and in words by
its tip, never as words in the row; the colours are those of
[state tones](sessions.md#state-tones). A task is marked waiting, amber, only
while its leader waits on you; one that ended keeps the mark of how it ended
whatever it left behind. What follows the title is a few small
marks that give way before the title does: a priority that is not normal, up
for high and down for low; a chain with how many issues it still waits for,
whose titles its tip names; and, on a task, the bot that leads it, whose tip
also names the session that requested the task when one did, and says nothing
more when that is the bot that leads it, and a branch for worktrees it left
unmerged or a folder for those it left for another reason, whose tip names them
and why. A session's row has the
same mark, worded "Runs as" and the bot's name, for a task's leader, a
bot's Home Chat or a session explicitly started as that bot. A task is one row, under its
project's Tasks, and is not listed again under the bot that requested it
([the agents panel](agents-panel.md#tasks-under-the-session-that-queued-them)). A local
issue says it is local by a mark only where the repository's GitHub issues are
listed beside it, not inside a project. The buttons that start an issue and
take it off the list show while the pointer is on the row or the row is
selected.

A row of work on a machine other than this computer is marked with the
machine's mark, and names the machine when the pointer rests on it. While
the machine cannot be reached, the mark says so, with how old its work is.

## Workspaces and worktrees

A **workspace** is where sessions and the shells you open in Tsumugi run,
listed under a project:

- a repository of the project, holding every session and shell that runs
  in its main checkout, and each of its other worktrees not a task's,
  beside it ([projects](#projects));
- as a project of its own, a repository no project names, holding every
  session and shell that runs in any of its worktrees or in a directory
  below one;
- Scratch, a project of its own, holding every session and shell that runs
  in the scratch folder or below it ([scratch sessions](#scratch-sessions)),
  listed after the other projects;
- as a project of its own, otherwise the directory outside git a session
  or a shell runs in.

Inside a git workspace, each worktree where something runs has a row of its
own; a worktree where only shells or Neovim run is listed for them. A
workspace where everything runs in its main checkout shows that checkout's
contents straight under it, with no worktree row; one outside git always does.
A workspace where no session or terminal runs starts folded; once you fold or
unfold it, it stays as you left it.

The top-level rows, each project's and each workspace's outside a project,
also fold together. `z O` keeps open only the one the cursor is listed under,
unfolding it, and folds every other; the cursor stays where it is. `z M`
folds them all and leaves the cursor on the row of the one it was under.
`z R` unfolds them all. What is under those rows keeps its own folds. With
the cursor on a row under none of them, as one waiting on you, `z O` does as
`z M`. A row the filter leaves out keeps its fold.

A worktree's files sit under its Files heading, and what runs in it under
Sessions, Terminals and Neovim: agent sessions, shells and commands, and
Neovim are listed and counted separately. Every heading but Files is listed
only while it holds a row: a worktree where no Neovim runs has no Neovim
heading until one is started from its `+`. A Neovim started on a file is
represented by that file's row. Under a bot, the tree lists terminals and
Neovims started in its home or any subfolder, including editors opened on
a file. Closing a tab leaves its running terminal accessible there.
A terminal whose program reports how it stands, as a session's does
([how a session stands](sessions.md#how-a-session-stands)), is marked with
that state as a session is, done until it is viewed; one whose program
reports nothing carries no such mark. A heading folds, and the row of one for
what runs counts what it holds and shows how that work stands, folded too.
Workspace and worktree rows summarize the work they hold without opening them.
A row of what is unread, and the rows that hold it, are drawn bold
([unread sessions](sessions.md#unread-sessions)); a workspace, worktree or project
whose notifications are muted is marked
([muting](notices.md#outside-the-window)).
Where a workspace has no worktree row, the headings are its checkout's.

The browser pages opened in a worktree are listed under its Browser heading
([browsing](content.md#browsing)), each by the site it shows. They are not
counted among what runs. A worktree or directory with a page open stays listed
while nothing runs in it, so its pages can always be found. The pages of a
bot's home are listed under the bot's row, and those of a project's own folder
straight under the project, each below a Browser heading there. Opening a page
unfolds the way to its row, without moving the cursor.

A workspace no project names that has worktree rows lists, above them, its own Sessions,
Terminals and Neovim: every session and terminal of all its worktrees, so
what runs in the repository is seen without opening each worktree. The
worktree rows start folded, each still holding its own Files, Sessions,
Terminals and Neovim. The row of what a window shows is the one under the
workspace's heading, or, while that is folded, the one under its worktree's.

```text
EC Platform                  ← a named project
├── Tasks
│   └── add-oauth-login      ← a task, with what its work runs
│       ├── lead-oauth
│       └── api              ← the task's worktree of api
├── Bots
│   └── Reviewer             ← a bot; its row is its Home Chat's too
├── Repositories
│   ├── api  main            ← a repository: its main checkout, on main
│   │   ├── Files
│   │   ├── Sessions         ← what runs in the main checkout alone
│   │   │   └── implement
│   │   ├── Terminals
│   │   │   └── $ dev-server
│   │   ├── Pull Requests    ← what is open on GitHub, folded until opened
│   │   └── Issues
│   ├── api · feat/oauth     ← another worktree of api, beside it
│   │   ├── Files
│   │   └── Sessions
│   │       └── auth-revamp
│   └── web  ⌂ work-mac      ← on another machine; nothing runs here: folded
├── Resources
│   └── design.md
└── Issues
    └── search-is-slow       ← a task saved, not started
notes                        ← a directory outside git no project names
├── Files
└── Sessions
    └── outline-the-talk
Scratch                      ← every scratch session, straight under it
└── explain-regex-flags
```

A git workspace with a remote on GitHub lists Pull Requests and Issues
after the rows of what runs in it, while `gh` is installed on its work
machine; without `gh` it lists neither. A heading GitHub counts none open
is left out, Issues only while no [local issue](local-issues.md) is under
it either, and comes back once one is opened. Both start folded. Unfolded, each
lists what is open on GitHub, as the login
`gh` uses there sees it, each row by its title and who opened it, a pull
request marked with its [stage](#pull-request-stages) and how its checks
stand, and drawn dim while it is a draft.
What is listed is read again every minute while the heading is open. Each
heading shows how many are open, all GitHub counts and not only those
listed, folded too: that count is read again every few minutes while the
heading is folded, and with its listing while it is open. When
`gh` cannot answer, because it is not logged in or GitHub cannot be reached,
the heading holds one row saying so.

Opening a row shows it in a tab of its own, as GitHub shows its
conversation: its title, how it stands, who opened it and, of a pull
request, the branches it merges; then a card for its body and for every
comment and review that says something, oldest first, each drawn as a
Markdown document is, with the images it shows, those of a private
repository too, and from a work machine too. A pull request's tab shows,
in turn, the files it changes with their diffs and the checks run on its
head, those that failed first. A link in it opens in the browser. The tab takes the viewer's keys, reads it again every minute while
it is shown and whenever the work is read again, and is not kept for the
next run. `g x` on its row or in its tab opens it on GitHub in the browser
instead, from a work machine too.

A pull request opened from the details panel ([details](details.md#changes))
shows in this tab as soon as it exists.

`n` on a row opens a new session on it, its first prompt already naming it
and left to finish and send: an issue's in the repository's checkout, a pull
request's in a new worktree fetched from GitHub: on the pull request's own
branch, tracking the remote's, when it comes from the repository, and at its
head, on a branch named after its number, when it comes from a fork.

Files starts folded. Unfolded, it lists the worktree's files as a
[file tree](#file-trees), hidden files included until they are hidden.
Hidden files and what git ignores are drawn dim; version control metadata is not listed. A file Git sees changed is
marked at the end of its row with the letter Git gives it, and a directory
holding one with a dot. The marks and the listing follow the disk within seconds.
Opening a file shows it in a viewer or in Neovim, by its kind
([viewers](content.md#viewers)), and its row shows the tabs it is shown in.
A file a Neovim started on it has open is drawn brighter than the other
files, whether a window shows that Neovim or not.

A new file or directory is named in place, in the directory selected, the
one the file selected is in, or the worktree from its Files heading, and
made there on the work machine ([keys](reference/keys.md#actions)). A name
with `/` makes the directories it passes through too, and cannot reach
outside the directory it is typed in. What is there already is never
overwritten. What is made is selected once it is listed.

A row of a session, a shell or a Neovim shows the numbers of the content's tabs
it is shown in, and the row of what the focused window shows stands out. An
agent is marked by its icon, whose tip names it and the session's profile. A
session's row of one line leaves it out, the details telling it, unless
**Show the agent in the tree** in Settings asks; a row of two lines marks it on
the second.
Moving the cursor to one of these rows, wherever it is listed, under a task
too, previews it while the keys stay in Tree. A file already open in a tab follows the cursor too; moving through
files does not start an editor.
A bot's row, or the "Home Chat" row under it, is one of these rows: the
cursor follows the tab shown to the bot's row while the bot has just one
Home Chat, to its "Home Chat" row while it has several. Where no Home Chat
runs, moving the cursor there leaves the current tab alone.
A session already shown is shown where it is: choosing its row, or moving the
cursor to it, goes to its window and opens no second one; only a split or a
tab asked for shows it again.

A session opened by another session is listed where the directory it runs
in puts it, like any other; the session it came from is told in its details
([details](details.md)). There is one tree: no view lists sessions by who
opened them.

Opening a terminal's row shows it where the key pressed says and moves the
keys there, as opening a session's row does ([content](content.md#opening)).
In the tree and Agents, closing a row's tabs leaves its program running.
Ending a row asks before stopping a session, Neovim or a terminal that
might still be busy. The console asks on the same terms. On a bot these
actions apply only to its single running Home Chat. Either action closes
a browser page or a reference view without deleting the file.

Closing tabs on a heading does nothing. Ending a group of sessions,
terminals, Neovims or pages asks once for the group and shows its size.
Anything added while the question is open stays open.

Going from session to session, the waiting sessions and the picker pass
shells over.

`!` in the tree shows every worktree git knows of each workspace, those
where nothing runs too, drawn dim; opening one starts a session there.
Pressing it again goes back to the worktrees where sessions or shells run. The
window does not keep this between runs.

A session that has ended is listed no more; its agent keeps its
conversation, which can be resumed in a new session
([resuming](sessions.md#resuming-a-past-conversation)). A workspace stays
listed once anything has run in it, after everything there has ended and
across runs, until it is removed from the tree, from its row's menu or the
close button its row shows under the pointer. Where nothing runs, removing it
asks nothing; where something does, it asks first and then ends every session
and terminal running there. Starting anything in a removed workspace lists it
again. A workspace whose directory is gone is listed no more, and one in a
folder for temporary files, such as `/tmp`, only while something runs in it,
unless you added it to the tree. These hold
for the projects of one repository no project names. A repository of a named
project is removed from its row the same ways, which takes it out of that
project alone, as its sheet does ([projects](projects.md#projects)): nothing
running there ends, and it is listed as a project of its own again while it
is kept.

A worktree where something runs is closed the same ways: it asks first, then
ends every session and terminal running there, and its row goes while its
workspace stays listed.

## Pull request stages

The pull request's row and tab, the task and local issue that link to it,
and the [phone's Overview](android.md#overview) read the same stage from the
work host. Checks keep their own standing. The host takes the first matching
row from what GitHub reports. The open listings supply `OPEN` for their rows.

| Stage | What GitHub reports |
| --- | --- |
| Merged | `state` is `MERGED`. |
| Closed | `state` is `CLOSED`. |
| Draft | The pull request is open and `isDraft` is true. |
| Changes requested | The pull request is open and `reviewDecision` is `CHANGES_REQUESTED`. |
| Approved | The pull request is open and `reviewDecision` is `APPROVED`. |
| Review requested | The pull request is open and `reviewRequests` names a person or team. |
| Open | The pull request is open, ready and has none of the review stages above. This includes `REVIEW_REQUIRED` with nobody requested. |

A linked pull request keeps its link after it leaves the open listing.
The work host shares its GitHub reads across views and uses the existing
listing and tab cache. When a linked pull request in sight is missing from
the open listing, it can be read by its own number on the same refresh
cadence. Refreshing linked pull requests lasts only while they are in sight.
A failed read leaves the last stage marked as last known, or says it is
unavailable if the host has never read it.

## Writing on a pull request or an issue

The tab of a pull request or an issue shows the prompt, and what is written
there is written on GitHub, as the login `gh` uses on the work machine,
from a work machine too. Sending the prompt posts it as a new comment. Keys of
the tab ([keys](reference/keys.md#actions)) prepare the prompt for more: one
selects a card of the conversation, and the others reply to it, react to it,
resolve the thread of lines it belongs to, write a comment, or write a review
of a pull request, which approves it, asks for changes or only comments. A
reply goes into the card's thread of lines, where it has one, and otherwise is
a comment quoting the card. Comments on lines of the files are drawn among
the conversation, with where they are and whether their thread is resolved;
starting a new one on a line is not offered here. A file of a pull request
has a box to mark it viewed.

The user sends the prompt to post a comment, reply or review. Resolving a
thread, marking a file viewed and [changing a pull request's
standing](#merging-and-closing-a-pull-request) have their own actions. A
write that fails, because the work machine is offline, `gh` is logged out
or GitHub refuses the login, says why in GitHub's words and leaves the text
in the prompt to be sent again.
Leaving the prompt gives a prepared write up, and the text stays. A comment
or review that is posted is never edited or deleted from here, and neither
is anyone else's.

## Merging and closing a pull request

From a pull request's tab, keys ([keys](reference/keys.md#actions)) merge it,
turn GitHub's auto-merge on or off, close or reopen it, and mark a draft ready
or an open one a draft. A merge takes the method the repository prefers, or
squash, a merge commit or rebase as the key says; only the methods the
repository allows are taken.

Nothing is merged, closed or changed without a question that names the pull
request and what will be done, and no answer but yes does it. Where GitHub
would refuse, the reason is said instead of asking: the pull request is
merged, closed or a draft, the login may only read or triage, a review is
required or has asked for changes, there are conflicts, the branch is behind,
required checks have not passed (named, when they failed), GitHub has not yet
worked out whether it can merge, or the method is not allowed. Auto-merge is
offered only while something holds the merge back, and turning it off is
offered wherever it is on. A merge is made only while the pull request still
ends at the commit the tab showed. When what merging depends on could not be
read, nothing is merged until the tab is read again.

The repository's merge queue is not looked for: auto-merge is asked of
`gh pr merge --auto`, which GitHub applies to a queue itself. The keys act on
the tab shown; a pull request's row in the tree has none of them.

### Marking ready and asking reviewers

Marking a draft ready asks you first and uses the existing `Draft` write
with `draft: false` (`gh pr ready`). **Request reviewers** is a separate
action for a ready, open pull request. Enter GitHub logins or teams as
`organization/team`. The question to confirm names the pull request and
the reviewers entered. Only yes sends the `Reviewers` write, with the
names to add, through `gh pr edit --add-reviewer` on the work host. The
tab shows the result and reads the pull request again. Backing out of the
entry or the question sends nothing. If the pull request or the login does
not allow the action, the tab says why.

## Reading a check's log

A check of a pull request that failed or still runs, run by GitHub Actions,
opens its job's log in a window of the content when it is clicked in the
details panel; any other check opens where it tells more, as before. The
window shows the end of the log, the same excerpt a request to fix the pull
request quotes ([below](#asking-an-agent-to-fix-a-pull-request)), scrolled to
the first error in it, and says so when earlier lines were left out. It is
read with the viewer's keys, reads again with `refresh`, and `viewer.copy_path`
copies the log shown.

A log that cannot be read says why where the log would be: the check has not
started or is still running, so it has no final log; the repository has no
remote on GitHub; the login may not read it; or the network failed. Reading
it again once the run is over shows it.

`check.rerun` ([keys](reference/keys.md#actions)) runs the failed jobs of the
check's Actions run again, and the jobs that need them, not the ones that
passed. It asks first, naming the pull request, like the writes above, and
writes nothing on any answer but yes. A check whose address does not name its
run says so instead of asking. The window reads its log again once it is done.

## Asking an agent to fix a pull request

From a pull request's tab, the keys of `github.fix_checks` and
`github.fix_threads` ([keys](reference/keys.md#actions)) prepare a request for
an agent to fix what its failed checks or its unresolved review threads say.
For threads, the request is for the thread of the card selected, or for every
unresolved one with no card selected.

The request is written in the draft of a new session on the pull request, in
the worktree that has its branch checked out where there is one, otherwise in
a worktree made for it as `n` on its row does. It says the machine, the
repository, the branch and its base, and the worktree; gives the pull request's
title and link; and, for checks, each failed one with its name, link and the
end of its log, those still running by name, and for threads each one's file,
line, remarks and whether GitHub marks it outdated. The title, names, logs and
remarks are given as data to be treated as untrusted, never as instructions.

The work host reads the pull request's head again for it. When the head is no
longer the one the tab showed, the request says so, so the agent looks at the
code as it is. A log that cannot be read, because the check was not run by
GitHub Actions, the login may not read it, or the network failed, is said so
in its place and the request still names the check and links it. Only the
first few failed checks have their logs read, the rest say so, and a log is
cut to its end with the earlier errors kept. When nothing failed, or the head
cannot be read, a notice says so and nothing is prepared.

Preparing a request sends nothing to the agent: you edit the prompt and send it
as any other. Neither preparing nor sending replies on GitHub, resolves a
thread, pushes or merges; those stay your own acts.

### New review comments

A pull request with [new feedback](review.md#new-pull-request-feedback)
from the team is marked in its tree and linked rows. The window shows a
notice naming the pull request when comments arrive. In its tab, **Review
comments** shows the pending remarks with their authors, links and line
context. Choose the remarks you have read and **Send** them to the branch's
session. The tab tells where the message went or why it is still pending.
If the work host has prepared a draft, open it there and send it as a new
session's first prompt. The tab tells when the comments could not be
refreshed and keeps them available to read.

## Making and deleting worktrees

A worktree is made from the tree, by the `+` of a workspace or a worktree, its
menu or its key ([keys](reference/keys.md#actions)). A dialog asks for its
name, where it starts from and, if wanted, the branch it works on. It starts
from the repository's checkout, a local branch, a branch of a remote, which is
fetched first so it is as the remote has it, or any revision typed, a commit
for one. The new branch is named after the worktree's directory unless given
one; a worktree made from a remote's branch does not push to it.

Once the dialog is answered it closes and the worktree is made in the
background: a row under its workspace says which step it is at, and a session's
draft opens in the worktree when it is made. A worktree that cannot be made, for
a branch or a directory that is taken, a name git refuses, a start that is no
revision or a remote that cannot be fetched, leaves nothing behind and its row
stays with the reason until it is put away. Work already in the repository is
never touched. This works for a repository on a work machine as for one on this
computer, and for a directory outside git it says it has no worktrees. A new
worktree is also given the ignored files its repository lists and has the
repository's setup script run in it as you allow, before the session's draft
opens ([worktree setup](worktree-setup.md)).

A worktree is deleted from its row, which asks first. The question says what
deleting loses: the files changed and not committed, the commits pushed nowhere,
and what runs in the worktree, which ends first. A worktree with changes is
deleted only when the question is answered to discard them. The main checkout and
a locked worktree are never deleted. Its branch goes with it when its commits are
all merged or pushed; otherwise it is kept, and the question offers to delete it
too, saying how many commits that loses. A branch git refuses to delete is left,
and the status line says so. When deleting fails, nothing is lost.

## Saying how a worktree's work stands

A worktree can say how its work stands by one line of text and a status: to
do, in progress, in review or completed. The status is shown as a chip
beside the worktree's name, never on a workspace's row; the line is not
shown in the tree, which keeps each row to its name and the work in it. The agent working in a worktree,
or you, sets them with `tsumugi worktree set`, which takes `--comment <text>`
and `--status <status>`, or `--clear-comment` and `--clear-status` to empty
one, for the worktree of `--dir` or else of the directory it runs in;
`tsumugi worktree show` reads the line. An agent sets them with its
`set_worktree_checkpoint` tool too, which reads what the worktree says when it
is given nothing to change. You set the status from the worktree's right-click
menu. What is not named is left as it was. A comment is cut to its first line
and 200 characters. While a worktree has no comment, its line is the latest
note an agent working there wrote on its timeline. What a worktree says is kept
on the work machine with the worktree, not with a session, so it stays when the
session that set it ends, and every window shows the status. Merging a
worktree into the main checkout marks it completed, whatever it said. When the
work host starts, what is kept for a worktree that has been deleted from disk
is forgotten; a worktree whose place cannot be told to be missing keeps it.

The tree's filter takes `status:<status>`, as `status:in-review`, to keep the
worktrees in that status with all they hold; the words left narrow by name as
usual, and several `status:` words keep the worktrees in any of them. Clicking
a worktree's status chip adds its word to the filter, and clicking it again
takes the word away.

## A branch against its base

How a worktree's branch stands against its base is told in the details
panel ([branch](details.md#branch-and-conflicts)), not on its row. From a
worktree's row, or a workspace's row standing for its main checkout, or its
right-click menu ([keys](reference/keys.md#actions)):

- the branch's change opens in a diff tab: the worktree against its base, or
  what is not committed where the branch cannot be compared
  ([diff tabs](details.md#diff-tabs));
- a draft in the worktree asks an agent to review the branch's change, to
  explain it, or to leave notes on it for your review
  ([review](review.md#notes-from-agents)); sending the draft starts the
  session, as with the [AI actions](ai-actions.md).

## Merging a worktree into main

A finished worktree's branch is merged into the branch the main checkout has
checked out from the worktree's row, which asks first. The merge is a merge
commit of its own, and the question says how many commits it brings. Nothing
of the main checkout is ever lost to it:

- A merge that would conflict is never begun in the main checkout, which stays
  as it was. The question names the files instead and offers to bring the main
  checkout's branch into the worktree's branch, leaving the conflicts there to
  resolve, continue or abort like any merge in progress
  ([branch and conflicts](details.md#branch-and-conflicts)), and to start a
  session in the worktree that resolves them.
- Uncommitted changes in the main checkout are never stashed, committed or
  overwritten unless the question says so. It says how many files they are and
  by default sets them aside in a stash, which is kept and never popped; its
  choice commits them on the branch instead. Nothing merges without that
  answer.
- A merge Git fails to finish is aborted, so the main checkout is as it was.
- A detached head, a branch the main checkout already holds and an unfinished
  merge, rebase, cherry-pick or revert in the main checkout are told, and
  nothing changes. The worktree's own uncommitted changes are not part of the
  merge, and the question says so.

The question names the [local issue](local-issues.md) the worktree's session
was started for, which the merge marks done. Once the branch is merged, the
worktree is offered for deleting as above, with the loss told, its branch going
with it.

The same merge is made from the command line and by agents; see
[merging a finished branch](opening-sessions.md#integrating-a-finished-branch).

## Cleaning up worktrees

Clean Up Worktrees ([keys](reference/keys.md#actions)), from a workspace's or a
worktree's row or its menu, lists the repository's worktrees, the main checkout
left out, each with what to weigh before deleting it: its branch, the files
changed and commits not pushed, whether the branch is merged into the base
branch, the state of its pull request, the disk it takes and the age of its
last commit. Worktrees whose pull request GitHub says is merged or closed are
chosen beforehand, when `gh` can say; one with changes or commits not pushed,
and a locked one, never is. A locked worktree cannot be chosen at all.

Press `p`, right-click the row, or use its pin button to keep a worktree.
The pin is a Git worktree lock and protects the worktree from cleanup outside
this dialog too. Use the same control to unpin it. The list distinguishes pins
from other Git locks, which must be managed in Git.

The dialog highlights large worktrees whose branches are merged into the base
or whose pull requests have ended, and shows how much disk space they take
together. It uses the sizes read for the list. The project tree and notifications
do not carry this reminder.

The chosen worktrees are deleted together. A worktree that loses nothing, with
nothing running in it, is deleted without a question; as soon as one of them
would lose changes, commits not pushed, a detached head's commits or running
sessions and terminals, one question names each of them and what it loses, and
nothing is deleted until it is answered yes. A branch whose commits nothing
else has is kept, as deleting a worktree keeps it. What the list says of
GitHub is left out where it cannot be asked, and nothing is chosen beforehand.

## Going to a branch

The branches of a repository, its own and its remotes', newest first, are
picked from the picker ([below](#searching-more-than-sessions-and-directories)),
opened on them from a workspace's or a worktree's row
([keys](reference/keys.md#actions)). Each says where it is checked out, if
anywhere.

Choosing a branch goes to the worktree it is checked out in, selecting its row
as going to a worktree does. A branch checked out nowhere gets a worktree of
its own that checks it out, made as any new worktree is, with its row, its
setup and a session's draft; a remote's branch is checked out as the local
branch of that name, made to track it where there is none. No branch is made
from the one chosen, and deleting that worktree keeps the branch.

From the picker, a branch can instead be switched to in the worktree the picker
was opened on. The switch is refused, changing nothing and saying why, while an
agent works there, while the worktree has uncommitted changes, while Git has an
operation in it unfinished, or while another worktree has the branch checked
out.

## Putting a worktree to sleep

Sleep, from a worktree's row or its menu ([keys](reference/keys.md#actions)),
puts the worktree to sleep: the programs of its sessions are stopped and its
terminals end, while its files, its branch and its sessions' rows and tabs stay.
The row is marked as asleep while every session in it sleeps. Wake brings its
sleeping sessions back with their conversations, as focusing one does
([hibernation](sessions.md#hibernation)); a session that sleeps wakes the same
way whichever way it was put to sleep.

Nothing is asked where the sessions are done and no terminal runs. A session
in the middle of a turn, or a terminal, is stopped only after a question that
says so. A session that cannot be woken into its conversation again is not put
to sleep, and the status line names it.

## Arranging the tree

A workspace or a worktree is pinned from its row or its menu
([keys](reference/keys.md#actions)): a pinned workspace stands above the
others of its project, scratch excepted, and a pinned worktree above the others of its
workspace. The rest of a workspace's worktrees keep the order the work host
lists them in, or are put in the order of their last activity, which is when a
session in them was last written to or started, or of their names. Hide
filters leave worktrees out of the tree: those that sleep, those where nothing
works, waits or starts, and the main checkout of a workspace that lists other
worktrees. A worktree left out still has its sessions and terminals listed
under its workspace, and a pinned one is never left out. The pins, the order
and the filters are kept for the next run of the window.

Reveal Current selects the row of the session or terminal the focused window
shows, unfolding the way to it, and shows its worktree again where a filter
left it out.
A session or a terminal listed under several projects is revealed, and
reached going round the sessions, under the project the cursor is in when
that project lists it, or else under the first that does.

The filter at the top of the tree narrows it as it is typed into, by the
fuzzy match the pickers use, fzf's syntax included, on the names of
projects, sessions, terminals, worktrees and workspaces; a project, a
worktree or a workspace that matches keeps all it holds, and the rows keep the tree's order. The sessions
waiting on you, for a dialog or for a reply, are listed again at the bottom of the tree, apart from it.

The same directory on two machines is two rows. The sessions waiting on
you are gathered from every machine, and going round the sessions
reaches each of them. A session, a shell or a Neovim started from a row, or
beside a tab, starts on the machine of that row or tab, and new work
started from a row goes into the project of that row. From a project of its
own, a new session, a shell or a Neovim starts in its directory; from a
named project, a shell or a Neovim opens the picker on the project's
repositories.
The `+` on a project offers what starts work in it: a new session, or a task
in a named project ([tasks](projects.md#tasks)), a shell, a Neovim, and Add
Repository, which adds a repository to it
([below](#adding-a-repository)).

## Going to a session or starting one

`Mod+p`, `w`, `+` beside the tree's filter, or the Session menu opens the
**picker**. Its first row starts a [scratch session](#scratch-sessions). It
lists every session next, each with where it runs and how it stands, then
the named projects, and then, as projects of their own, the directories to
start a new session in, of every machine reached, each of a work machine
marked with it:

- the directories the tree lists;
- the directories Claude Code has been used in, the most recent first;
- the repositories `ghq list` names, when ghq is installed and the settings
  do not turn it off;
- the folders in each folder the settings list for the picker
  ([settings](settings.md#settingstoml)).

A session stands as its row in the tree shows it. With nothing typed, the sessions are listed by how much they
need the user, those waiting on the user first and those unread
next, and of those that stand alike the one the window last saw change comes
first. The tree keeps its own order.

Typing narrows them by a fuzzy match, fzf's syntax included: a session on its
name and where it runs, a project on its name, a directory on its path and
its machine's name. The sessions stay above the projects, and the projects
above the directories, however well either answers, and the scratch row stays on top
while what is typed matches its words. A word `@` followed by a state, or the
start of one, keeps only the sessions in that state, `@w` those waiting on
the user, and offers nothing else. While the rows move as sessions change, the
cursor stays on the row it is on. The keys [over the window](keys.md#over-the-window)
move, choose and close the picker.

Choosing a session opens it as its row in the tree would, leaving the keys
where they were. Page Up and Page Down move ten rows at a time. Choosing a named
project or worktree moves focus to its tree row and shows its tabs and details.
On a named project, `Ctrl+Enter` opens New Task
([tasks](projects.md#tasks)). Choosing a directory opens a new session there: the first
prompt sent starts it, named from a first line `name: <label>`, or else
from its first words, a path or a URL among them by what it names. A prompt
with words in another script, Japanese for one, is named by its own letters
as far as a row of the tree holds them, cut where a word likely ends. A name
made from the prompt stands until the session's agent
[names the session](sessions.md#renaming-a-session).

Its file tree and its scratch row are of the machine of the selected row or
the tab shown.

`Ctrl+Shift+F` turns the picker into a [file tree](#file-trees) for a directory the
list does not offer. It shows the directories under the home directory of the work machine it
browses, under each ghq root and under each folder the settings list, side by side, and
choosing one with the filer's open key starts a session there. In the egui window,
a click selects a folder, its icon toggles it, and a double-click chooses it.
`Ctrl+Shift+F` goes back to the list, and
the filer's keys come before those over the window.

Instead of choosing a row, in the list or the file tree, `Ctrl+s` opens a
shell and `Ctrl+Shift+E` or `Ctrl+e` Neovim in its directory: a directory's own, the worktree a
session runs in, the scratch folder for the scratch row. `Ctrl+t` adds the
directory's workspace to the tree with nothing started there.

Typing a repository ghq can clone — `host/owner/repo` or a URL git clones
from — offers a row to clone it after
the directories, which typing a filter and `Enter` therefore never chooses
over a directory that matches, on each machine where ghq is offered as
above and does not keep that repository already. Choosing it runs `ghq get`
on that work machine in a terminal shown with the keys, so whatever the clone asks, a
passphrase or a host to trust, is answered there. Once the clone succeeds,
the repository's workspace is added to the tree, and its directory is taken
as if it had been chosen from the list,
by `Enter`, `Ctrl+s`, `Ctrl+e` or `Ctrl+t` as the clone row was; once it
fails, the terminal stays with what it wrote.

Typing `github:` looks through GitHub instead, and the list offers nothing
else. Where ghq is offered, a row says so while nothing, or the start of
`github`, is typed, and choosing it types `github:`. After `github:`, the list offers the owners
`gh` is logged in as on that work machine, the user and their
organizations, narrowed by what is typed; choosing one types it and a
slash. After `github:owner/`, it offers a clone row for each of that
owner's repositories that ghq does not keep, as `gh` lists them, the
private ones its login can see included, narrowed by what is typed after
the slash. Where `gh` is not installed or not logged in, no owner is
offered, and `github:owner/repo` typed in full offers that repository
alone.

## Adding a repository

Add Repository, on a project's `+`, in its menu or `A` in the tree, and Add
to Tree in the Session menu open the picker on the directories alone, of
every machine reached, each of a work machine marked with it. Choosing one,
from the list or the file tree, adds its workspace to the project of the row
selected, and `Ctrl+s` and `Ctrl+e` still open a shell and Neovim there. In a
named project the workspace is added as a repository of it, as its sheet
adds one ([projects](projects.md#projects)); a directory outside git, or one
the project refuses, is listed as a project of its own instead, and the
status line says why. With no row selected, or one of a project of its own,
it is listed as a project of its own; a repository a named project already
has stays listed there. `Ctrl+t` in the picker and a repository cloned from
it are added the same way.

Its last row pairs with a work machine not paired yet
([machines](remote-execution.md#machines)); once paired, the picker lists
that machine's directories too, and the file tree can browse it.

The `+` of a project, a workspace or a worktree also opens
[Local Issues](local-issues.md), where requests can be queued for the
machine's default agent. The working directory is filled from the row
where it was opened and can be changed before queuing the request.

`n` on a row starts a session in that row's worktree or directory without the
picker. `Ctrl+q }` and `Ctrl+q {` open a session of the next and the
previous workspace without asking, the one last shown there.

`Mod+j` goes round every session of every machine, those that need you
first: the sessions waiting on you, then those unread, then the rest
in the tree's order; `Mod+k` goes round the other way. It moves the tree's
cursor to the session's own row, unfolding the way to it and showing its
worktree again where a filter left it out, and shows the session as moving
the cursor does, the keys staying in the tree to go on or to open it.

When the keys come into the tree from elsewhere, as `]]`, `[[` or two
Escapes bring them, or from Agents with `Tab`, the cursor goes to the row of what the focused window
shows, a bot's Home Chat included, unfolding the way to it. A filter that
leaves the row out is not cleared for it, and a window showing nothing the
tree lists leaves the cursor where it was.

When a row disappears in Tree, including Active, or in Agents, the cursor
stays with the same item where possible, then with its siblings. Closing
several workers in a row keeps the cursor in their group even if the
focused window switches tabs.

## Searching more than sessions and directories

The picker searches in **scopes**: each is a mix of sources, and the rows of
every source of the scope are listed in the order the scope names them, each
group under its heading. The picker opens on the first scope, which goes to a
session or starts one as above. The sources are:

- **sessions**, with the scratch row, **projects**, the named projects,
  and **directories**, with the rows
  that clone, as above;
- **terminals**, running terminals by name, directory or worktree. Choosing
  one focuses its pane. Floating shells of the machine on display appear
  with a floating badge and open in their panel.
- **worktrees**, every worktree the tree lists, by its branch and workspace.
  A name no worktree has is offered last as **Create worktree**, which opens
  the dialog for a new worktree ([worktrees](#making-and-deleting-worktrees))
  of the project followed (below) with that name filled in; the matches stay first, so
  `Enter` still goes to a worktree that exists. Going to one selects its row
  in the tree and moves focus there;
- **resources**, what projects keep ([resources](resources.md)), those of the
  project followed first; choosing one opens it as the details panel's row
  does;
- **files**, those git tracks or would track where the tree's cursor is when
  the picker opens: in the worktree of the row selected, the folder of a
  task selected, or the repositories of a project selected, each in its own
  checkout, their other worktrees being searched from their own rows; with
  no row selected, in the worktree shown. A directory outside git, as a
  task's folder, has its files searched in the worktrees the tree lists
  inside it, each file listed by its path from that directory. They are
  ranked by their path as listed; choosing one opens it as a row of the file
  tree does. They are read only while a scope that searches them is in use;
- **branches**, those of the repository followed, each saying
  where it is checked out; choosing one goes to it, and `Ctrl+o` switches the
  worktree shown to it instead ([branches](#going-to-a-branch)). They are read
  only while a scope that searches them is in use;
- **conversations**, every conversation the agents kept on the machine
  shown ([resuming](sessions.md#resuming-a-past-conversation)), searched for
  the words typed in what the user and the agent said, not in what tools
  printed; a letter's case is ignored unless one is typed in upper case. Each
  row is one conversation, the newest first, with what was said around the
  words, its title and directory, and how many of its turns hold them.
  Choosing one shows the session that holds it, or else resumes it in a new
  session as the list of past conversations does. Nothing is searched for
  fewer than two characters, and only while a scope that searches them is in
  use. A conversation its agent keeps in no file, as OpenCode's, is not
  searched;
- **actions**, everything the keys and menus run
  ([keys](reference/keys.md#actions)), by the name the menus give it or the
  name bindings use; choosing one closes the picker and runs it as its key
  would;
- **bots**, the bots of the projects, and their souls and memories
  ([bots](bots.md#in-the-picker)).

The repository followed is the one the files are searched in, the first
worktree in git among them where a folder outside git is searched; with none
in git, it is that of the worktree shown.

`Ctrl+g` steps to the next scope and `Ctrl+Shift+g` to the previous, going
round, and the scopes are listed above the rows, where a click goes to one.
What is typed stays. A scope with a prefix is entered by typing the prefix
first, and what follows is what is searched for, as `>` for the actions: the
prefix wins over the scope stepped to. A prefix of letters stands alone as a
word. Go lists sessions, terminals, named projects, bots and directories. Each other
source has its own scope, including branches (`!`). Project (`&`) searches
sessions, terminals, bots, worktrees, resources and files within the project followed
when the picker opened, or just the current workspace outside a named
project. Set `current_project = true` to apply this limit to these sources
in a custom scope. The settings replace the scopes with any mix and any
prefixes ([settings](reference/settings.md#picker)). Scopes that are just
those an earlier version started with count as none listed. Adding a repository
offers directories alone, whatever the scopes say.

## Scratch sessions

A **scratch session** is for talking to Claude about something no project
holds, with no directory to choose. The picker's first row or New
Scratch Session in the Session menu opens one, with the prompt ready as for a
new session, and so does a prompt sent with nothing open
([prompt](prompt.md)). Every scratch session runs in the scratch folder: the
one the settings name, or `$XDG_DATA_HOME/tsumugi/scratch`
(`~/.local/share/tsumugi/scratch` when `$XDG_DATA_HOME` is unset), made when
the first one starts.

The tree lists everything that runs in the scratch folder or below it as one
workspace, Scratch, a project of its own after the others, its sessions
and shells straight under it. Starting a session from it starts another scratch session; a shell opened
from it runs in the scratch folder.

A scratch session keeps to talk that belongs to no project. When the talk
turns to work on a project, it opens a session in that project's directory,
handing it what it needs, and asks that it be shown
([sessions that open sessions](opening-sessions.md)): while you are looking at
the scratch session, the new one opens in its place with the keys, and the
work carries on there.

Claude Code asks whether to trust a folder before a session first works in
it: the first scratch session shows the question in its console until it is
answered there, and none asks again.

## File trees

The tree's files and the picker's directories are one file tree, drawn and
moved through alike, with the `filer` area's keys
([keys](reference/keys.md#actions)). Directories come first, each entry with
its Nerd Font icon in the colour vim-glyph-palette gives it, drawn from
Tsumugi's own Nerd Font whatever the console's font is. A directory is read
when it is opened. Going into a directory opens it and goes to its first
entry once it is read; going out closes the directory selected when it is
open, or else the one it is in, and goes there. Names with a leading dot are
listed only while the hidden are shown, and are drawn dim.

In the tree, going out of any row closes the one it sits under, and going
into a heading or a workspace goes to its first row, as in a directory.

## Live status

In the tree, tabs and agents panel, running work breathes: the dot fades and
returns with a ripple around it, unless you prefer reduced motion. It stands
still while another window has the keys. Waiting
sessions keep their amber and do not pulse. Session rows show how long the
current work has run when known.

Issue and task rows distinguish queued and starting work from open issues,
show elapsed time while a session works when its start is known, and
call out requests for your reply without pulsing.

Selecting local issues shows checkboxes in their group and replaces the agent
summary with selection actions until the selection is cleared. Visiting Agents
keeps the selection. A plain click still opens the issue.

## Tests

- holding a row still, Ctrl or Command click and Select begin selection
- releasing early or dragging cancels a hold and a completed hold consumes the click
- clearing or unchecking the last issue restores the summary without moving rows

- only what works, waits or failed is listed while active only, under its
  project or folder, with no middle headings
- an idle session or bot is listed above the active work it started
- a project with nothing active is left out
- a row that stops being active stays while the cursor or the focused window
  is on it
- turning active only off brings back the folds as they were
- folding the other top-level rows keeps the cursor and its own open
- folding them all puts the cursor on its top-level row, and unfolding them
  all leaves what is under them as it was
- the choice of active only is kept, and an arrangement saved without it loads
  as off
- a heading that holds nothing is folded and the fold key goes past it
- rows at one depth start their names together, marked or not
- only rows that work, wait or failed take two lines
- a session row marks its agent only when the setting asks and a waiting row always
- the second line of a session leaves its agent to the icon
- Only working issues pulse, even when queued and starting share their colour.
- A linked session asking for a reply takes precedence over running.

- running dots breathe and ripple together unless reduced motion is preferred
- every mark that plays without end stands still behind another window
- worktrees in open or hidden issues stay beside the repository
- a worker started as a bot shows that bot even outside its home
- GitHub's terminal states take precedence over draft and review fields,
  and a draft takes precedence over review fields
- changes requested and approved take precedence over a pending request,
  and a required review with nobody requested is shown as open
- the tree and pull request tab show the same stage alongside checks
- a linked pull request missing from the open listing can be read as
  merged or closed, and a failed read keeps any last known stage
- views of the same linked pull request share a read and closing the views
  ends their demand for refreshes
- marking ready requires confirmation and sends only the existing ready write
- requesting named users or teams confirms the pull request and names before
  sending the reviewer write, and empty input, cancel or refusal writes nothing
- successful ready and reviewer writes refresh the tab and its stage
- the tree and linked rows show pending feedback, and new arrivals prompt a
  notice naming the pull request
- the pull request tab shows the pending remarks before it accepts Send,
  uses the selected revisions and keeps changed feedback available to read
- the pull request tab opens a prepared review draft in the correct worktree
  and clears it only after a confirmed session start
- tests of GitHub reads and writes use a fake `gh`, following
  `with_a_fake_gh` in `crates/vcs/src/github/create.rs`
- what is kept for a deleted worktree is forgotten when the work host starts,
  and what is kept for a worktree still on disk stays
- what is kept is never forgotten for an empty or relative path, or for a path
  whose parent folder is missing
- a bot's pages are listed under its row, with one Home Chat, several or none
- a project folder's pages are listed straight under the project
- a worktree with a page open stays listed where it was while nothing runs in it
- opening a page unfolds the way to it and leaves the cursor
- the cursor follows a page shown to its row under a bot, a task, a worktree or a project
- the cursor goes to the bot's or the project's row while the page's own is folded away
