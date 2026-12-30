# Reviewing a diff

You review what an agent wrote by commenting on lines of its diff, then send
every comment together to an agent, instead of copying the path, the lines and
the remark into a prompt by hand.

## Commenting

A diff tab shows a change's line diff with the lines numbered on both sides,
and a cursor you move with the viewer's movement keys
([diff tabs](details.md#diff-tabs)). A comment is on one line or
on lines you mark first, and on one side of the change only: the lines before
it (removed lines) or after it (added and unchanged lines). It is kept with
the file, the side, the numbers, the lines' text as they were, and the change
the diff was read from: the worktree, one commit, or two revisions. The keys are in
[the reference](reference/keys.md); typing the comment ends with `Enter`, which
keeps it, or `Escape`, which gives it up.

Difftastic's structural diff has no line numbers to rely on, so a file shown
in it is commented on in the line diff instead. Headings, lines of two hunks
and removed lines together with added ones cannot be commented on together.

Comments are kept on the work host, per worktree, in files of Tsumugi's own,
and are never sent to GitHub. They outlive windows and sessions, and every
window of the machine sees the same ones. They are deleted only by you.

## Notes from agents

A session's agent can leave notes on lines of a change in its worktree, as you
leave comments, through its tools ([what a session can do](opening-sessions.md#what-a-session-can-do)).
A note is drawn beside the lines it is on, marked as the agent's and named by
the session that wrote it, and can be hidden with every other note. Notes never
move your view; you step from one to the next and back
([keys](reference/keys.md)). A note is checked against the diff as a comment
is, and only you resolve or delete it. Notes are not sent back to an agent.

The agent can also read the worktree's review: every comment and note, with
its file, side, lines and whether it is outdated, resolved or sent. It cannot
change or resolve a comment of yours.

## Review threads from GitHub

A diff of a branch against its base, committed or with the worktree, also
draws the review threads of the branch's open pull request, read through
`gh` on the work machine ([GitHub](tree.md#writing-on-a-pull-request-or-an-issue))
each time such a diff is opened. A thread is drawn under the lines it is on,
marked as GitHub's, with each remark's author and whether it is resolved there.
It stands where the lines it quoted still read so, and is otherwise listed
after the diff as outdated, as it is when GitHub calls it outdated. Where `gh`
is missing, logged out, or the branch has no open pull request, the diff shows
no threads and says nothing.

The diff keeps GitHub threads separate from its local review. `review.take`
on a thread keeps it as a comment of yours on the same lines, saying who
wrote each remark on GitHub and linking the thread. From there it is edited,
resolved and sent as any comment. Replying to it and resolving it on GitHub
are done from the pull request's tab.

## New pull request feedback

The work host follows reviews, inline comments and replies, and top-level
conversation comments on open pull requests linked to tasks or to branches
with worktrees it knows. A draft pull request counts as open. A branch's open
pull request can be found through its worktree even if no task links it. The
host matches the pull request's head repository and branch to the checkout;
a branch name alone does not identify the head of a fork.

The host checks through `gh` on the work machine even with the window and
phone closed. It shares reads for the same pull request, checks at a modest
cadence and backs off when GitHub cannot answer. A report from the
[review webhook bridge](bots.md#github-pull-request-reviews) asks for a fresh
read of that pull request. A merged or closed pull request stops getting
background comment reads. An ordinary sight refresh or a review report can
tell the host that it has reopened.

The first complete read for the watch establishes which feedback is already
there. The host remembers the baseline, which GitHub comment and review ids
it has seen, and whether new feedback is waiting, queued, already sent or
prepared in a draft. A new reply has its own id. Editing a remark or changing
the status of its thread does not announce it again. Unsent feedback keeps
the current text and location for review. Pending feedback and prepared
drafts survive a work host restart.

Feedback from the account `gh` uses for that repository is handed to the
branch's session automatically. When the host cannot establish the account,
it holds the feedback until it can check who wrote it. For other authors,
the window and phone show that comments need your attention. In the window,
open **Review comments** on the pull request to read the feedback and
choose which to **Send**. The host checks that the chosen text and its
context still match what you read. If feedback has changed or gone away,
read the current list and choose again.

The destination is a live agent session in the matching worktree. The host
queues the message for an agent at work or waiting on you. It neither
interrupts the agent nor answers a question or permission request. If
there is a matching worktree without a session, the host prepares a new
session's draft there. Open it, edit it and start the session as in
[Sending](#sending). The draft is shared by windows until it is used. If
the worktree is gone, feedback can be read while waiting for a matching
checkout. A closed or merged pull request accepts no new sends.
Its feedback leaves the active inbox and can still be read from the pull
request. A prepared draft can be used again if the pull request reopens
with a matching worktree.

The message uses the review prompt format. It names and links the pull
request and gives each selected remark's author, link and body. Inline
feedback also gives the file, side and line range and quotes the code
GitHub shows where available. Outdated lines are marked. Remarks with no
line location appear as conversation or review feedback, with the review's
disposition where present. GitHub text is quoted as external data. The
message asks the agent to address the feedback in the local worktree and
report what it did, leaving GitHub writes for the user to confirm.
Reading, preparing a draft and sending write nothing on GitHub.

## Lines agents wrote

A diff of the worktree marks, in the gutter beside the line numbers of its
new side, every line a session's agent wrote, and names that session on the
line under the cursor and when the mark is pointed at. A line is the agent's
when the agent wrote it with one of its own file-writing tools, in a session
Tsumugi started with Claude Code, Pi, OpenCode or Codex; whatever else
changes a file, a person, a shell command or a formatter, leaves the lines it
changed unmarked. Codex runs the hooks Tsumugi gives it only once you have
trusted them in its `/hooks`, which it asks for as a session starts; until
then its sessions mark nothing, and Tsumugi never trusts them for you.

The marks follow each file as it reads now, committed or not: a line keeps
its mark wherever it moves, loses it once a person changes it, and gets it
back if the change is undone. A diff of commits, or of two revisions, shows
no marks.

The marks are kept on the work host, per worktree, in files of Tsumugi's
own, and never in the repository. To keep them beside the change, the diff's
bar copies, as JSON, the marks of the files it shows: the worktree, and for
each file its runs of lines, numbered as the file reads now, with the session
that wrote each.

## Viewed files

A file of the stream can be marked viewed, which folds it and checks it off in
the list; the list says how many of the change's files are viewed. The mark
is kept with what the file's diff was when you marked it, on the work host per
worktree, and goes away by itself once that diff changes. Comments and notes
are kept whether a file is viewed or not.

## Staying true to the code

Every time the diff is read again, each comment is checked against it: the
lines it was made on must still read as they did, on the same side at the same
numbers. A comment that does not is marked outdated and listed after the diff
with the lines it was made on. It is never moved to other lines. Only you
resolve a comment, to fold it away, and you can open it again.

## Resuming a review

The work host keeps where you were reading a guide, per worktree and compared
change: the section, the item and the file you last opened. Reopening the
review on any device of the work host offers to continue there. Only your own
navigation moves it; opening a screen, closing one or reading it never does.
A move says which position it was based on. If another device has moved it
since, the host keeps its position, refuses the move and answers with the
current one.

The position belongs to the guide it was made in. When the guide is generated
again or deleted, or the file the position is on leaves the change, the
position is reported gone, with the sections after it and the files they name,
and which of those are no longer in the change. A new guide with the same
section titles is a different guide. Viewed marks are kept apart and go on
following each file's diff.

The diff tab's guide offers to continue where the position is, and takes you
there when you accept. When a move was refused it shows where the other device
is and offers to continue there; it never writes over it. A position that is
gone is shown with why, and the sections and files to review again can be
opened from the list. Against a work host that does not keep positions, none of
this is shown and the guide reads as before.

## Changes since your last review

You confirm a review point yourself, as "reviewed up to here". It is shared by
every device of the work host, is not the time a guide was generated, and
moves only when you confirm what you were shown: if the change moved while you
looked, the host refuses and shows the current state.

Against the confirmed point, the host reports every file of the change that
was added, changed or removed, including the files the guide does not mention
and saying which those are. For a changed file it shows the difference
between the diff you confirmed and the diff now. The host keeps the confirmed
lines within a bound; a file whose lines were given up still counts as
changed, is shown as its current diff and says its history expired. A change
nobody confirmed has no point to compare with.

The diff tab's guide lists these as the changes since your last review, and
"Reviewed up to here" confirms what it lists. Opening a file there confirms
nothing, and the files marked viewed are a separate thing.

## Comment history

For a comment you make, the host keeps the lines around it as the diff read
then, and what you wrote. The history shows them beside the same spot as the
diff reads now: unchanged, edited, found elsewhere, or gone. Finding the lines
elsewhere does not move the comment, which stays outdated, and only you
resolve it. A comment made before this was kept shows no earlier lines. The
diff tab's guide shows the history of the comments that are outdated, read
differently or were edited.

## Guided review

On request, an agent can write a short summary and an ordered guide to the
change open in a diff tab. The work host keeps one guide per worktree and
change. By default the diff tab compares the worktree against its branch's
base, as [Branch and conflicts](details.md#branch-and-conflicts) says, and the
phone's review, the guide and a pull request draft read that same change.
Switching to another change reads its own guide.

The host checks saved guides against the current diff and names the files
whose diffs changed, were added or went away. A stale guide is still kept.
A session can use `write_review_guide` to write or delete a guide wherever it
can leave review notes. Writing a guide and generating one replace the same
guide for that change. A failed attempt leaves it alone.

A guide's content is JSON. `summary` is a string with two or three nonempty
lines. `sections` is an array in reading order. Each section has a `title`, a
`kind` (`core`, `supporting`, `glue` or `test`), an `explanation` and an
`items` array. Each item has a worktree-relative `path` from the changed files
and may name `hunks`, an array of hunk numbers starting at one within the
file's line diff. Leaving out `hunks` names the whole file, including changes
without line hunks. The saved guide adds `rev` for the change and `digests`
for every file in it, including files the guide leaves out. The host supplies
those fields and returns the freshness judgment separately.

## Sending

Sending shows the prompt first: one text naming, for every comment not
resolved in any file of the worktree, its file, side and lines, quoting them,
with what you said; outdated ones say so. You choose a session running in the
worktree, which takes it as a message ([prompt](prompt.md)), or prepare a new
session's draft in the worktree with the text written in it, to start as any
draft.

Nothing is sent until you ask, and no comment is lost to sending: sending
resolves none, a comment stays after it was sent, marked, so the next prompt
repeats it and you can check the agent's fix against it. A prompt that was
cancelled, refused (the session waits on you) or could not be confirmed leaves
every comment as it was, and a comment edited while the prompt was on its way
is not marked as sent.

## Review history

Tsumugi discards line attribution, guides and viewed marks for removed
worktrees as it cleans up or updates review history.

## Git that does not answer

A git command Tsumugi runs for a diff, a merge check or a write such as a
commit or a push is given up on when it does not finish in time (a heavy hook,
a lock, a slow remote). The command is killed, none is left running, and the
action fails with an error that says it timed out instead of waiting for ever.

## Tests

- A command that outlives its limit is killed, reported as timed out, and
  does not remain running.
- A command that finishes within its limit returns what it printed on both
  outputs, and a failure carries them.
- Removing one worktree leaves the others' review history intact.
- Loading attribution drops deleted files while preserving pending writes.

- The numbers of each side are read from the hunk headings.
- A removed line is commented on the old side and an added one on the new.
- A comment is outdated when its lines changed, moved or went.
- A comment on a commit reads that commit's diff whatever the worktree holds.
- Paths and lines with Unicode are quoted whole.
- The prompt leaves out resolved comments and marks outdated ones.
- What was edited while sending is not marked sent.
- A note is kept and checked as a comment is, and is told apart from one.
- An agent reads every comment and note of its own worktree only.
- A worktree's review, its guide's context and a pull request draft read the
  change against the base the Changes list shows.
- A GitHub thread is drawn only in a diff against the base, and stands only
  where the lines it quoted read so.
- The local diff review prompt carries GitHub threads only after taking
  them into the review. The diff has no GitHub edit, delete or resolve action.
- Taking a GitHub thread keeps a comment of the user's on its lines that names
  each remark's author and links the thread.
- The threads of a branch's pull request are read from its head's owner only.
- The watch discovers open pull requests for known linked worktrees and
  follows saved task links even after their task ends. A fork with a matching
  branch name alone supplies no destination.
- A pull request shared by views and links has one background read in flight.
  A new watch is due for a baseline at discovery. Open and draft pull
  requests are then due about every five minutes, staggered even with no
  clients.
- A failed or rate-limited read backs off and keeps the last feedback. A
  webhook hint makes a read due immediately or schedules one follow-up if a
  read already runs. Repeated hints coalesce and respect rate-limit backoff.
- A confirmed merged or closed pull request leaves the active inbox, stops
  comment polling and refuses new sends. Reopening resumes with the same
  seen ids.
- A first complete paginated read baselines every visible feedback id,
  including ids on later pages. An incomplete read cannot baseline or
  remove pending feedback.
- A later submitted review, reply in a previously seen thread or top-level
  comment is new by its own id and kind. A pending review is ignored until
  submitted. An edit or thread status change announces nothing new.
- `gh`'s authenticated author is identified by GitHub account id where
  available and by case-insensitive login otherwise. An unavailable login
  leaves classification and delivery waiting, and an absent comment author
  is never treated as that login.
- Only the authenticated author's feedback is handed off automatically.
  Opening a view, refreshing the pull request and receiving a webhook do
  not approve anybody else's feedback. Switching the `gh` account does not
  turn already pending team feedback into automatic work.
- The destination is a writable live agent in the precise worktree. A
  saved link's matching branch checkout takes precedence over another clone.
  An ambiguous checkout is reported, and among agents in the same worktree
  the most recently active takes the feedback.
- A busy agent or an agent waiting on the user gets one queued message.
  Queueing sends no text into a dialog or wait and does not interrupt a turn.
  If the session ends before handoff, the work may go to a draft only when
  the host knows the message was never handed over.
- One worktree draft collects eligible feedback when no eligible session
  runs. No session starts from merely preparing or reopening it. Its source
  survives restart and later feedback does not overwrite text being edited.
- A missing or switched checkout never receives feedback for the old
  branch. Pending feedback remains readable, and automatic feedback waits
  until a matching worktree is available. An unlinked pull request stops
  being polled when its last matching checkout goes away.
- A feedback prompt names and links the pull request, quotes author, link
  and body, adds path, side, line range and the available code quote for
  inline feedback, and marks outdated lines. A review without a body still
  shows its disposition. Conversation comments use no invented location.
- A send rechecks the pull request and displayed revisions through `gh`.
  A changed, deleted, already-sent or unavailable selection yields a failure
  without handing off any of it. A successful selection leaves other remarks
  pending.
- A durable delivery or draft claim keeps concurrent clients, retries,
  redelivered webhooks and a restarted host from repeating a handoff. An
  uncertain handoff is reported and is never retried automatically.
- The comment watch, draft and delivery tests use fake `gh` and local
  sessions. The workflow issues only GitHub reads and tests never touch
  real GitHub.
- A viewed mark goes once the file's diff changes, and stays while it does not.
- A guide round-trips with its reading order, hunk references and change.
- A guide is stale when a file changes, is added or goes away.
- Binary edits and edits beyond the displayed diff make a guide stale.
- A guide is kept, replaced and deleted only for its own worktree and change.
- Generating from invalid guide content leaves the prior guide alone.
- A generation reply leaves a guide replaced while it ran in place.
- A write marks the lines it changed or added and no other.
- A person's edit turns the line back, and undoing it brings the mark back.
- A line moved keeps who wrote it.
- What a person changed between two writes is not taken by the second.
- A write the file was not read before marks nothing.
- Lines of the new side are marked only where it is the worktree.
- Claude Code's plugin tells Tsumugi of each write before and after it.
- Pi's extension and OpenCode's plugin tell Tsumugi of each write before and
  after it, waiting until it has read the file, and of no other tool.
- Codex is given hooks that tell Tsumugi of each patch before and after it.
- A patch tells Tsumugi of every file it adds, updates, deletes or moves to.
- The lines kept aside are those of the files the diff shows, as JSON of each
  file's runs and who wrote them.
- A position is kept per worktree and change, and never shared between them.
- Reading a position, with or without a guide, writes nothing.
- A move based on an older revision is refused and answers the current position.
- A move to a section or item the guide does not have is refused.
- A guide generated again, even with the same titles, makes the position gone
  and lists the sections and files to review again.
- A position on a file that left the change is gone and names the missing file.
- Viewed marks are unaffected by moving the position.
- A change nobody confirmed has nothing to compare with.
- A change confirmed and then left alone has no changes since.
- Files added, changed and removed since the confirmed point are all reported,
  those the guide does not mention marked so.
- A changed file shows the difference between the confirmed and the current
  diff.
- Confirming something other than what was shown is refused.
- Lines over the bound are given up with their file marked history expired,
  and the file is still reported as changed.
- A comment keeps its surrounding lines and its first text, and is shown with
  the same spot now.
- A comment whose lines vanished stays outdated, is never rebound, and shows
  no lines now.
- Opening the guide, reading the position and taking the offer to continue
  write nothing; only the user's own navigation moves it.
- A move is sent from the revision last read, one at a time, and the position
  read back is what the next move is based on.
- A refused move shows the other device's position and continuing there moves
  nothing.
- A position that is gone lists the sections and files to review again, and
  marks those no longer in the change.
- The changes since the confirmed point list every file, marking those the
  guide leaves out and those whose history expired.
- "Reviewed up to here" carries the token of the changes shown, and a refusal
  shows the change as it stands.
- Opening a file of the changes since confirms nothing.
- A comment's history is shown without moving, resolving or rebinding it.
- A host that did not negotiate the resume asks is sent none and shows none,
  and the guide is read as before.
- Asking for the review's resume state is left to a diff read in guide order.

## Failed CI checks

The same watch follows failed checks on the current head of open and draft
pull requests. Even on the first read, failures wait for your confirmation.
A failed run on a commit is announced once across restarts. The inbox shows
the check, conclusion, link and available summary. Sending rechecks the head
and failure and uses the same session queue or draft as review feedback.
Resolved and superseded failures leave the inbox.
