# The work protocol

What the windows and the `tsumugi` commands say to the work host of their
instance ([the hosts](sessions.md#the-hosts)), on its socket. Each message is
one JSON object on a line of its own.

## Hello

On every connection, before it is asked anything, the work host says which
versions of the protocol it speaks and which build of Tsumugi it is:

```json
{"speaks":[1],"build":"0.3.0 (v0.3.0-12-gabc123)"}
```

This line has the same shape in every version, so any build can judge any
work host by it. A version is a whole number, raised only when what the
protocol sends changes shape; the two sides work in the newest version both
speak.

A window keeps a work host of its own build that shares a version with it, and
replaces any other, which ends no session; where none answers, it starts one.
A command asks the work host it finds, of another build too, while they share
a version, and starts one where none answers. One that shares no version is
refused with a word to the user.

`{"op":"stop"}` asks the work host to stop, in every version: it answers
`{"stopping":true}` and goes. `tsumugi host stop` and `tsumugi host restart`
ask so.

## The work, as a window shows it

A window says hello in turn, naming the versions it speaks. The work host
welcomes it in the version they share, or refuses it, naming the versions it
speaks.

From version 109, desktop windows set `carries` to true in every `Watch`,
even when showing nothing. Phones omit it. The host sends window commands
such as browser operations to the oldest connection that sets this flag.
If none does, it falls back to the oldest window connection using an earlier
version, which could also be a phone. With neither, the command fails at once.

From version 112, terminal layout commands go to a desktop showing the
target or split anchor in preference to the oldest desktop. An older
destination requires an update. The window replies to each `Layout` event
with a `LayoutResult` ask bearing its call number. The host waits up to
three seconds. A split follows the patch listing its new terminal.

Welcomed, the window says what it shows, again whenever that changes: the
directories it has unfolded, the session its details describe, whether they list the
machine's agents, whether its picker is open, the terminals its tabs show. The host sends it the work as it shows it, whole, as a
snapshot, and from then on every change to that as a patch. Each patch is
numbered one past the one before it, and a snapshot carries the number of
the last change it holds, so a window applies each patch on top of the one
before it. A window that finds a number missing asks for the whole work
again, and takes what follows the new snapshot.

The desktop conversation view and board cards ask for recent messages first.
Scrolling up in a conversation or asking for earlier messages brings more
into view and keeps the reader’s place. A host that ignores this request
for a shorter transcript sends the whole conversation.

When the work host advertises version 51 and the agreed version is 51 or
later, a client watching patches can send `{"type":"watch_barrier","asked":1}`.
The host processes earlier watch requests and then queues
`{"type":"watch_barrier_ack","asked":1,"seq":4}`
after the patches it has produced for that window. The reply carries the
same request number and the current sequence of the window's work. Comparing
the sequence also detects a missing patch when no later patch arrives.

A window is never sent what its version cannot read: a work host leaves out
of the work what a window that speaks an older version does not know, so that
a window one version behind still shows the rest. A window that is sent work
it cannot read says so and stops, instead of waiting for work that will not
come.

A conversation a window shows grows as its session goes on, so a window that
speaks work protocol 32 or newer is sent what it gained, from the first
message that differs from what the window holds, and not the conversation
whole each time; the first it is sent, one that shrank or was rewritten, and
one of another conversation are sent whole, and so is every conversation to a
window that speaks an older version.

A client can name, for a conversation it shows, how many of its last messages
it wants at least. It is then sent the end of the conversation, from the start
of a turn where one begins not far before, and how many messages came before
that; what the conversation gains follows as above. To read further back it
names a larger number, and is sent the longer end whole. The phone does so,
as a long conversation is several megabytes and it is sent anew each time the
phone connects. A host too old to know of it sends the conversation whole.

A client that speaks work protocol 33 or newer can ask for the suggested
prompts of the sessions it names in what it shows
([suggested prompts](settings.md#prompt-suggestions)), and is told them with
the session's details: the one the agent itself suggests, and those a model
made for the turn that last ended. A client that does not ask, or an older one,
is told none.

A client that speaks work protocol 36 or newer is also told the rollup of a
session it shows that has others below it: the sessions it opened and the tasks
it queued, each with the sessions and tasks below it in turn
([the timeline](details.md#the-timeline)). It comes with the session's details,
as a change of its own beside the session's own timeline, and is none for a
session with nothing below it. A client that does not speak it is told the
session's own timeline alone.

A client that speaks work protocol 43 or newer can ask for the consumption of
a task it shows. It also receives the optional cache-write count and token
pricing in the conversation stats of a session it shows. Older clients receive
the earlier conversation stats and no task consumption.

Each window connected is told only of what it shows. A change one window
makes, such as a session started, ended or renamed, reaches every window that
shows it.

## Session notifications

Starting in work protocol 25, a client can greet the host as a session-state
subscriber. The host welcomes it, sends the current session states and waits,
and sends a fresh list when any of those entries changes. A ping on this
connection gets a pong. Clients continue to use the ordinary work greeting
with older hosts.

With work protocol 40, a session state can also carry the active choice
question and the agent that can answer it. The host sends these only to
subscribers that agree on version 40 or later. The question names the same
numbered wait as the conversation details and is answered through the
existing question ask. It can arrive or change on its own and is dropped
when the session stops waiting for input.

### Tests

- a session subscriber sees only changes to the states that can notify
- a question and its agent round trip in a session state
- a session state from before questions reads without a question or agent, and leaves both out when written
- a subscriber that speaks question states gets the active question of a waiting session
- an older subscriber receives neither the active question nor its agent
- a question-only change is sent to subscribers that can read it
- a background question read belongs to the wait it started in
- a question is dropped from the stream when its session stops waiting
- a session subscriber's ping returns only a pong
- a notification watch uses the lean greeting only with a host that speaks it
- a window that speaks an older version is not sent a memory tidy among the schedules
- a window that speaks the current version is sent every schedule
- suggested prompts are read only for the sessions a window asks for
- a window that speaks an older version is not sent suggested prompts
- a window that speaks an older version is not sent the rollup of a session's timeline
- a window that speaks the rollup version and shows the session is sent it, and one that shows another session is not
- a payload written before the rollup existed still reads, and has none
- clients without the timeline rollup can still speak to the work host
- a window that reads appends is sent only what a transcript gained
- a message changed after it was sent is sent again with what follows it
- a transcript that shrank, was rewritten or is of another conversation is sent whole
- a window that does not read appends is sent every transcript whole
- a window that wants the end of a conversation is sent it from the start of a turn, then what it gains, and more of it when it wants more
- a window that names no end for a conversation is sent all of it
- the end of a conversation keeps each picture with its message
- a transcript append goes on from the messages it keeps
- a transcript append that does not follow on from what is held is not taken in
- clients without transcript appends can still speak to the work host
- a snapshot or patch that cannot be read is told as an app too old for the host
- an event of a kind the window does not know is skipped

## Requests and asks

What a window does to the work, it sends as a request, and the host's change
comes back as a patch. What a window or a command waits for, starting a
session or a terminal, saving the settings, keeping a pasted image, running
a command, is an ask: the asker numbers it, and the host answers it once, by
that number, to the asker alone, with what came of it or why it failed. A
notice or a failure the host has for the user goes to the window whose request
it concerns.

The host numbers each wait of a session that waits on the user as it begins,
and every window is told the waits there are. A prompt sent to a session may
name the wait it answers; the host then types it only while the session
still stands in that wait with its turn ended, and refuses it otherwise, so a
wait answered from two places is answered once.

Beside the waits the host tells which of the sessions whose turn ended wait
for the user's reply and which only reported; a host that does not tell leaves
every such session waiting. A window or phone that does not read it keeps
reading the waits as it did.

## Answering a question

Work protocol 22 adds an ask that answers the question with options a session
of Claude Code waits on. It names the session and the wait as the tree's waits
number it, and either an option by the number its dialog draws, or words of the
user's own under the number drawn after the options. The host presses it in the
session's dialog only while the session still stands in that wait, asking a
question, and refuses it otherwise, so a question answered from two places is
answered once. A client negotiating an older version can still use the rest of
the work protocol.

Work protocol 24 adds an ask that answers every question of a call at
once. It names the session and the wait as the first does, and for each
question in the order the dialog draws them: whether the question takes
several options, how many options the dialog draws for it, the numbers of the
options chosen, and words of the user's own. The host presses the dialog's keys
question by question, ticking each option of a question that takes several and
moving on, and submits the dialog after the last, under the same condition as
the first ask: only while the session still stands in that wait. It refuses an answer with no question, a question
answered with nothing or with both a choice and words where it takes one, a
number the dialog does not draw, and words with nothing in them. A host of
version 22 or 23 knows only the first ask.

A question with options that Claude Code asks is in the conversation the host
reads as the call it is. When Claude Code has not written the call there by
the time the session waits, the host adds the call its hook told it of as the
conversation's last message, until the conversation holds the call, the call
returns or the session stops waiting on the question. A client needs nothing
more to draw it, and one of an older version draws it as it does any call of
the conversation.

Work protocol 39 also carries the active question in the session's details
for clients watching its conversation. The detail carries the number of the
wait it belongs to. Each question names its header, text, options and whether
it accepts several options or words of the user's own. The host removes
the detail when it can no longer identify an answerable question.

The existing answer asks still name the wait. The host checks the answer
against the current question before pressing its agent's keys, and a changed
question gets a new wait even if the session is still waiting for input.
A client negotiating an older version receives neither the question detail
nor changes to it and can continue using the Claude Code conversation.

## Mobile review

Work protocol 41 lets the phone read the selected session's changed files
and line diffs. It can start guide generation using the work host's recipe
and send a preview of the unresolved review comments to that session. The
phone uses the existing guide, comment and Viewed asks for the shared
review state. A phone negotiating an earlier version leaves out its Review
page and continues using the rest of the work protocol.

## Bot schedules

Work protocol 42 carries schedules that address a bot. A peer negotiating an
earlier version receives the schedules it can read.

## One-time schedules

Work protocol 96 carries [one-time schedules](schedules.md#one-time-schedules).
A peer negotiating an earlier version is not sent them, in the listing or in a
change.

## Merge readiness

Work protocol 44 adds the read-only ask for a worktree's current gate
status and local review, or for the worktrees in a task that have commits
to merge. A client sends the ask to a host that speaks version 44 or later.

## Worktree pins

Work protocol 45 adds the ask to set or clear the pin on a linked worktree.
A client negotiating an earlier version still reads the worktree's Git lock
and leaves the pin control unavailable.

## Pull request handoff

PROTOCOL 46 carries the pull requests linked to tasks and local issues in
the work snapshot and patches. A link identifies the GitHub repository and
pull request, gives its title and URL, and tells its
[stage](tree.md#pull-request-stages) when known. A client may declare which
linked pull requests it shows, or that its Overview shows the linked pull
requests awaiting review on this machine. The host shares the reads with
its existing GitHub views and can send stage changes without a change to
the task or issue state.

The desktop's GitHub write request carries `Reviewers { add }`, with the
names the user confirmed. The Ready action still sends `Draft { draft:
false }`. A peer negotiating an earlier version receives the work it can
read and neither sends the new sight fields nor offers the reviewers write.

## Pull request comments

`PULL_REQUEST_COMMENTS` is the next free protocol version after 46. It
shares the work host's [pull request feedback](review.md#new-pull-request-feedback)
with the window and phone. This has no sight fields. The watch belongs to
the host and runs independently of its clients.

The work snapshot has an optional `pull_request_inbox` array, empty when
omitted. `Change::PullRequestInbox` replaces that array. Each summary has
`pull` (the linked pull shape from [handoff](#pull-request-handoff), even
for a branch with no task link), `pending` (the number of unsent team
remarks), `latest` (the host's persisted increasing counter for new team
remarks on that pull request), and `draft_ready` (whether there is a new
session's draft). A summary is present while an open pull request has
pending team feedback or a draft. In the lean notification stream,
`Event::PullRequestCommentStates { pulls }` sends the initial list and
replacements, limited to summaries with pending team feedback. It carries
no comment bodies. An increase in `latest` identifies new feedback even
when the pending count is unchanged.

Clients work with the same summaries and ids on the same host:

- `Ask::ReadPullRequestComments { pull }`, with `pull` a `PullKey`, answers
  `Answer::PullRequestComments { pending, draft, projects, stale, send_unavailable }`
  for a pull request the host has linked or discovered through a worktree.
  `pending` lists remarks with `id` (opaque, unique within this pull request
  across kinds), `revision` (opaque), `kind` (`inline`, `review` or
  `conversation`), `author` (login or null), `body`, `url`, and optional
  `review_state` or `location`. The inline `location` has `path`, `side`,
  `start_line`, `end_line`, `quote`, `resolved` and `outdated` as in the
  [agent read tool](opening-sessions.md#reading-pull-request-comments).
  `draft` is null or `{ revision, worktree, text }` with the host worktree
  path and the prepared prompt. `projects` lists the ids of projects that
  hold the pull request's linked work or matching worktree. `stale` is
  true when the read could not refresh the last known feedback.
  `send_unavailable` is a reason string or null. Reading does not
  acknowledge feedback or use the draft.
- `Ask::SendPullRequestComments { pull, entries }` sends the nonempty set of
  selected `{ id, revision }` pairs from the read. The host checks the
  current pull, destination and revisions before accepting any. A revision
  covers the displayed text and context. The response is
  `Answer::PullRequestCommentsSent { delivery }`, where `delivery` is
  `session { session, queued }` or `draft { revision }`. `session` is the
  listed session id. A failed ask hands off none of the selected remarks.
  Those still available remain pending. A concurrent send or a retry after
  a lost answer cannot queue the same feedback a second time.
- `SessionStart.pull_request_comments_draft`, when supplied on the existing
  `StartSession` ask, carries `{ pull, revision }`. The host checks that
  the pull request is open, that the draft still belongs to the start's
  worktree and that the revision is current and unused. The start's prompt
  is the text the user chose to send. One successful start uses the draft.
  A failed start keeps it. A refused start reports why and the window
  keeps the text the user wrote.
- `Ask::RefreshPullRequestComments { project, bot, pull }` is used by the
  local bridge command. It names full project and bot ids and a `PullKey`.
  It schedules a read for matching watched work and answers `Done`. A
  paired client cannot use this local bridge entry.

An earlier peer gets no inbox field, change or notification event and
sends none of the new asks or start fields. It still has the work it can
read, including the version 46 links and stage updates where supported.
The host can keep following the branch's feedback while older clients are
connected.

## Answering a permission dialog

Work protocol 37 adds the request a session of Claude Code's permission dialog
asks about, and an ask that answers it. The request is told with the session's
details to a client that shows the session, and is none while the session
waits on no such dialog. It names the tool, what the dialog acts on (the
command, the path or the address), what else the call is given, whether the
dialog offers to allow the same for the rest of the session, whether the host
judges the call dangerous, and a number the host gave it. A client that does
not speak version 37 is told none and leaves the dialog to a window.

The ask names the session, the wait as the tree's waits number it, the
request's number, and the answer: allow once, allow for the session, or deny.
The host presses the key of the session's dialog for it only while the session
still stands in that wait, the request is still the session's, and the screen
shows the dialog the request is about with the answer among its rows. It
refuses an answer otherwise, an answer to allow for the session where the
dialog does not offer it or the call is dangerous, and a second answer to the
same request, so a dialog answered from two places is answered once. The
dialog of an agent other than Claude Code is refused.

## Profiles with usage limits

Work protocol 23 adds an ask that lists the profiles whose agent has usage
limits: each profile's name, agent, the login its limits are of, whether its
usage is polled, and whether its login is signed in. The limits themselves
are not in the answer; a client takes them from the work the host keeps, once
it declares that it lists the environment's agents, as
[the details](details.md#usage) say. A client negotiating an older version can
still use the rest of the work protocol.

## Phone-guided profile login

Work protocol 21 adds asks to list supported profiles with their login
standing, start a login for a profile, read its progress, supply a code and
cancel it. The host accepts these asks on greeted, paired connections that
negotiated the feature. A client negotiating version 20 can still use the
rest of the work protocol.

The client supplies a fresh, unguessable attempt key. The work host answers
with the challenge only to an ask for that attempt, including after a fresh
paired connection. One phone-guided login can run at a time on the host.
Login asks and answers stay out of the mutation ledger, snapshots and
patches. The host drops the challenge when the attempt ends.

## Issues in the work

The work a host tells carries every local issue with its number, the one
`tsumugi issue list` shows, which is never given to another issue. An issue
saved from a paired phone is an ordinary save of an issue by an id its client
chose, sent as an idempotent mutation request; the same id with the same
request saves nothing twice, and with another request is refused. A host that
sends no number sends 0.

## Keeping a file

A client on another machine than the work host's keeps a file there with an
ask that carries the file's name and its bytes in base64, and says whether the
file is to outlast the prompt. The host answers with the path it saved the file
at, on the work machine. A file kept for a prompt is kept as the prompt's
pasted images are, and removed after the same week; a file kept to outlast it,
for an issue or a task, is kept as their images are, for as long as the host
keeps its data.

The host never takes the name as a path: it keeps only the last part of it,
made safe, under a name of its own that no other file shares, so that a name
that is sent twice keeps two files and none overwrites another. The name's
extension stays, for the agent to tell what the file is.

One ask fits the size the host admits a change at, so a file of more than
750 KiB is refused by the host with a word to the user, and a client checks
the size before it sends. Larger files are not kept.

A client does not send the ask to a host older than this, which speaks version
35 and not before; it tells the user to update the work machine instead.

## When the work host goes

A window that loses its work host connects again, starting one where none
answers, says hello, says what it shows, and is sent the whole work afresh.
An ask it sent and that was not answered fails, with a word to the user: it
is not known to be done. The sessions' tools, which reach the work host
apart from this protocol, wait a few seconds for a new one before they fail.
Nothing of the work goes with a work host: what it keeps between runs is on
disk, the rest it reads again, and the sessions run on in the terminal host.

## Tests

- linked pull request identities, titles and stages round-trip with task
  and issue work, and a stage patch keeps the task's state
- the phone's Overview and linked pull requests in sight round-trip as
  refresh demand and dropping the demand cancels refreshes from that view
- a reviewer write round-trips with the confirmed names and is offered only
  when the host speaks the pull request handoff version
- an earlier peer receives the ordinary work without pull request handoff fields
- the pull request inbox round-trips with the work snapshot and a replacement
  patch can add or clear its rows without changing tasks or stages
- notification summaries carry no bodies and advance even when a new remark
  and a send leave the pending count unchanged
- comment reads, revision-bound sends, both delivery answers and the optional
  draft start field round-trip at `PULL_REQUEST_COMMENTS`
- competing starts take a draft only once. A refused or failed start keeps
  the draft available and starting with an old revision is refused
- the bridge refresh ask requires the local command entry and valid project
  and bot identifiers, and never makes unwatched work eligible for polling
- earlier peers omit the inbox, notification event and new asks and retain
  the handoff they already support
- phone login requires a greeted paired connection speaking the login version
- login secrets cross the wire with redacted debug output and stay outside mutations
- a fake Claude CLI receives one complete code in its profile's environment
- a fake Codex CLI supplies a device code and takes completion from the browser
- only the attempt that started the login can read it or stop it
- cancelling or timing out clears the challenge and releases the host to start another login
- stopping the work host ends its pending login
- a login program's raw error is kept out of the failure sent to the client
- an answer to a question names its wait and reads back as it was sent
- clients without question answers can still speak to the work host
- only a choice for the current question of a session asking one answers it
- a question answered once takes no second answer
- a changed question gets its own wait even while the session keeps waiting for input
- a question is dropped once its session stops waiting for input, and taking it then fails
- a question's details are kept per session, replaced or cleared, and read back as sent
- a client that does not speak question details agrees on an older version and receives none
- peers with question details can connect when only one speaks mobile review
- mobile review reads and mutations round-trip
- Codex's tool question takes words of its own in the extra row after the listed options
- a question's details are sent only to clients that watch the session and speak the question detail
- a Codex rate-limit choice yields the title, question and all three options from the live dialog
- a list in the transcript, an unrelated picker and a partial rate-limit dialog yield no question
- each page of a Codex tool question matches the visible question and choices to its pending rollout call
- Codex's rate-limit choice accepts by number, and its tool question moves from the selected row and submits
- an answer to several questions names its wait and reads back as it was sent
- clients without the answer to several questions can still speak to the work host
- an option is pressed by its number alone, and one's own words are pasted under the number drawn for them and entered
- a number a dialog does not draw and empty words are refused
- a question that takes several options is answered by ticking each and moving on
- choosing every option sends them all without typing into the next prompt
- the words of one's own in a question that takes several options are written on the row after its options and kept
- a dialog with several questions is answered question by question and submitted after the last
- a single question that takes one option is answered without a submit
- an answer with no question, a question answered with nothing or with both a choice and words, and a number the dialog does not draw are refused
- an answer to a permission dialog names its session, wait and request and reads back as it was sent
- clients without the permission answer can still speak to the work host
- a window that speaks an older version is not sent a session's permission request
- a payload written before permission requests existed still reads, and has none
- a request is kept by session and replaced or cleared as it changes
- the hook of a permission dialog tells what it asks about and returns at once
- only Claude Code's permission request is kept
- a request is let go when its session stops waiting on a permission, goes on, or waits on another dialog
- a tool's command, path or address is the target of a request, and what else it is given is its text, cut at a limit
- a command that deletes recursively, force-pushes, resets hard, formats or writes a disk, or pipes a download into a shell is dangerous, and a command that merely mentions one is not
- allow once is pressed by 1, deny by Escape, and allow for the session by the number the dialog draws for it
- the dialog is found on the screen by its numbered rows after a question, wherever a box drawn around it, a pointer or an indent put them
- an answer is refused when the screen shows no dialog, another dialog than the request's, or no row for the answer
- an answer to allow for the session is refused where the dialog draws no such row, and for a dangerous request
- an answer for a request already answered, a wait that moved on, or another request of the session is refused and presses nothing
- the work carries each local issue's number, and an older host's issues read as number 0
- an issue saved twice by the same id is saved once

- the profiles ask lists the profiles with limits and their logins, and reads back as it was sent
- clients without the profiles ask can still speak to the work host
- a profile whose login is signed out is told apart from one that was not probed
- a login found signed in is not probed again for five minutes, unless its profile's launch changed; any other standing is probed at each ask

### Keeping a file

- a file kept for a prompt and one kept to outlast it read back as they were sent
- a file's bytes are saved under the name sent, in the directory its use names, and its path is the answer
- a name's directories, separators, control characters, leading dots and `..` are dropped, and another unsafe character is replaced
- a long name is shortened and keeps its extension, and an empty name is kept as `file`
- two files of one name are kept apart and neither overwrites the other
- a file larger than the limit, and bytes that are not base64, are refused and nothing is written
- a file of exactly the limit is kept, and its ask fits the size a change is admitted at
- a file kept for a prompt is removed after a week, and one kept to outlast it is not
- a host speaking a version before 35 is not sent the ask
- the ask for a bot's Home Chat standing reads back as sent, is no mutation, and work protocol 49 follows 48

## Bot connector sign-in

Work protocol 48 adds `Ask::ReadBotConnectors { project, bot }`, which
answers `Answer::BotConnectors { connectors }` with, for each connector of
the catalog, its `id`, `label`, whether it is `enabled` for the bot, whether
its `client` is kept, whether it is `signed_in`, and a `sign_in` script: a
shell script that signs the bot in on the work machine, to be run in a
terminal there ([connectors](bots.md#signing-in)). The answer never carries
a secret or a token. A client negotiating an earlier version does not offer
the sign-in.

## Bot Home Chat standing

Work protocol 49 adds `Ask::ReadBotChat { id }`, which answers
`Answer::BotHomeChat { exists }`: whether the Home Chat of the bot of `id`
runs or would be resumed when its row is opened, by the work host's own rule
([switching](bots.md#switching-a-home-chat)). A Home Chat a switch set aside,
and a bot that has held no conversation, are `false`. A client negotiating an
earlier version does not send the ask; the bot sheet then offers a switch
only where the tree shows a Home Chat running.

## Checked bot edits

Work protocol 50 adds an optional `was` to `Ask::EditBot`. It carries the
name, description, role, profile and model that the editor opened with.
The host compares them with the stored fields as part of the write and
returns `Answer::Failed` if they differ, the bot is gone or its project is
archived. Clients negotiating earlier versions omit `was`. An edit that
omits it keeps the earlier behaviour.

### Tests

- a checked edit and an edit without a baseline both round-trip
- a checked edit compares and writes in one transaction and refuses an archived project

## Mobile work-machine settings

Work protocol 55 adds `Ask::ReadMobileSettings` and `Ask::PatchMobileSettings`.
Machine settings require negotiated version 104 (PRESETS) and explicit
advertisement of mobile settings. Older clients receive the unsupported
answer for mobile settings and desktop settings writes. General carries language and opener consultation. A presets patch
replaces the ordered array of named targets, including their fallbacks.
A new session can name a preset. Legacy StartLeader requests are refused.

`Ask::ReadMobileSettings` answers `Answer::MobileSettings` with curated
work-machine settings, startable profiles with their discovered models, an
optional configuration error, and an opaque revision fingerprint of
`settings.toml`. Raw configuration text, environment variables, execution
commands and login folder paths are omitted.

Work protocol 94 adds `usage_guard.agents`. A phone only sends overrides
when the host includes this list in its snapshot. A patch replaces the
list, an empty list clears it, and omission preserves stored overrides.

`Ask::PatchMobileSettings` is a mutation carrying `expected_revision` and a
partial patch of changed fields. Under the same settings file lock as
`Ask::SaveSettingsChecked`, the host compares the current revision, refuses a
stale write with `Answer::MobileSettingsConflict` carrying the latest snapshot,
validates and applies only the provided fields onto the stored settings, and
answers `Answer::MobileSettingsSaved` with the updated snapshot.

### Tests

- older peers cannot overwrite presets with legacy leader settings
- reading mobile settings omits raw commands, environment variables and login paths
- patching mobile settings applies only changed fields, preserves hidden and desktop-only settings, and rejects stale revisions and invalid values

## Mobile readiness

Work protocol 58 adds `Ask::ReadMobileReadiness { path }`, which answers
`Answer::MobileReadiness` with the merge readiness the
[Details readiness component](details.md) shows, for a worktree or for a task
folder. Because protocol 57 shipped before 58 was implemented, peers must
explicitly advertise version 58 in `Hello.speaks` in addition to negotiating
it or newer before using the ask; a host that does not refuse it with a
failure. The ask reads, never mutates, and the host reads only when asked: no
background polling is added for it.

The judgement is the window's, not a second one. The work host feeds the
facts it read to the same function the window uses, so the rows, texts, tones
and the summary agree with the desktop, and a client never decides a
threshold. The answer carries:

- `path`, its `target` (`worktree` or `task_folder`), the `head` commit the
  facts were judged for (none when it could not be read), `read_at_ms` (the
  host's time of reading), the `counts` of `blockers` and `warnings`, and the
  `summary` the window would say ("Ready to merge", "1 blocker, 2 warnings").
- `checks`, in the window's order. Each has a stable `kind` (`working_copy`,
  `conflicts`, `base`, `gate`, `github_checks`, `local_review`,
  `github_review`, `task_worktrees`, `overlap`), its `label` and `text`, its
  `tone` (`blocker`, `warning` or `okay`), its `source` and its `links`. A
  check still running or queued is `warning` with `pending` true (omitted
  otherwise), so that an app that does not know the field still reads it as
  not ready; an app that does draws it as work in progress. The `summary` of
  pending checks alone says the same, and the `warnings` count includes the
  pending checks, as every app has counted what keeps a path from ready.
- the `source` of a check, which says what the host could read: `read`,
  `not_configured` (the repository has no gate), `not_applicable` (no open pull
  request for the branch, or a task check on a worktree) or `unavailable` with
  a short `reason` (a read that failed). Only a `read` check has a `tone` and
  counts; the others have none, so a failed read is never shown as passed. The
  window keeps drawing only `read` checks.
- `links`, which open what the check is about: the pull request, a failed
  GitHub check's details or log address, the unresolved review threads' pull
  request, the local review's first change to open in the phone's Review, and
  a task's worktree. An address the host did not have is not made up. A check
  whose links could not be read says why in `links_unreadable`; one with
  neither has no link to give. A failed gate has no link: the run's output is
  kept in a terminal of the desktop, which `log_on_desktop` says.
- for a task folder, `worktrees`: every managed worktree of the task, with its
  repository's name and root, branch and commits ahead, and whether it is
  unmerged, so that the phone can ask for each one's readiness; and the
  `overlaps` already shown to the window, each also a warning among the
  `checks`. The checks that cannot apply to the path, as a task's worktrees
  to a worktree and a working copy to a task folder, are `not_applicable`.

The gate belongs to the commit the answer is judged for: a verdict recorded for
another commit is never shown as the current one, and a head that could not
be read leaves the gate `unavailable`.

### Tests

- readiness through the shared report reads as the window's rows for failed and pending checks, each gate state, a gate of an older head, open comments and threads, an operation, conflicts and commits behind, and a task with several worktrees
- a repository with no gate is `not_configured`, a branch without an open pull request is `not_applicable`, and a failed GitHub read is `unavailable`, never okay
- the ask and every answer field, tone, source and link round-trip, and a tag never collides with a field name
- a pending check is told as a warning with `pending`, a payload without the field reads as not pending, and the counts and a pending-only summary keep an old app reading it as not ready
- mobile readiness requires explicit version 58 advertisement even when both peers speak 57, and an old peer's ask is refused with a failure
- the host reads a worktree's working copy, branch, head and gate once, and drops a gate verdict for another commit
- a task folder lists all its worktrees, ahead or not, and its overlaps

## Editing the predecessors of an issue

Work protocol 61 lets `Ask::OrderLocalIssue` carry `expected_after`, the ids
of the issues the client saw the issue follow. The host compares them, as a
set, with the issue's list inside the transaction that saves `after`, and
refuses the ask, saving nothing, when they differ. Without it the ask writes
as it always did. Because 60 is held for another change, peers must explicitly
advertise version 61 in `Hello.speaks` in addition to negotiating it or newer
before a client sends `expected_after`: a host that does not know the field
would ignore it and save unchecked, so a client does not send the ask to a host
that has not advertised 61, and tells the user the work machine needs updating.

### Tests

- editing predecessors requires explicit version 61 advertisement even when both peers speak 59
- `OrderLocalIssue` round-trips with and without `expected_after`, and an ask written before it still reads

## Signing in to a bot's connectors

Work protocol 59 adds the asks the bot sheet signs a bot in to a connector
with, described in [bots](bots.md#signing-in): `SetBotConnectorClient` keeps
the OAuth client, `StartBotConnectorLogin` begins a login and answers
`Answer::BotConnectorLogin` with the address to open and the redirect
address, `FinishBotConnectorLogin` takes the address the browser was
redirected to, and `SignOutBotConnector` forgets the tokens. Because protocol
58 shipped before 59 was implemented, peers must explicitly advertise version
59 in `Hello.speaks` in addition to negotiating it or newer before using
them; a host that does not refuses them with a failure, and the sheet falls
back to the script `ReadBotConnectors` answers.

The client's secret is a `Secret`: it is written plainly on the wire and
never in debug output. None of these asks is a mutation, so none is journaled
or kept for replay, which would keep the secret. The work host's answers
hold no secret, verifier or token.

### Tests

- connector sign-in requires explicit version 59 advertisement even when both peers speak 58, and an old peer's ask is refused with a failure, also inside a stamped request
- every sign-in ask and answer round-trips, none is a mutation, and the debug output of the client secret's ask does not show it

## Managing skills

Work protocol 62 adds the asks that list, read, install, update, search for,
fetch and delete the skills on the work machine, described in
[skills](skills.md#managing-skills-from-a-window-or-a-phone). Because 60 is
held for another change, peers must explicitly advertise version 62 in
`Hello.speaks` in addition to negotiating it or newer before using them; a
host that does not refuses them with a failure, also inside a stamped request.

Every place is named by the `id` the listing gave it, never by a path, so an
ask can reach only a folder the host lists; an entry is a place and a folder
name.

- `ListSkills` answers `Answer::Skills(SkillInventory)`: the places, each
  skill found in them, and every shipped skill with its standing in each
  profile and the common place.
- `PreviewSkill { place, name }` answers `Answer::SkillPreview`.
- `ChangeShippedSkills { skills, places, update, force }` answers
  `Answer::ShippedSkills { outcomes }`, one per skill and place. An empty
  `skills` is every skill; an empty `places` is, for an `update`, every place,
  and else every profile whose agent's state folder exists.
- `SearchSkills { query }` answers `Answer::SkillSearch { results }`.
- `CheckSkillUpdate { place, name }`, from version 101, answers
  `Answer::ExternalSkill { skill }` with a `Proposal` whose `token.update` tells
  the installed commit, whether the copy was edited and which files change.
  `InstallExternalSkill` with that token replaces the skill and answers where
  the `backup` is.
- `ResolveExternalSkill { source, skill, reference, name, target }` answers
  `Answer::ExternalSkill { skill }`, which is `Proposal` or `Choose`. It writes
  nothing.
- `InstallExternalSkill { token, confirmed }` takes the `token` of a proposal
  and answers `Answer::SkillInstalled`; it fails unless `confirmed` is true.
- `DeleteSkill { place, name }` answers `Answer::SkillDeleted`.

The first four asks read, and are not mutations; the others are. A failure of
any of them is `Answer::Failed` with a sentence the user can read, such as a
network that cannot be reached.

### Tests

- managing skills requires explicit version 62 advertisement even when both peers speak 61
- skills asks are refused without the advertisement, also inside a stamped request
- every skills ask and answer round-trips, an ask sent with only what it needs still reads, and a tag never collides with a field name of an answer
- the reading asks are not mutations and the changing ones are
- the asks list, preview, install, update, delete, search, propose and install an external skill through the host's answer, against a network that is given
- the places are the profiles' folders, the common one, the repositories' and the bots', and a project that is archived or a repository of another environment has none

## Resuming a review

Work protocol 66 adds the asks behind [resuming a review](review.md#resuming-a-review),
[changes since the last review](review.md#changes-since-your-last-review) and
the [comment history](review.md#comment-history). Because 65 is held for
another change, peers must explicitly advertise version 66 in `Hello.speaks`
in addition to negotiating it or newer before using them; a host that does not
refuses them with a failure, also inside a stamped request, and the rest of
the review works as it did. Every ask names the change by a `ReviewScope`, the
worktree and compared revision the review page was opened on.

- `ReadReviewResume { scope }` answers `Answer::ReviewResume`: the position's
  `revision` (0 before any move), the current guide's `guide` version if there
  is one, and a `state` of `unread`, `continue { position }` or
  `gone { reason, previous, re_review, missing }`.
- `MoveReviewPosition { scope, guide, based_on, position }` answers
  `Answer::ReviewPositionMoved { accepted, resume }`. It is accepted only when
  `based_on` is the current revision and `guide` the current guide version;
  otherwise nothing is written and `resume` is the current answer.
- `ReadReviewSince { scope }` answers `Answer::ReviewSince`, whose `token`
  names the state it describes.
- `ConfirmReviewPoint { scope, token }` answers
  `Answer::ReviewConfirmed { confirmed, since }`; it confirms only while
  `token` is still the current state.
- `ReadReviewCommentHistory { scope }` answers `Answer::ReviewCommentHistory`.
- `ReadMobileReview` reads `resume`, `since` and `comments` of the selected
  session's current change with the same answers.

The three reads are not mutations; moving and confirming are.

### Tests

- resuming a review requires explicit version 66 advertisement even when both peers speak 65, and an old peer's ask is refused with a failure, also inside a stamped request and for the mobile reads
- every resume ask and answer round-trips, and a tag never collides with a field name of an answer
- the reads are not mutations and the move and the confirmation are

## Model efforts on the phone

Work protocol 68 lets the phone choose a model by what the provider says of it
and choose the reasoning effort that model takes, in the bot sheet and in the
work machine's settings. Because 67 is held for another change, peers must
explicitly advertise version 68 in `Hello.speaks` in addition to negotiating
it or newer before the phone offers or sends an effort; to a host that does
not, the phone offers none and sends none, which that host would drop without
saying so. The rest of the editors work as they did.

No ask is added; the curated settings and the bot asks carry the effort in
fields an older peer leaves out and ignores:

- each model of a profile in the settings snapshot names its `description`,
  the `efforts` it takes (none when it takes none) and the `default_effort`
  the provider says it runs at
- each profile names `agent_efforts`, the efforts its agent takes for a model
  the provider did not list or while it has not answered, so the phone never
  works the list out itself
- a model target of the suggestions generator and of presets names an
  `effort`, empty for the profile's own; the suggestions generator keeps none
- a patch of a profile's options names the Claude `effort` apart from the
  options, empty clearing it; a patch that names none leaves the effort the
  host has, as the patch of a phone that does not speak 68 always does
- an edit of a bot sends the effort in its fields and in the baseline it was
  opened with, so an effort cleared on the phone is cleared on the host

The host refuses an effort the provider says the chosen model does not take,
in a preset and in a profile's options, and writes nothing. An effort for
a model the provider has not listed, or a profile it has not answered for, is
not refused.

### Tests

- a snapshot or patch written before 68 reads with no efforts, and every new field round-trips
- the phone offers and sends efforts only to a host that advertised version 68 itself
- a preset's effort is shown, saved, and refused for a model that does not take it
- a Claude profile's effort set from the phone is saved, cleared by an empty one, and kept by a patch that names none
- saving a bot from the phone sends its effort, and clearing it is sent as a clearing

## Pausing a session and using session and terminal consoles

Work protocol 69 lets a phone pause a working session and look at the screen
of its agent's console when the conversation does not say why it stands still.
Because 67 is held for another change, a phone uses these asks only with a host
that advertised version 69 in `Hello.speaks` and negotiated it or newer; to any
other it sends nothing and says that the work machine is too old.

Three asks are added. None is a mutation: each acts on the console now, so it
is not kept in the journal and a lost answer is never replayed.

- **Interrupt** names a session. The host sends the agent's own key for
  stopping its turn, which is `Esc` for Claude Code, Codex, Antigravity,
  OpenCode and Pi. It never sends `Ctrl+C`, which can end the agent. Cursor
  takes `Ctrl+C` for it and a program of any other kind has no key known to be
  safe, so those are refused. The host interrupts only a session that is
  working and at no rest, and refuses one that waits on a dialog, which the key
  would answer.
- **Read the screen** names a session and answers the rows of its console as
  they are drawn now, each with its styles as escape sequences, and when the
  host read them. The size of the console is never changed, so the window's
  own view of it stays as it was; a phone reads the rows as they are.
- **Send keys** names a session and keys from a closed set: `Esc`, `Up`,
  `Down`, `Left`, `Right`, `Tab`, `Enter` and `Ctrl+C`, a few at a time. They
  are sent in order as typed keys, never as text.

The host refuses all three for a session it does not know and for one at
rest, and the answer says why. An interrupt that reached the console is
answered done; one the console may not have taken is answered unconfirmed.

A phone that negotiates at least 100 with a host advertising both 69 and
100 can also send Backspace, Space, Shift+Tab and Ctrl+D, and paste text
into a live session with an optional Enter afterwards. The text ask is a
stamped mutation. Repeating the same stamped request never types it twice.

A phone can also read and type into independent shells and commands when
the host advertises 110 and the peers negotiate at least 110.
`ReadTerminalScreen`, `SendTerminalKeys` and `SendTerminalText` use the
terminal ID from the listing. `TerminalScreen` carries the same styled rows
and capture time as a session screen, plus the program title and exit status
when known. Reading leaves the terminal at its current size.
An exited command keeps its screen and refuses input. Sessions and
independent terminals accept only their own IDs.

As with session input, only text carries a mutation stamp. The phone keeps
no journal of console input and reports a lost confirmation as uncertain
without typing again.

### Tests

- every original ask and answer round-trips, none is a mutation, and no tag collides with a field name
- a phone sends none of the asks to a host that did not advertise version 69
- the interrupt key is `Esc` for the agents that take it, and none for Cursor and any other program
- an interrupt is refused for a session that is not working, one at rest, one waiting on a dialog and one that does not exist
- reading the screen of a session at rest or unknown is refused, and sends nothing to its console
- keys outside the set, more keys than one ask may carry, and an empty list are refused
- the phone reads the styles of a row into coloured runs and drops every other escape sequence
- the phone offers to pause only a working session of an agent that has a safe key

## Reading a review's uncommitted changes alone

Work protocol 70 lets a phone say what a review's change is compared with and
read a worktree's uncommitted changes alone instead of its whole change. The
whole change stays the default, the one every other reader of the worktree
takes, against the base the host resolves for it. Because 67 is held for
another change, a phone asks for the uncommitted changes only of a host that
advertised version 70 in `Hello.speaks` and negotiated it or newer; a host that
did not is sent no range, and would answer the whole change to one. The host refuses such an ask from a peer that
did not advertise it with a failure, also inside a stamped request.

The range is named by `range`, `worktree` or `uncommitted`, on the three asks
of the selected session's review: `ReadMobileReview`, `StartMobileReviewGuide`
and `SendMobileReview`. It is left out where it is `worktree`, so those asks
are as they were. It decides the change every read of the review is of: the
overview, a file, the position, the changes since, the comment history, the
guide to generate and the review to send. A `ReviewScope` the phone holds is
refused as moved when it is not the change of that range now. The count on the
session's button is of the whole change whichever range is asked for.

`MobileReviewOverview` says what it is of: its `range`, and `worktree_base`,
what the worktree's own change is compared with, left out where it has none
and is its uncommitted changes alone. Both are left out of an answer of a host
before 70, and an overview that names neither is the whole change.

### Tests

- version 70 requires an explicit advertisement even when both peers speak 69
- an ask or overview without a range reads as the whole change, and one of the whole change is written without it
- a review of the uncommitted changes alone is refused for a peer without the advertisement, also inside a stamped request, and the whole change is not
- the change of each range is its own, and a scope of one is refused as moved for the other
- a worktree with no base has one change whichever range is asked for, and the count stays that of the whole change
- the phone sends no range to a host that did not advertise version 70

## Held starts

Work protocol 75 tells a client of the starts the
[usage guard](resource-limits.md#usage-left) holds. 73 and 74 are held for
other changes. The tree's work carries `held_starts`, and the `held_starts`
change replaces the list; a host sends neither to a peer that negotiated an
older version. Each says what waits, the profile it waits on, the limit and
how much of it is left, when it resets, whether it is `paused` until then, the
issue or the session it belongs to, and a `question` of the same shape as a
session's.

A client answers with `AnswerQuestions`, naming the held start's `id` in place
of a session and the question's `wait`. An answer to a question that has been
answered, withdrawn or replaced is refused.

The session-state stream of version 75 lists each start that asks beside the
sessions, as one waiting for input with its question, so a client that only
follows states tells of it as of any other. One that is paused is not listed.

Android's machine settings carry `usage_guard`, and their patch the fields of
it that changed. A host before it sends none, and the phone then offers no
such settings.

### Tests

- `a_held_start_crosses_the_wire_and_work_written_before_it_reads_with_none`
- `a_held_start_is_told_only_to_clients_that_can_read_it`
- `a_host_that_speaks_76_still_speaks_75_with_a_peer_that_stops_there`
- `an_answer_to_a_held_start_is_taken_once_and_an_old_wait_is_refused`
- `the_usage_guard_crosses_the_wire_and_a_snapshot_without_it_reads_with_none`

## Reading every project's progress as a bot

Work protocol 76 adds `Ask::SetBotCrossProjectRead { id, on }`, which turns a
bot's reading of [every project's progress](bots.md#other-projects) on or off.
The bot in the work carries it as `cross_project_read`, left out while off, so
an older window or phone reads the bot as before. A window or a phone asks it
only of a work host that advertises version 76 itself.

### Tests

- the switch for other projects requires explicit version 76 advertisement even when both peers speak 72
- the ask reads back as sent and a bot is sent without the setting while it is off

## Reading the reports of scheduled runs

Work protocol 77 reads the words of a [report](schedules.md#reports) with
`ReadReport`, by the report's `id`, answered with `Report`: the report and its
`body`. A client asks only a host that advertised version 77 in `Hello.speaks`
and negotiated it or newer, because versions below it are spoken without it.
The host refuses the ask from a peer that did not, also inside a
stamped request, and says that a report is gone when it is.

What tells one report from another needs no version. `TreeChange::Schedules`
carries `reports`, every report kept without its body, the newest first, and a
group of the Catch Up snapshot carries `reports`, those since the checkpoint.
Both are left out when empty, and a peer that does not know them skips them.

### Tests

- version 77 requires an explicit advertisement even when both peers speak 72
- a report and the asks for it round trip, and a schedules change and a Catch Up group without reports read as having none
- a report is refused for a peer without the advertisement, also inside a stamped request

## Starting a bot on an event

Work protocol 78 adds `Ask::SetTrigger { trigger }`, which keeps what an
[event](event-triggers.md) starts in a project. A `trigger` names its `project`,
its `source` (`github_review_comment` or `github_check_failed`), the `bot`, its
`mode` (`investigate` or `draft_fix`), `cooldown_minutes` and whether it is
`enabled`; it replaces the one kept for the same project and source. A window or
a phone asks it only of a work host that advertises version 78 itself, since
versions below it are spoken without it.

A project in the work carries its `triggers`, left out when it has none. A Catch
Up event of a task an event started carries `trigger`: the `source`, `mode`,
`subject`, `url`, `items` and, once the task ended with one, the `report`. An
older peer skips both.

### Tests

- event triggers require explicit version 78 advertisement even when both peers speak 76
- the ask reads back as sent, a project without triggers is sent without the field and a run reads back with and without its report
- the phone offers and sends the ask only to a host that advertised version 78

## Correcting dictation

Work protocol 79 adds `Ask::RefineVoiceInput { session, raw_text,
existing_text }`, which corrects what a phone
[heard](android.md#dictation). `raw_text` holds one stretch of speech to a
line, and `existing_text`, left out when empty, what the draft already held. The
host answers `Answer::Told` with the corrected words alone, without the existing
text, or `Answer::Failed`, after which the client keeps the words it heard. It
answers within 45 seconds, waiting included.

The ask is not a mutation: it changes nothing, is never journaled and is never
sent again. A client asks it only of a host that advertises version 79 itself.

Android's machine settings carry `voice_input` with the chosen `refiner`, none
while the host chooses by itself, and their patch sets or clears it. A host
before 79 sends no `voice_input`, and the phone then offers no such setting.

### Tests

- correcting dictation requires explicit version 79 advertisement
- the ask reads back as sent, is not a mutation, and leaves out an empty draft
- the prompt holds the project, bots, tasks, resources, files and last messages, within its bounds
- the prompt gives speech and context as data and forbids answering
- an empty answer, one far longer than what was said and a failed run are failures
- speech that is empty or too long is refused before a model is run
- without a choice the suggestions model is used, else the default profile
- the refiner crosses the wire, is set and cleared by a patch, and a snapshot without it reads with none

## Talking to a bot from a widget

From work protocol 92 a client asks a bot by its address, without watching its
sessions. `Ask::ReadBotLatestReply { project, bot }` is not a mutation and
answers `BotLatestReply`: `chat`, the Home Chat as the notification stream tells
of a session, absent when none is listed, and `reply`, the latest reply of its
conversation, cut at 32 KiB, absent when none can be read.

`Ask::PromptBot { project, bot, text }` is a mutation. The host starts or
resumes the Home Chat when it is not running and types `text`, which is the
user's own words, into its prompt, queueing it while the agent works. It answers
`BotChat` with the session once the message is typed or queued. A Home Chat
that waits for the user at a dialog is answered `Failed` and takes nothing.

The session states of the notification stream carry `home_chat`, the `project`
and `bot` of a session opened as a Home Chat, and leave it out otherwise.

### Tests

- both asks read back as sent and require explicit version 92 advertisement
- a session state without `home_chat` is written as before and reads with none
- the latest reply is the last thing the agent said, not its thinking or a tool

## Reading an ended session

Work protocol 80 adds `Ask::ReadEndedSession { code }`, which reads the
[summary of an ended session](sessions.md#an-ended-session) by the code it
keeps, answered with `EndedSession`: its `code`, `name`, `agent`, `profile`,
`cwd` and `started_ms`, how it ended as `end` (`completed`, `failed`, `exited`,
`interrupted` or `ended`), its `timeline` and its `resume`, which is either
`ready` with the `past` conversation `StartSession` resumes or `refused` with
the reason. `model`, `ended_ms`, `report` (`succeeded`, `summary`, `files` and
`at_ms`), `exit_tail`, `preview` and `issue` (`id`, `number` and `title`) are
left out where they are not known. A session that runs, and a code no session
had, are answered with `Failed`. The ask is not a mutation. A client asks only a
host that advertised version 80 itself, since versions below it are spoken
without it, and the host refuses it from a peer that did not, also inside a
stamped request.

For each conversation in sight, the details carry `EndedCodes { session, codes }`,
the ended sessions among those whose code the conversation quotes in inline
code, limited to the ones a client may link. They are sent only to a peer that
negotiated version 80 or newer, and follow the sessions as they end.

A Catch Up event of a failed session carries the session's `code`, left out when
it is not known. An older peer skips it.

### Tests

- reading an ended session requires explicit version 80 advertisement
- the ask is refused for a peer without the advertisement, also inside a stamped request
- the ask and its answer read back as sent, the ask is not a mutation, and an answer with only what must be there reads with nothing else
- the summary holds the report, the timeline, the exit and the issue of a session that ended
- a session whose log and worktree are gone is summarized from its record, saying why it cannot be resumed
- a code no session had, and that of a session that runs, are refused
- the ended codes hold only quoted codes of related or recent sessions that ended
- the ended codes are sent only to a window that can read them, and only for a conversation in its sight

## Summarizing an ended session

Work protocol 81 adds `Ask::SummarizeEndedSession { code }`, which asks the
host for the [summary](sessions.md#an-ended-session) a model writes of an ended
session, from what `ReadEndedSession` reads of it. The host answers
`Answer::Told` with the summary in the language set for the user, or
`Answer::Failed` with the reason, as for a session that runs, a code no session
had, a model that could not be run or did not answer within 60 seconds,
waiting included. A summary written before for the same record in the same
language is answered at once without running a model, and a failure is not
kept.

The ask is not a mutation: it changes nothing, is never journaled and is never
sent again. A client asks it only of a host that advertised version 81 itself,
since versions below it are spoken without it, and the host refuses it from a
peer that did not, also inside a stamped request.

### Tests

- summarizing an ended session requires explicit version 81 advertisement
- the ask is refused for a peer without the advertisement, also inside a stamped request
- the ask reads back as sent and is not a mutation
- the prompt holds the report, timeline, end, exit and conversation as data, within its bounds, and asks for the language given
- the language is the one set, else the locale's
- a summary is written once for the same record and language, again for another, and a failure is not kept
- an empty answer and a failed run are failures

## Lesson candidates

A group of the Catch Up snapshot carries `lessons`, the pending
[lesson candidates](lessons.md) of its project, oldest first, left out when
there are none; a peer that does not know them skips them. Each has its `id`,
`title`, `lesson`, recommended `destination` (`project_resource`, `obsidian` or
`bot_memory`), `origin` (`task_report` or `gate_recovery`) and `at_ms`, and
`project`, `issue`, `number`, `task`, `bot` and `bot_name` where they are known.

Work protocol 82 settles one. `ApplyLesson` takes the `id`, the `title` and
`lesson` to write and the `destination`, and is answered with `Kept` and the
`path` written to. `DismissLesson` takes the `id` and is answered with `Done`.
Both are mutations. One already settled is answered with `Failed`. A client
asks only a host that advertised version 82 itself, since versions below it are
spoken without it, and the host refuses both from a peer that did not, also
inside a stamped request.

### Tests

- version 82 requires an explicit advertisement even when both peers speak 81
- a lesson and the asks that settle it round trip, the asks are mutations, and a Catch Up group without lessons reads as having none
- the asks for a lesson are refused for a peer without the advertisement, also inside a stamped request

## Slack messages

From negotiated version 88, a window can read or change a bot's Slack DM
settings on its work host. Both asks return the current state without
credentials. Neither is journaled or replayed.

| Ask | Fields | Answer |
| --- | --- | --- |
| ReadBotSlack | project, bot | BotSlack with state |
| ChangeBotSlack | project, bot, change | BotSlack with state |

### Tests

- Slack asks and answers round trip and debug output hides both tokens
- an older connection cannot ask about Slack even inside a stamped request

## Session auto-nudge

From version 103, `SetSessionAutoNudge { session, enabled, idle_minutes,
max_nudges }` controls one session. Clients can show the consecutive count
and limit while enabled. Older peers can continue to use sessions without
this control.

An enabled session carries `auto_nudge { consecutive_nudges, max_nudges }`.
The field is absent when off. Session-state subscribers from version 103
also receive `auto_nudge_notice`, the ID of the latest retained limit notice
for that session, so they can notify once without treating it as a question.
