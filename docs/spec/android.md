# The Android app

The Android app lets you browse the sessions on a work machine, read their
timeline and conversation, and send messages to a session. It is a paired client
of the machine's gateway like any other
([paired work machines](remote-execution.md#paired-work-machines)), reached
directly over the local network, a VPN you already run, or Tailcat over the
internet. Tailcat is built into the app and needs no separate VPN or account.
The app opens no public port.

Typing updates only the field and the controls or results that depend on it.
The keyboard keeps control of conversion. Dictation and other insertions wait
until conversion finishes. Sending or saving
includes the latest text shown in the field, even immediately after typing.
Drafts kept across screens also keep the last edit when you switch sessions
or put the app in the background.

Screen polling and clocks pause when the app goes into the background.
They refresh immediately when the app becomes visible again.

## Pairing

On Android versions that require local network permission, the app asks for
it before connecting to work machines. If the request is denied, the user can
grant access from the app or from Android settings.

The app looks for work machines announcing themselves on the local network.
For a first pairing, it starts the request when it finds one machine and
offers a choice when it finds several. It says when it found none and how to
check that the gateway is serving and announcing. A machine can also be
entered by name or IP address, with the gateway's port 47130 when none is given.
The Tailcat address shown by `tsumugi remote tailcat --pair` can also be
pasted in this field.

Pairing still requires the operator to enter the app's code on the work
machine. The app keeps asking while the gateway does not accept requests and
shows a new code after a wrong one. The app shows its own key, as
`tsumugi remote devices` lists it.

A paired machine is known by its key. Its name and its address can be changed
in the app without pairing again; another machine at its address is refused.
A Tailcat address can be added or updated for an existing machine without
pairing again. The app keeps that address privately because it contains a secret.
Forgetting a machine in the app does not revoke the phone there: `tsumugi remote
revoke` or Settings on the work machine does.

## Sessions

The app lists the sessions on the selected machine and calls out those waiting
on you across projects first. You can browse the remaining sessions by
project and filter the list when more than one group is present. Sessions
without a clear project stay together under Other. The list, conversation
header and details sheet identify the project even for a bot's Home Chat.

The app shows the last words of you and your agent where the host
reads them. A session waits on you only when you must answer or reply: when it
asks a question or for permission, which any session does, a worker too, or
when the turn of a session that answers to you ends waiting for your reply. A
turn that ended with a report, which the work host judges
([how a session stands](sessions.md#how-a-session-stands)), is idle whoever's
it is: it is not among those waiting on you and not counted. A session that
waits on other sessions, such as a leader waiting for its workers, is idle too.
A sleeping or exited session can still be read while the work host lists it.

Each session shows how it stands in a compact coloured badge beside its name,
in the list and above its conversation: what it waits for, such as permission,
a choice or a reply; working; in background, while work it started goes on
behind a turn that ended; idle; failed or exited. A status is worded
rather than drawn as an icon because what a session waits for takes words to
tell apart. Working and in background are blue, waiting on you amber, idle muted, and failed or
exited red, in the light and the dark theme.

### Status colours and words

Every state the app shows, a session's, an issue's or task's, a pull request's
stage, a node of a rollup, an event of Catch Up and a count, is drawn in one of
the six [state tones](sessions.md#state-tones) the desktop uses, and said in
the word the desktop says it in, capitalized. The work core hands the app the
tone and the word of each; the app only gives each tone its colour and never
works out a tone or a word from a state itself. A session whose turn ended with
a report is idle, never done, and a session whose program exited is red like
one that failed, never muted like one asleep. Where there is no room for a
badge, such as a count or a pull request in a row, the state is a coloured dot
before its word, not a pill.

A session is known by its code ([a session's code](sessions.md#a-sessions-code)),
which is how you call it, so the list and the conversation's header show the
code and not the session's long id. A session started before codes were shows
the start of its id instead. Under the name, the row shows which agent runs the
session as that agent's icon, and the model it runs as the model's name, such
as Opus 5.5. A model the work host has not learned yet is left out rather than
guessed. After the model, "as" and a bot's name say the bot the session runs
as: the bot that leads it when it is a task's leader, and the bot whose Home
Chat it is. A worker and any other session run as no bot and say none. A Home
Chat named as its bot already says it in its title, so its line leaves the bot
out. An agent without an icon of its own is shown as its initial on a
rounded square. The icons are the agents' own marks, with their sources and
licences in `android/NOTICE.md`.

The conversation's header holds no id. A button at its right opens the
session's details in a sheet: the directory it works in, its code, its id, its
agent, its profile, its model and the bot it runs as, each of which can be
selected and copied. The sheet names the bot even for a Home Chat.

The sheet shows the conversation's recorded tokens and estimated cost, with
the same [breakdown and omissions](details.md#usage) as the window.

Below those the sheet shows a **Usage** section for the login the session runs
in, as the Overview's AI usage lists it: the same bars, colours, reset times
and words in place of numbers. The limits already held are shown at once and
are updated as they are read. The work machine reads that login's limits only
while the sheet is open, and neither the Overview's other logins nor the
machine's resources are read for it. A session whose agent has no usage limits
has no Usage section.

A session another session opened, a worker, is shown with the session that
opened it, and no depth of the tree costs the list any width. The list holds a
row for each session that has no opener, and the workers are folded into their
opener's row as small chips, each with the status of its worker, until the row
is tapped to open them. A worker that asks you a question or for permission is
not folded: it has a row of its own among those waiting on you, which says
whose worker it is.

A Home Chat folds under the session consulting it for that turn alone.
It returns to its own row when the turn ends, you write to it or the
requesting session ends. A question or approval still comes to you.

A task's leader folds the same way into the row of the session that
requested the task ([local issues](local-issues.md#telling-the-requester)), as
a chip with its status, so a bot's Home Chat row shows the tasks it queued and
a leader's row shows its workers when tapped: two levels, one at a time, and
never a tree. A leader whose requester has ended is folded into the bot's
current Home Chat, and one whose requester was no bot's is a row of its own.
The leader's subtitle says "Requested by" and the requester's name, and not
"Reporting to": its turn that ends may wait for your answer about merging,
so a leader's question, or its turn the work host judges to wait for your
reply, stays among those waiting on you, and its row names whose task it is. A
leader's turn that ended with a report is idle, as any session's is, and is
folded into the row of the session that holds its reports. A
task you started has no requester and is a row as before. The phone reads
the requester from the work host and does not work it out. A session's conversation names the sessions that opened it,
each a link to that session, and offers the workers it opened, on one row
that scrolls sideways beside the conversation and timeline icons.

A worker whose turn ended, whether with a report or waiting for a reply, does
not wait on you: its report goes to the session that opened it. Its badge says so in the idle
colour, and it is neither among those waiting on you nor counted in the drawer
nor notified. A question or a permission dialog of a worker still waits on
you, and so does the judged turn of a session the user started. A session
that waits for its workers' reports is badged as waiting on them, in the idle
colour: a worker says on whom, and any other says it waits for workers. A
question you are to choose from is badged "Choice needed", and a turn waiting
for your reply "Waiting for your reply", so the two are told apart. A work
machine too old to say who opened a session shows every session as one the
user started.

Tapping the app's name opens a drawer from the left that covers most of the
screen. It lists the screens, the Bots, **Settings**, the work machines to
choose among, and pairing another. **Settings** stays available while
disconnected. The top bar's menu keeps quick shortcuts to Agent sign-in,
editing the selected work machine and notification settings using the same
state as Settings.

The session list stays beside the open session when there is room for both.
On a narrow window, opening a session shows its detail alone. Resizing keeps
the selected session and its draft.

### Going back

Back, the arrow at the top left of a page and a swipe to the right on a
conversation all do the same: they go back one step through the screens you
visited, whatever they were. A session opened from Catch Up returns to Catch
Up, one opened from a project to that project, and a worker opened from the
session that started it to that session. The names beside the workers still
lead to the sessions that opened one. The screen returned to is where you left
it, with its scroll position and filter.

- Opening the screen you just came from goes back to it instead of adding a
  step, and a screen opened again is in the history once, at its last visit.
- A screen chosen from the drawer is a step like any other, so Back from it
  returns to the screen before. Choosing **Projects** lists the projects and
  leaves no project open behind it.
- Choosing another session in the list beside an open one replaces it, and
  Back then returns to what was shown before the first. With no session before
  it, none is selected.
- A page over others, as a sheet, a dialog or the drawer, closes first.
- A session or project that is gone is passed over. While the machine is not
  connected nothing is taken for gone.
- The last twenty screens are kept. Back on the last of them leaves the app; a
  session, project or other page left alone there goes to its list first.
- A notification or widget starts the history anew, with the session list or
  the Overview behind what it opened.

Changing the work machine starts at its session list. Android ending the app in
the background keeps the history, except for an unsaved MCP server form and a
confirmation.

Open a session to read the conversation the work host makes available, in its
original order, and the session's recorded timeline, including task status,
progress and changes. What appears depends on what the session and its agent
recorded. As in the [window](details.md#the-timeline), each tree has one card
with its progress. The current step appears once, in the step list when
visible and on the card otherwise. Tap a step for details or open the
completed group to review finished trees.

Icon buttons beside the workers switch between the session's pages, and so
does swiping the content sideways. Content that scrolls sideways itself,
such as a code block, takes the drag first. Each page keeps its scroll
position while you read another.

Swiping right on the conversation, past its left edge, [goes back](#going-back)
one step. A code block that scrolls sideways takes the drag first, and the
timeline's swipe right still returns to the conversation.

When a session reports subagents, Timeline lists them separately from child
sessions and tasks, even if the session has recorded no tasks. The tab counts
those still running. Each card previews the latest step while the subagent
runs and its final report when available.
Tap a subagent to read and select its prompt, recent
steps and report when available. If its title changed, the sheet also shows
its original description.

Timeline shows [work below the session](details.md#below-the-session) after
its unfinished trees, followed by subagents and then completed trees. A
summary shows the overall progress and counts by standing when several nodes
are present. Each card names its standing, shows its progress, elapsed time
and number of descendants, and has an arrow only when it can reveal steps or
children. Blocked and awaiting cards stand out. Both start unfolded, as do
running cards. Other cards start folded. Tapping a card's title opens the
session it stands for, as tapping a worker does, or [the
summary](sessions.md#an-ended-session) of one that ended, and a waiting task
with no session is not tappable. A host that does not speak the rollup is not
asked for it. The session's own tasks and subagents remain available.

Reconnecting while a conversation stays open keeps the earlier messages you
asked for. Leaving it and opening it again starts at the latest messages.

The conversation reads as the window's
([reading a conversation](content.md#reading-a-conversation)) does. What the
user and the agent said, and what the agent thought, is drawn as Markdown:
headings, emphasis, inline code, lists, quotes, tables, links and fenced code
blocks, which are set in monospace and coloured by their language. Across
the app’s Markdown views, a code block can be copied in one tap. GitHub
alerts stand apart from ordinary quotes and completed tasks are crossed out. Code too
large to colour cheaply, as one line of minified code or a very large text, is
left plain, whole. While its formatting is being prepared, the text stays plain. A link opens
when tapped, and the text of a message can be selected and copied. The
[code of a session](sessions.md#a-sessions-code) is a link too, as in the
window: tapping a running one's opens that session, and an ended one's its
summary. The same links work in incoming cards. Messages from sessions
and Slack start open. Tap a worker report or scheduled prompt to read it,
and *Show more* to read the rest of a long message. A marked conversation
summary starts folded into one line with its time and any recorded token
counts. Tap it to read the full summary. The thinking
and the tool calls between two things said fold into one line that tells what
they did, such as the files read and the commands run, with the lines the edits
changed and the calls that failed; while the latest runs, the line tells what it
is doing. Opening the line shows a line for each call, saying what it did to
what and coloured by the kind of work, and a call opens to the command it ran,
the edit it made as a diff, or what it was given, and to what it returned. A
single thing done is one line without a heading. A summary of progress Claude
Code wrote before a call is not folded into a line: it stands between the runs
as a dimmed note headed *Progress (summary)*. A plan is a checklist. The
light and the dark theme each have colours of their own for them.

Markdown draws Mermaid diagrams and inline and display formulas offline.
Tap a diagram or display formula to zoom in or copy its source. The source
stays visible while the picture loads and alongside the reason if drawing
fails.

The phone first reads the end of a conversation, some 200 messages back to where
a turn begins. Scrolling up towards the first of them reads further back, and
the place being read stays where it is. A work machine too old for this sends
the whole conversation.

[Conversation pictures](content.md#reading-a-conversation) appear below an agent's reply
and below the line of the work that looked at them.
Recently viewed thumbnails appear immediately when you scroll back.
In your bubble they replace the `[Image #7]` words the agent wrote for them.
Tapping one opens it over the whole screen, where pinching zooms and a double
tap zooms in and out. Animated GIF and WebP pictures play in this view.
Pictures show only from a work machine that sends them;
an older one leaves the words.

A question with options that Claude Code, Codex, Antigravity or OpenCode asks
is drawn in the conversation as its question and numbered options, and
afterwards with what was answered, however long it is.
While the session waits on supported questions with options, the app shows
the choices read by the work machine. A question that takes one option shows
buttons, and one that takes several shows checkboxes. Where the question
accepts words of your own, the app also shows a field for them. A call that
asks several questions is answered one question after another and sent once
the last is answered.

When a command needs missing project Secrets, open the session to enter them
in masked fields and save them for the run, or deny the command.

The phone offers Claude Code's questions even when the hook has reported a
question ahead of the conversation. It also offers Codex's supported
tool choice questions and the rate-limit model choice, and Antigravity's
questions, one or several, each taking one option or several, with words of
your own. The rate-limit
choice offers only its buttons. OpenCode's question is drawn in the
conversation but left to a window, as is a question of an agent that has no
question tool, Pi and Cursor; the phone does not press keys it has not
checked against that agent's dialog. Unrecognized, incomplete or text-only
dialogues are answered at a window. An older work machine can still offer the
Claude Code questions it reports through the conversation.

A permission dialog that Claude Code opens is shown the same way: the tool it
asks to run and the command, file or address it is to act on, in full, with
what else the call is given, and **Allow once** and **Deny** under it. Even when
the start of a command has scrolled off the console, you can review and answer
the request if the work machine can identify it from the visible end of the
command. Where the dialog offers to allow the same for the rest of the session, **Allow for
this session** is there too, except for a request the work machine judges
dangerous, such as a command that deletes recursively, force-pushes, resets a
repository to discard its changes, or writes to a disk. Allowing a dangerous
request asks again before it is sent, naming what it is about. Nothing is sent
until you tap, and an answer is sent once; if the dialog was answered at a
window meanwhile, or a newer one stands in its place, the answer is refused and
the session shows the dialog that stands. A permission dialog of Codex, and one
the work machine has not been told what it asks about, is answered at a window;
the session says so.

## Reviewing the session's changes

A session in a Git worktree has a Review page on a work host that supports
[mobile review](work-protocol.md#mobile-review). Its button shows the number
of changed files. The change is the worktree against its branch's base, or
its uncommitted changes when there is no base to compare with.
The count refreshes while work continues and once more when it ends.
A temporary connection failure leaves the last count visible.

On a work host that supports [reading a review's uncommitted changes alone](work-protocol.md#reading-a-reviews-uncommitted-changes-alone),
Review says what the change is compared with, such as the branch, or that it is
the uncommitted changes. Where the worktree has a base, it offers to read the
worktree's whole change or its uncommitted changes alone. The guide, the file
list, the position, the changes since, the comments and what is sent are all of
the range chosen, and the number on the session's button stays that of the
whole change. A work host without it is not said to compare with anything and
offers no choice. The core tells the comparison and whether the choice is
offered; the screen only words it.

Review opens on the saved [guide](review.md#guided-review), with its summary,
freshness and selected hunks. You can generate a guide using the work host's
recipe and regenerate a stale guide. The file list is always available. It
shows the size of each change and lets you mark a file Viewed. A wide review
pane shows the guide sections or files beside the selected diff.

Tap a numbered line to write a comment. Draft text stays with its line while
you browse the change. Saved comments and agent notes appear alongside their
lines and are shared with the desktop. Outdated remarks remain readable.
You can delete your comments and preview all unresolved comments together
before sending them to this session. Delivery keeps the comments and marks
the versions that were sent.

On a work host that supports [resuming a review](work-protocol.md#resuming-a-review),
Review offers to continue the guide where the desktop or another device left
it, shows what changed since the review point you confirmed, and shows each
comment with the lines around it as they were. Only your own navigation moves
the shared position, and a stale screen does not overwrite it. Opening Review,
turning the screen or closing it never moves it, and taking the offer to
continue, or to go where another device is, only takes you there. Opening a
file among the changes since your last review confirms nothing; "Reviewed up
to here" does, and only for the list it was shown with.

## Agent sign-in

The selected work machine tells the app which Claude Code, Codex and
Antigravity profiles are signed out. Open **Agent sign-in** in the top bar's
menu to choose one. The work machine runs the agent's login in that profile,
even when it has no open session.
If all profiles are signed in, the app may miss a sign-out elsewhere until
you open **Settings** or **Agent sign-in**, return to the foreground, or
reconnect.

Open the sign-in page in your browser. For Claude Code and Antigravity, paste
the complete authorization code from the page into the app. For Codex, enter
the one-time code shown in the app on the page. The app shows the result when
you return. You can cancel an attempt from the app. An attempt expires after
15 minutes or when the work host exits. A short disconnection leaves time to
return and continue the same attempt.

## Sending

On a host that supports [side chats](bots.md#side-chats), send a draft
or a message still waiting at the host to the working bot in parallel.
A draft can consist of attachments alone. While the side chat starts, the
composer shows progress and keeps the draft locked.
Stay in the current conversation or tap the notice to open the new one.

The app sends messages through a running session's normal prompt. A reply to a
numbered wait names that wait, so the work host refuses it if another client
answered it or the session moved on. Messages can also be sent when a session
accepts its normal prompt outside a numbered wait.

When a session can take a reply, the conversation's input field indicates
that it is waiting. You can also [dictate](#dictation) the message.

The input field holds the **+** menu at its left while it is empty, and the
dictation button at its right unless the pause button of a working session is
shown. The send button always sits beside the field at the right, grey while
there is nothing to send and green once you type. Once you type, the **+**
becomes a small button floating over the field's top left corner, taking no
room from the text.
Whenever the dictation button is not shown, the menu holds **Voice input** in
its place; send stays out of reach of a stray tap.

Above the field, one row of suggested prompts scrolls sideways while the
session can take a message ([suggested prompts](settings.md#prompt-suggestions)).
Suggestions skip failed turns, unanswered dialogs and worker sessions.
The first is the one the agent itself suggests, where it shows one; the others
are made by the model you chose. Tapping a suggestion puts its text in the
field to edit and send; it never sends at once. A suggestion belongs to the
turn that ended: it goes when you send or the session starts working, and none
shows when suggestions are off or the work machine is too old to make them.

Open **+** to search commands available to the session or recall a message sent
in its working directory. The command picker groups recently chosen commands
before you search and keeps that list on the phone.
History is read when you open it. If an open history loses its connection, it
shows that it is offline and reads again when the phone reconnects to the same
session. If the work machine returns an empty history, you can recall your
messages from the selected conversation. Choosing a command or message puts it
in the draft and returns you to the input field to edit or send it.

Choose **Issue** from **+** to search the issues already on the phone by
number or title. Picking one inserts its reference at the cursor or replaces
the selected words, keeping the rest of the draft.

The **+** menu also opens the photo and video picker or the camera, for a
photo or a recording, and **Choose file**,
which opens the system's document picker for any file. The picker takes
several photos and videos at once, up to the four a draft holds. A picked image goes
the way a photo does, and a video becomes a contact sheet; another file becomes a chip with an icon, its name and
a ×. A file larger than the work machine's upload limit is refused right
after it is picked, with its name and the limit; a work machine too old to
take files says so. Files are uploaded when the message is sent, and the paths
they were kept at are added to the end of the message, one to a line. If an
upload fails the message is not sent and the draft keeps its files for another
try. The draft shows each attachment and lets you remove it before sending;
a small screenshot stays sharp there, and a large photo is not held at full size.
You can send images with text or on their own. The app fits images to the
upload limit on the device and sends a fresh copy without the original image
metadata, including location. The work host passes them to the agent as it
passes images attached in the window.

A video is not sent as a video: agents read pictures. The phone turns it
into one picture, a contact sheet of up to nine of its frames in the order
they were taken, each under its time from the start, with the length and size
of the video above them. Frames that show a change are preferred, and frames
that look the same appear once. The time is where the frame was asked for; in
a video longer than ten seconds the frame shown may be the nearest one the
video can be opened at. The sheet counts as one of the draft's images, fits
the upload limit and can be annotated like any other, and the video stays on
the phone however large it is. A video the phone cannot read is said so and
nothing is attached. A recording made from the menu is deleted once its sheet
is made.

When messages you sent wait for the agent to take them in (see
[queued messages](queued-messages.md)), a line above the input field tells how
many are queued. Tapping it lists them, a line each, and says when the agent
takes them in. **Send now** sends every one of them at once; it cannot send
one alone, and is not offered for an agent that cannot be interrupted. A work
machine too old to do it says so.

The panel also offers in-place editing and cancellation for individual messages
when the work machine [keeps the queue and supports removal](queued-messages.md).
While a bot works, you can start a separate chat with the same bot from
the input field’s **+** menu or with one message from the work machine’s
queue. Messages held by the agent itself stay in its queue. Both options
require a work machine that supports side chats. The conversation and
keyboard stay as they were. A notice lets you open the new chat. If the
machine refuses, the app shows why and keeps your draft.

The app keeps a draft for each session on each machine until the host confirms
it was typed. The send button shows that it is sending, and a check for a
moment once the host confirms; a message that went through says nothing more.
Above the input field the app says only what went wrong, and keeps the draft
for it: it distinguishes a send that never reached the host, a refusal, and an
unconfirmed outcome. The app never resends by itself. An unconfirmed
reply cannot be sent again to the same wait. After an unconfirmed ordinary
message, you can review the conversation and explicitly allow another send.
If preparing an image or uploading it fails, the app shows the error. An
upload failure leaves the prompt unsent and its draft available to retry.

Message and issue drafts outlive the app. When Android closes it, for
example while the camera is open, the words, the attachments and a photo
just taken are there again when you return. A draft that was being sent
when the app closed comes back as unconfirmed and is not sent again by
itself. An annotated image comes back flattened, without its editable
marks. The app keeps attachments in its own storage only while a draft
holds them, drops the drafts of a machine you forget, and never keeps what is
typed into secret, key or login fields. An issue you opened to edit and left
unchanged starts again from the issue's own words.

### Pausing a session and its console

With a work machine that speaks [work protocol 69](work-protocol.md#pausing-a-session-and-reading-its-console),
a session that is working can be paused from the phone, and the screen of its
console can be read when the conversation does not show why it stands still.
Pausing sends the agent's own key for stopping its turn, never `Ctrl+C`. The
console is read only while it is shown and the phone is connected, and is never
read again on its own while the app is away or the user is on another screen;
what it shows is the console's own size, so the window's view is never
changed. A work machine too old for either says so and sends nothing.

**Pause.** While a session works, the input field is empty and nothing is
attached, the send button's place holds **Pause** instead. Tapping it sends the
agent's stop key once; the button shows that it is sending, and a check for a
moment once it was sent. Typing one character brings the send button back, so
stopping a turn and queueing a message share the one place. The button is not
offered for an idle session, for an agent with no key that only stops a turn,
while the phone is disconnected, or for a work machine too old for it. When the
pause did not go through, the line above the input field says whether it never
reached the work machine, was refused or is unconfirmed, and the app never
sends it again by itself.

**Schedules.** The details sheet lists, under Auto-nudge, what will wake the
session: the schedules aimed at it, its one-time wake-ups among them, and for a
bot's Home Chat every schedule of that bot, memory tidy included. A working
directory's queue is not listed, and a session with none shows no section.
Failed and waiting ones come first, then the enabled ones by their next run,
then the paused ones by name. The first three show, and **Show all** shows the
rest. A row says its kind and when it runs, and when it runs next or why not;
tapping it opens its prompt, time zone and last note. Only a one-time wake has
a button that cancels it, after asking, while the work machine is connected. A
Home Chat has **Manage**, which edits the bot.

**Console.** The session's details sheet has a **Console** row that opens the
terminal's screen full size, in a small monospace type that scrolls sideways
and up and down instead of wrapping, with the colours and styles the console
draws. Select part of the screen to copy it, or copy the whole screen at once.
The phone remembers your console text size. Scroll back to inspect output
and jump to the bottom when ready to return to the prompt.

It reads when it opens, when **Refresh** is tapped and periodically while
it stays open and the app is in front. After input or a manual refresh the
phone checks again sooner to follow the response. Reads slow down while the screen stays
the same or reads fail. Leaving the view or the app stops
it at once. When the phone is disconnected or the read failed, the last screen
stays, dimmed and marked **Out of date** with the reason; with nothing read yet
the reason alone is shown. A work machine too old for it greys the row and says
so.

Type or paste text and send it with Enter by default, or insert it alone.
The phone clears sent text and keeps no input history. The key strip scrolls
sideways. Both Ctrl+C and Ctrl+D ask for confirmation because they can end
the agent. The phone sends one input at a time and reads the screen again
afterwards, even when delivery is uncertain. It never retries on its own.
Older work machines that support Console keep screen reading and the original
six keys, with a note explaining why the other controls are unavailable.

**Terminals.** From Overview, inspect shells and commands on the work machine.
Session details also link to terminals started by that agent while any are
running. They use the same console controls without resizing the terminal.
Exited terminals remain readable but accept no input.

In either console, **Hide typing** masks input and requests a password keyboard.
The phone never saves hidden input as a draft. Leaving the app or closing the
view clears it. Sending text, even with uncertain delivery, clears the field
and turns hiding off. The remote program may still echo what it receives.

### Editing attached images

Tap an image in a message or issue draft to open its annotation editor. Draw
with the pen, rectangle or arrow, or place numbered pins. With Pin selected,
tap a pin to edit its note or delete it. Choose red, yellow or blue and a
thin or thick stroke. Undo, redo and clear work on the marks. Use Move to pan
and zoom with your fingers, or use two fingers while drawing.

Save replaces an edited image in the draft with a flattened PNG that fits
the upload limit. Reopening it shows the original with the saved marks ready
to edit. Cancel discards the changes from that opening. The original and
editable marks stay in memory with the draft.
([Editing image annotations in the draft](../adr/20261210-edit-image-annotations-in-the-draft.md))

## Dictation

On a device with a speech recognizer, you can speak a message in the device's
language for as long as you like. The app asks for the microphone the first
time. While you dictate, a panel takes the input field's place and shows the
words heard so far, the time passed, **Cancel** and **Done**. A pause to think
does not end it: the app listens again whenever the recognizer stops by itself,
and keeps every word heard until you tap one of the two. It asks the recognizer
to work offline; the recognizer may use its network service, depending on the
provider.

Listening stops, with the words kept and **Resume** offered, when nothing was
said for two minutes, when the recognizer cannot go on, and when the app goes to
the background. Leaving the session, or a question of the agent taking the input
field's place, puts the words heard in the draft as they are. The app never
listens in the background. The screen stays on while it listens, so that you can
speak without touching it, and no longer.

As you speak, the app sends settled stretches to the work machine for
correction and shows the corrections in the panel. A small
[model](settings.md#voice-input) uses project names, bots, tasks, resources,
files and recent messages to fix misheard terms and drop filler words
without answering or adding to what you said. **Cancel** discards the
dictation, including corrections already requested.

**Done** appends the words to the draft immediately. If correction is still
under way, you see the words as heard until it finishes. Only you send the
message.

**Show original** above the field puts back the words as heard, and
**Show corrected** the corrected ones, until you edit or send the draft. A draft
you edited or sent while the words were being corrected is left as it is.
Offline, when the model fails or takes too long, and with a work machine too old
to correct them, the draft keeps earlier corrections and says why the
remaining words stayed as heard. **Show original** restores the entire
dictation even when only part was corrected.

## Bots

On a connected work machine, open **Bots** from the session list or the drawer and choose a
project's bot by name; a bot made for a role shows the role's name beside its
own. The work machine opens its [Home Chat](bots.md#home-chat),
starting or resuming it when needed. Read its conversation and send a prompt
from the same session view you use for other agents.

The Bots list shows each bot's project and current Agent and Model. Its row
menu opens **Edit** without opening a conversation. A Home Chat also offers
**Edit Bot** in its details. Closing the editor returns to the list or
conversation where it was opened. Bot pickers for issues and pull request
feedback offer only to open a conversation.

The editor opens with the bot's saved values. Agent offers Default, and
Model and Effort are chosen as [described under Settings](#choosing-a-model-and-its-effort).
The editor keeps an existing value while its choices are missing. A host that predates checked edits leaves
the editor read-only and still opens Home Chats. If another edit wins, the
phone keeps the draft and reports the conflict.

Saving an Agent, Model or Effort change offers a new Home Chat when one runs or
would be resumed. **Later** keeps the saved settings and leaves **New Home
Chat** available. The phone reports reservations and asks before ending a chat
that waits for the user. If the switch answer is lost, the phone checks the
Home Chat standing before reporting what is known.

Connector, memory tidy, **Read all projects' progress**
([other projects](bots.md#other-projects)) and
**GitHub events** ([event triggers](event-triggers.md)) settings apply
immediately. The last two are offered only where the work host takes them. **Save** applies the bot's basic
fields. The editor stays open while saving a change, including a schedule
or Slack setting, or switching Home Chat.

On hosts that support memory tidy, **Tidy now** works even without a running
Home Chat. With a running chat, you can let the bot switch to a new one as
configured or choose **Tidy & end** to leave it closed. The editor shows when
the last completed tidy ended and what happened to memory and the Home Chat.

### Bot pictures

The [same picture as on the desktop](bots.md#pictures) identifies a bot in
the list, at the top of a conversation, on the widget, in reply notifications
and when talking by voice. Automatic pictures draw the same role icon shapes
and light or dark palette colours as the desktop across every surface, and
keep doing so offline once cached; bots without a role, and cached entries
saved before role shapes were stored, show the initial. Offline, the phone
shows the saved chosen photo when available and the automatic picture
otherwise.

On work machines that support pictures, **Choose image…** in **Edit Bot**
changes the picture immediately. Android shares only the photo you choose.
**Use automatic** restores the automatic picture.

### Bot schedules

The editor lists the schedules that wake the bot or queue its tasks
([waking a bot](schedules.md#waking-a-bot)), and no others: when each runs,
when it is next due and how its last time ended. A switch enables or pauses
one, **Run now** runs it, and **Delete** asks first. **New schedule** makes one
with the fields and rules of the desktop's form, saved paused. A refused
schedule keeps its draft and says why. When the answer is lost, saving again
does not make a second one, and the draft closes once the schedule arrives.
The changes other clients make show at once.

### Slack messages

On a host that supports Slack messages, the editor of a saved bot can
connect its Slack app, show connection problems, pause or resume delivery,
manage senders and choose automatic replies. Disconnecting asks first.
The phone masks both tokens and never saves them. If connection is uncertain,
it checks the host again without resending the tokens. The editor shows the
uncertainty until that check succeeds.

### Signing a bot in to a connector

The editor's Connectors section signs a bot in to a connector the way the
desktop does ([signing in](bots.md#signing-in)): a row says **Signed in**,
**Not signed in** or **No client**, and offers **Sign in…** (**Sign in again…**
and **Sign out** once signed in). The dialog shows the redirect address with
a **Copy** button, the service's registration page and hint, and asks for a
Client ID and Client Secret unless a client is kept, which is used unless
**Replace** is chosen.

**Sign in with browser** opens the service in the phone's browser. While the
dialog is open the app listens for the redirect on the phone's own loopback
port 47293 and finishes by itself; where the port is taken, or the browser
cannot reach it, the address the browser ended on is pasted into the field
the dialog always shows. The work machine takes the code, and the row
reloads. The service's refusal, an unusable address or a send the connection
dropped before it was confirmed is shown in the dialog and is never a sign-in.

The secret is held only while it is typed: it leaves the screen and the app's
state when the sign-in starts or is cancelled, and is never saved, logged or
shown. The dialog does not survive a change of connection. A work host that
does not advertise protocol 59 is told so in the Connectors section, shows
the states as before and offers no button; signing in is then done on the
work machine.

## Issues and tasks

Open **Issues** from the drawer to see the [local issues](local-issues.md) and
[project tasks](projects.md#tasks) of the selected machine. A switch at the top
shows all of them, only project tasks, or only the issues of repositories and
directories. Each issue shows its number, the one `tsumugi issue list` shows,
big enough to read at a glance, so you can tell a bot "do issue 12" and mean
the issue on the screen. Its state names worktrees left behind, with unmerged
work in amber. The details say why each stayed. Beside the state are the
title, the priority when it is not normal, and the
numbers of the issues it still waits for. Below it are the pull requests
linked to it, each with its repository, number and
[stage](tree.md#pull-request-stages). Choosing one opens it on GitHub. Use
its **Review comments** action to read and send new feedback where the work
host supports it.

Issues are grouped under what they belong to: a project, for its tasks, or a
repository or directory on the work machine. A group's header says which it
is, with an icon and a word, and has its own **+**. A project that has no task
yet, and a repository the machine runs sessions in, are groups too, so a first
issue can be added there. The folders the work machine keeps inside a
project's own folder, its tasks' folders and its bots' homes, are not
repositories of their own and make no group; an archived project takes no new one and shows no
**+**.

**+** opens a sheet that takes a title and a request and saves an open issue in
that group. A project's task takes a title of at most twenty-five characters,
as the window's does, and the sheet counts the characters left. What you have
written stays with its group until it is saved, and the issue is saved once,
however often the app asks again after losing the connection. When it is
saved the sheet closes and the issue appears in the list when the work host
tells of it. When it is not saved, or the work machine refuses it, the sheet
says why and keeps the draft. When the app cannot tell whether it was saved,
the sheet says so and offers to ask again, which saves it once, or to save it
as a new issue.

The sheet takes images as a message does: **Attach media or file** chooses a
photo or video or takes one, **Choose file** takes any other file as the composer does, and each
attachment can be removed before saving. The images are
uploaded to the work machine first, and the issue is saved only once every
upload is confirmed; its request then names each image's and file's path on a
line of its own below the words, as the window does, so whoever works the issue can open
them. An upload that fails saves nothing and keeps the draft.
Asking again to save a new issue or an edit reuses the same attachment paths
and leaves only one copy of each upload on the work machine.

Choosing an issue shows its request, state, priority, what it waits for and
what went wrong when it failed, and the tree of the issues it follows and the
issues that follow it, finished ones marked. There you add or remove the issues
the issue directly follows and save, as the window does
([priority and order](local-issues.md#priority-and-order)); a refusal is shown
with its reason, and a work machine too old to take the change refuses and the
app says it needs updating. A task that a session queued says "Requested
by" and that session's name, in the words of the leader's subtitle, and a
task you started says nothing of the kind. **Ask a bot** there opens the
[bots](#bots) to choose from, a project's task offering that project's bots,
and the bot's Home Chat opens with "issue #12 を進めて" written in its input
field. Nothing is sent until you send it.

Tapping a [local issue reference](local-issues.md) in a conversation or a
request opens the same details. Back returns through the issues opened from
references, then to the conversation or list.

An issue not at work has **Edit** there, which opens a sheet with its title and
request, and the same attachments. While the issue is open they are changed
and saved with **Save**; a project's task keeps its twenty-five characters.
What was changed stays with the issue until it is saved, and an edit the app
cannot tell was saved is asked again, which changes nothing a second time. The
work machine refuses an edit of an issue that is no longer open, and the sheet
says so. For any other issue the title and request are only shown.

The details of a started project task also show its [total
consumption](projects.md#tasks), including the counts that explain a partial
total.

The sheet has a **State** menu that offers only what can be done to the issue
as it stands: an open, failed or cancelled issue can be marked **done** or
**closed**, a done or closed one can be made **open** again, and a queued one
**cancelled**. It is changed as soon as it is chosen, apart from the words
being edited, and the sheet says when the work machine refused or the answer
was lost. The menu is disabled while the issue is at work, and the app never
starts an issue. A work machine too old to mark an issue done refuses, and the
app says it needs updating. A done issue is told from a closed one: done is
work that was finished ([local issues](local-issues.md#priority-and-order)).

Each issue row has an **✕** and the issue's details have **Hide**, which take
the issue off the app's lists and the window's, as the X button of the window's
rows does ([taking an issue off the lists](local-issues.md#taking-an-issue-off-the-lists)).
An issue at work shows both disabled. A work machine too old to take issues
off refuses, and the app says it needs updating. The issue is not deleted and
can be put back from the command line.

The app does not start, queue or delete an issue. To have one worked, ask a
project's bot.

### Several issues at once

**Select** above the list, or a long press on a row, starts selecting. A tap on
a row then checks or unchecks it; outside selecting, a tap opens the details as
before. While selecting, the top says how many are selected and has a button to
leave and one to select every issue of the group, and the bottom offers **Ask a
bot**, **Copy numbers** and **More**. Swipe across the actions when they
do not all fit. The rows have no **✕** then, so nothing
is taken off by accident. Back leaves selecting and returns to the same place
in the list.

A selection holds issues of one group on one machine, as the window's does
([selecting several issues](local-issues.md#selecting-several-issues-on-desktop)):
checking an issue of another group starts a selection there. It holds the
issues themselves, not their places, so a refresh or a new order never changes
what is selected. An issue that leaves the list, is taken off the lists
elsewhere or is left out by the switch at the top drops out of it, and
changing the machine clears it. An issue taken off the lists cannot be
selected.

**Copy numbers** puts the selected numbers on the clipboard, once each in list
order, as "#206、#207、#211", and works without a connection. An issue the work
host gave no number is left out, and the app says so. **Ask a bot** offers the
bots as it does for one issue, a project's tasks only to that project's bots,
and without editing them. The bot's Home Chat opens with "#206、#207、#211 を進めてください。"
in its input field, an issue without a number named by its title instead.
Words or attachments already in the field stay, and the request is added below
them. Nothing is sent. The selection is cleared once the Home Chat has opened,
and kept when it did not.

**More** offers **Hide**, **Change priority**, **Mark done** and **Close**; no
issue is deleted. Each first says how many issues are selected, which will
change and which are skipped with the reason, the same rules as for one issue:
an issue at work is not taken off the lists, and only an open, failed or
cancelled issue is marked done or closed. Hide also takes the issues off the
window's lists. Done says the work was finished and Close that it was given
up; for both, the issues waiting for them may proceed once everything else
they wait for has settled. A priority change leaves what an issue waits for as
it is. Nothing changes before the choice is confirmed, and the rules are
checked again at the confirmation and just before each issue is sent, as an
issue may have started or ended meanwhile.

The changes are asked of the work host one issue at a time, each at most once,
and need a live connection. Afterwards the app lists each issue as changed,
not changed with the reason, possibly changed because the answer was lost, or
skipped. When the connection is lost, or an answer is lost, the rest are
skipped and nothing waits for a reconnect. **Retry failed** offers the issues
that were definitely not changed, after a new confirmation; an issue that was
changed, or may have been, is never sent again by the app. Issues that were
changed leave the selection, the others stay selected.

The window has the same batch actions ([selecting several issues](local-issues.md#selecting-several-issues-on-desktop)),
and these follow its rules. Giving several issues a common prerequisite,
replacing their prerequisites and deleting several issues are not offered.

## Overview

Open **Overview** from the drawer to see how the machine stands: how many
sessions are working, in background, waiting on you, idle, failed or asleep, those
waiting on you by name, which opens the session when chosen, and for each
project with active or queued tasks how many of its tasks are open, queued, running, waiting, done or
failed, with the ones running or waiting by number and title, and the issues
of repositories and directories counted the same way. A session whose turn
ended with a report that waits for no reply counts as idle there, whoever's it
is, as its badge says, and is not among those waiting on you. A session whose
program exited counts as failed, not asleep. A task's leader
is judged the same way, so the Overview and the list name the same sessions. The drawer says how many
sessions wait on you beside **Overview**. The screen is made from the work the
app already holds, so it changes as that does and shows the last work received
while disconnected.

Under the heading, **Catch Up** shows how many items await review. Its
badge disappears when there are none and draws attention to questions,
held starts and failures. The other actions open **Bots**, **Terminals** and **Ports**.

Overview checks Catch Up on connection, work changes and return to the
screen or app, reusing recent readings without polling. Opening Catch Up
refreshes older readings. Offline, both views keep only the last snapshot.
Acknowledging activity or settling a lesson updates the count immediately.

Catch Up shows the period covered and colour-coded counts for categories
with activity. It flags gaps in coverage even when the list is empty.
You can refresh from the heading even when caught up, or retry after a
failed read. **Acknowledge all projects** appears only for activity you
can acknowledge and stays visible while confirmation is in progress.

Open **Projects** from the drawer or Overview to browse cached projects even
when disconnected. Sessions needing a reply and running tasks stand out,
including those in archived projects. Overview previews active tasks and
opens the full project for the rest. When connected, create a project
with no repositories and go straight to its details.
Add repositories on the PC. In the details, **Edit** lets you rename the
project, change its description or archive it after confirmation. Its sessions
keep running. Open **Archived projects** to find it again and unarchive it.
A draft survives rotation, disconnection and a failed save.
Reopen the editor during a save to follow its progress. If the save finishes
while the editor is closed, the app reports any failure and the next edit starts fresh.

Open a project heading to see its description and status, live sessions,
unfinished tasks, repositories, bots and pinned resources; a project without
repositories shows no section for them. Fold a section
to keep its summary in view. A session, task or bot opens its conversation,
task details or Home Chat. Task counts still lead to Issues. A session stands
beside its bot's picture, or else its agent's mark.

A pinned [resource](resources.md) opens to read: a memo, Markdown or any other
text file in the app, a picture over the whole screen, and an address in the
app the phone has for it. Of a long file only the start is shown, and the page
says so. A folder or a file that is not text says that it cannot be shown. You
add, edit and remove resources on the PC.
Where available, **Terminals** opens the same screens as Overview for
terminals in the project or started by its sessions. A terminal shared by
several projects appears in each.

On a work machine that supports [Secrets and Variables](project-secrets.md),
open a project's details to add, change or delete them. Only Variables
show their values. Leave an existing Secret's value empty to keep it.

A project that keeps [reports](schedules.md#reports) of its scheduled runs has
a **Reports** section, the newest first; one without has none. Catch Up lists
the unread ones above the other activity of their project. Both open the same
page, which shows the report as Markdown under its title, its bot with its
picture and the time, and
leads to the session or the issue it came from. A report that cannot be read
says why and offers to try again. A work machine that does not offer reports
shows none.

Beside reports, [Catch Up](catch-up.md) previews replies from before a
Home Chat switch with the bot's name and the time. Tap to read the whole
reply, then open the ended session's summary. An expanded reply stays
open when you rotate the phone.

Catch Up lists the pending [lesson candidates](lessons.md) of a project above
its reports. **Save** approves one as it stands, **Edit** opens it to reword it
and choose where it goes, and **Dismiss** drops it; a candidate settled leaves
the list, and one that cannot be settled says why and stays. A work machine
that does not offer lessons shows none.

Overview also leads on to the screens behind what it shows: a task running or
waiting opens its issue; a project's count chips open Issues on
**Tasks**, and those of **Repository issues** on **Issues**; the heading or chips
of **Sessions** open the session list; and an AI usage row that is signed out
opens the agent login. Panels that only report, such as System usage and the
logins that are signed in, are not pressed. [Going back](#going-back) from a
screen the Overview opened returns to the Overview where it was scrolled to.

**Pull requests awaiting review** lists the selected machine's pull requests
linked to tasks or local issues in the lists. A draft awaits your own review,
an open pull request with no reviewers chosen can be handed to the team,
and a pull request with reviewers requested awaits their review. Each is
listed once, with its repository, number, title and stage. Choosing it
opens its GitHub page. Changes requested, approved, merged and closed
pull requests can still be found with their task or issue in Issues.

The phone takes these stages from the work host, which shares its GitHub
cache with other views. Overview asks for refreshes only while it is in
sight, and Issues asks only for the linked pull requests it shows. The
phone keeps the last received stages while disconnected. The
section is left out when the work machine does not speak this part of the
protocol.

Below the projects and issues, **AI usage** lists each agent profile of the machine whose
agent has usage limits, each with its agent's icon; a profile named as its
agent is does not name it twice. Both the Overview and the session sheet follow
the profile’s choice of limits in the [details panel](details.md#usage).
Each bar shows how much is used and when it resets. The profile nearest a
visible limit comes first. A bar
is muted under ordinary use, amber once the limit is high and red near it, in
the light and the dark theme. A login that is signed out, whose usage could not
be read, that is set not to poll or that has not been read yet says so in place
of numbers. The profiles are listed at once, each login as it stood when last
asked, without waiting on a slow agent, and each login's numbers appear as they
are read. The work machine asks the agents for their limits only while the
Overview is open; leaving it stops that. A work machine that cannot list its
profiles to a phone is said to need an update.

**System usage**, last, shows the work machine's CPU, GPU, memory and storage use,
with the same readings and notes as the desktop details panel. The phone
requests readings while the Overview is open. It keeps the last readings from
that machine while disconnected and indicates when readings are unavailable.

## Merge readiness

**Merge readiness** shows what stands between a worktree, or a project task, and
being merged, as the work host judges it: the same checks, wording and
counts as the desktop [Details readiness](details.md#components), asked of the
host with `Ask::ReadMobileReadiness` ([mobile readiness](work-protocol.md#mobile-readiness)).
The phone never judges a check, and says "Ready to merge" only of a reading
that is current.

It opens from **Merge readiness** in a session's details, for the session's
working directory, and from a project task's details, for the task's folder.
A session without a working directory, one outside Git that is in no task's
folder, such as a Home Chat in its bot's home, and a task without a folder
offer none.
The row says the blocker and warning counts once the phone has read them. Back
returns to where it was opened from, as other pages do.

The top of the screen says what the reading comes to: its blockers and
warnings in the tones the app uses for them (checks still pending are counted as
"pending" and drawn blue, as work in progress, never amber), or "Ready to merge" in green, and
the head commit it was judged for and when it was read. Below it, each check
of the host's list, with its words and tone. A check the host could not read
says so and why, one the repository does not use says it is not set up, and one
that does not apply to the path is shown as not applicable. None of these is
shown as passed.

What is shown is one of:

- **Current**: read over the live connection of this foreground view.
- **Last known**: the last reading, marked with how long ago it was read and
  why it may be old: the machine is disconnected, the app was left, the
  connection was restored since, or the latest read failed. It is muted, shows
  no check as passed, and says no verdict of being ready.
- **Loading**, while the first reading is made.
- **Update needed**, for a work machine that does not speak the ask.
- **Failed**, with the reason, when there is nothing earlier to show.

A check opens what it is about: the pull request, a failed GitHub check's log
and the review threads on GitHub; the local review in the session's Review
when the worktree has a session listed, and otherwise says it is opened at the
desktop; and a task's worktree in readiness of its own. A check whose log is
only in a terminal of the desktop, or whose links could not be read, says so.

A task with several worktrees lists each one's repository, branch and commits
ahead, whether it is unmerged, and opens each one's readiness; Back returns to
the task.

The phone reads while the screen is in sight: when it opens, when the app
returns to the foreground, when it is refreshed by hand, when a connection is
restored, and periodically while connected. Reads slow down when nothing changes
unless a check is pending. It reads nothing while the
screen is not shown, while disconnected, or from a work machine that said it
needs an update, until asked again.

## Pull request comments

The Overview and Issues offer **Review comments** beside their pull
requests on a work machine that supports
[pull request comments](work-protocol.md#pull-request-comments). The action
shows the pending count or that a draft is ready. Overview also lists pull
requests with pending comments or a prepared draft that lack a row in
**Pull requests awaiting review**.

Open **Review comments** to read the team's pending feedback with its
author, GitHub link and any line context. Select feedback you have read and
tap **Send**. The phone tells you whether it went to the branch's session,
was queued, or was prepared as a draft you can open in the desktop pull
request tab. It leaves changed or unavailable feedback for you to read.

From the same view, **Ask a bot** lets you choose one of the projects that
holds this work and a bot in that project, when the host lists such a
project with a bot. The phone opens its Home Chat
with editable text asking it to address feedback on the named pull request
and gives its URL. If a draft already exists there, the phone leaves it in
the prompt with the new text added. Tap the ordinary Send button when you
want the bot to act. The bot can read the feedback and start a session in
the matching worktree. This action leaves the pending feedback list as it
was. Sending and opening a bot require a connection to that work machine.

## Notifications

Enable **Background notifications** from the top bar's menu. With permission
to post notifications, the app keeps listening to paired work machines while
it is closed and shows an ongoing notification. The same menu turns it off.
Forgetting the last machine also stops the service. You can keep using the
app if you deny notification permission.

The app posts a local notification when a session starts something you chose
to hear about. The top bar's menu opens **Notification settings**, which
switches on or off, each on its own: a question or a permission request,
which is on to begin with and which a worker's also is, and so is a session you
started ending its turn waiting for your reply; a session you started ending
its turn with a report; a session failing; and a worker finishing its turn or
failing, which says where the worker reports. The last three are off to begin
with, so the app speaks only when something is waiting on you, as
[Sessions](#sessions) tells. A session that changes while a kind is off stays
quiet if that kind is switched on later. The choice is kept on the phone for
all work machines. The notification uses the same session states as the
badges and skips the session you're viewing in the foreground. Tap an alert to
open that session on its work machine.

A choice question that the work machine shares includes its text in the
expanded alert. A short single-choice question can offer its options as
buttons. A question that accepts your own words can offer **Reply**, which
opens a text field in the shade. Tap the alert to answer in the app when the
shade cannot offer the answer you want. When three options fill the action
slots, tap the alert to answer in your own words. The alert is private and answers
require the device to be unlocked. Android 12 and later can prompt you to
unlock from the shade.

The phone sends an answer for the question shown in the alert only while that
question is still current. The alert briefly confirms a sent answer. If the
phone cannot send or confirm it, the alert says so and still opens the
session. An alert without a question from the work machine still opens the
session, including alerts for permission requests.

The service waits for a network when the phone is offline and reconnects over
the available route with increasing delays after failures. Android can delay
delivery in Doze. Alerts reflect the session states the app sees through the
gateway.

Background notifications also tell you when new team feedback is waiting
on a work machine that shares [pull request comments](#pull-request-comments).
The private alert identifies the pull request and opens its **Review
comments** view on that machine. The background connection receives the
host's summary. The phone reads the feedback itself when you open the view.

## Bot widget

A home screen widget talks to one bot. When you place it you choose a work
machine, a project and one of its bots; each widget keeps its own choice, and
**Reconfigure** changes it. It shows the bot and project, how the bot's Home
Chat stands (Working, In background, Waiting, Idle, Error or Offline, in the app's status
colours), the latest reply, and the buttons **Talk** and
**Listen**. A reply longer than the widget scrolls inside it; before Android 12
only its first three lines show. Replies keep their Markdown formatting.
Tapping anywhere in the reply, including a link, opens the bot’s Home Chat
in the app. The reply is
on your home screen for anyone who can see it. A widget you have just placed
shows how the Home Chat stands and reads its latest reply once. While you
choose, a work machine that cannot be reached or refuses the phone is reported
in place of its bots.

Until the next Home Chat replies, the widget labels and shows the last
reply from before the switch, even while the chat is closed. It stays
silent under **Listen** and **Auto-read**, leaves **Talk** waiting for a
new reply and triggers no new reply notification.

The widget never polls. It changes while the app is open and connected, when
[background notifications](#notifications) see the bot's Home Chat change, and
when you tap **↻**. Without either of the last two it shows what it last heard.
A work machine older than [work protocol 92](work-protocol.md#talking-to-a-bot-from-a-widget)
cannot answer the widget, which says so. If the widget cannot read the bot,
it keeps the last reply readable and shows why until a read succeeds or you
choose another bot. After an automatic read fails, the widget tries again
when the app reconnects. If the connection changes during a read, the widget
asks again and ignores the old connection’s answer.

### Talking to a bot

**Talk** opens a sheet over the home screen and starts
[dictation](#dictation) at once. Nothing is recorded without the sheet on
screen, and leaving it stops listening. With a running Home Chat,
corrections appear as you speak. **Done** puts the words in a field where
you can edit them and tap **Send**. Words you edit or send
while they are being corrected are left as they are, and the late correction
says nothing in place of what became of your message. Sending starts or resumes
the Home Chat when it is not running. The sheet closes once the work machine
confirms the message; otherwise it says why and keeps the words. Leaving the
sheet while it sends takes nothing back: the reply is still read aloud where
Auto-read asks for it, and a message that failed is told of. A message is never
sent again by itself. A Home Chat that waits for your answer to a dialog
takes no message.

You can switch on a **trigger phrase** in the widget's settings and write your
own; it is off to begin with. When you pause after words that end with the
phrase, with at least one other word before it, listening ends as with **Done**,
the phrase is removed and the message is sent after a cancellable countdown of about one and a half seconds, which starts once any
correction is done. The phrase inside a sentence, or with nothing before it,
sends nothing. **Cancel** leaves the words in the field.

### Listening to a reply

**Listen** reads the bot's latest reply aloud with the device's text-to-speech,
and shows **Stop** while it plays. Code blocks, long addresses and Markdown marks
are not read out. Music is
turned down meanwhile, and a call ends the reading. Starting
another reply or choosing another bot for the widget stops the one playing.
If the speech engine interrupts a reply, the notification disappears and
the widget returns to **Listen**. If Android closes the app during playback,
tapping **Stop** restores **Listen** without starting playback.

**Auto-read** starts off for each widget. Its button on the widget, and the
one in the Talk sheet, go through three choices, each with its own icon:

- **Off** reads nothing by itself.
- **Talk** reads the next new reply after you send from the Talk sheet.
- **All** reads every new reply once it is written, wherever it was asked for,
  a report that comes long after included. What the bot says while it still
  works is not read. A device that is silenced or set to Do Not Disturb stays
  quiet, unless the reply answers what you sent from the Talk sheet.

Neither reads during a call or while you view that chat. A reply that comes
while another is read, or while the Talk sheet is open, follows once that ends.

With background notifications on, the connection they keep tells of the reply:
waiting costs nothing more and lasts a day. With them off, **Talk** holds a
connection of its own for up to 30 minutes, which its notification or **Stop**
ends, and **All** reads only while the app is open. Where Android lets nothing
play from the background, or the speech engine fails, a notification offers the
reply instead, and a tap on it reads it. Opening the Talk sheet or changing
Auto-read asks Android for that permission anew.

## Settings

Open **Settings** from the drawer to view and change work machine settings and
device-local settings without losing your open session, draft or scroll
position when you return.

Settings separates **Work machine** (for the selected machine) from **This
phone**. Changes under **Work machine** write to the work machine's settings
and apply to PC and other connected devices; changes under **This phone** stay
local to the phone and remain usable while disconnected.

Under **Work machine**, Settings covers the work host's categories:

- **Prompt suggestions** switches suggestions on or off and toggles AI-generated
  follow-ups with their profile and model, noting that AI generation incurs
  extra model usage. The same page chooses the profile and model that correct
  [dictation](#dictation), or leaves the choice to the work machine.
- **Agents** lists the machine's profiles, switches the default profile for new
  sessions, edits per-agent options and usage polling, and leads to
  [Agent sign-in](#agent-sign-in). Changes apply only to new sessions; running
  sessions keep theirs.
- **Presets** adds, edits and removes named launches and orders their fallbacks.
  Start a session there with a saved preset or profile, a work directory and a prompt.
  The session opens once it has started, and Back returns to the presets.
- **General** edits output language, opener consultation, keeping the machine awake,
  auto-naming sessions, scratch folder, picker directories, details panel
  limits and the [usage guard](resource-limits.md#usage-left), whose fallback
  profile is found by typing a part of its name.
  On hosts that support per-agent reserves, each agent that reports usage
  can override the session and week percentages independently. Leave a
  field blank to inherit the global percentage. Zero is an explicit override.
- **Programs** is separated as an advanced category for Neovim's shell launch
  setting while keeping raw execution commands and environment variables on the
  work machine.
- **Skills** and **MCP servers** manage what the work machine gives its
  agents, as described [below](#skills-and-mcp-servers).

Desktop-only preferences (window appearance, themes, key bindings and terminal
display rendering) and profile lifecycle or raw launch commands remain on PC.
Only changed fields are patched on the work host under the same conflict check
and validation as desktop Settings, so hidden fields are never reset and stale
edits are rejected with the user's draft preserved for review and reload. A
work host that does not advertise protocol version 104 is not sent settings asks
and never reports a false save.

### Choosing a model and its effort

Every model field of the Settings (each agent's, the suggestions and dictation
models, presets') and the bot editor's Model choose
by search: the field opens a list with a search box that narrows it by what the
model is called and what the work machine's provider says of it. **Default**
comes first. A model the list does not have, or a list that has not arrived yet, is
chosen by typing its id; a value already held stays shown and selectable when
the list lacks it.

Effort is a dropdown beside the model, Default first, offering what the work
host lists for the chosen model. An unlisted model uses the agent's choices.
An empty list or an Antigravity model ID that fixes the effort hides the
dropdown. It is offered for a Claude profile, Codex, Pi and Antigravity,
presets and a bot. Changing the model or agent drops an
effort the new choice does not take. For older hosts the Codex, Pi and
Antigravity pages keep their text field unless the model fixes the effort.
No other effort fields appear for those hosts.

Under **This phone**, **Notifications** switches background notifications and
each notification type (sharing state with the top bar menu), and **Saved work
machines** lists, edits and adds paired machines.

### Skills and MCP servers

Both pages manage the work machine selected, through the work host, and are the
phone's view of the same pages of the desktop Settings. They show only what
the work host answers: the phone's core derives each verdict (what may be
done, what a confirmation says, what a conflict is), and the screen only draws
it. What is on a page is read when the page opens and again when the user asks;
nothing is read when another screen resumes, on a timer, or while the page is
not in front.

Each page is unavailable, with nothing sent, when the phone is disconnected,
when the machine selected changed since the page was read, and when the work
host does not advertise its protocol version (62 for skills, 64 for MCP
servers): the last case is said as needing an update of the work machine. A
change made while the connection changes is never reported done: it says it
failed, or that it may have reached the work machine and the page is read again.

#### Skills

The Skills page follows [managing skills](skills.md#managing-skills-from-a-window-or-a-phone).
It lists the skills by place, each with its description and where it came from
(shipped, changed shipped, from a repository, a link or the user's own), narrowed
by origin, place and words, and opens one to read its `SKILL.md`, cut at the cap
and saying so. It shows how each shipped skill stands in each place and installs
it in one place or updates every copy; a copy that was changed is left and
named, and is replaced only on a separate confirmation saying that it is moved
to a backup first.

A skill other people published is searched, or named as `owner/repo` or an
address, and read into a **proposal**, which writes nothing. The confirmation
before installing names the repository and the commit, the place and folder it
goes to, every file to be written with its size, and each conflict; the whole
`SKILL.md` can be read from it. **Install** is offered only for a proposal the
core holds that nothing blocks, and installs exactly that proposal; the page
cannot edit it. A repository of several skills lists them to choose from.
From an installed GitHub skill, **Check for updates** opens the same review
with the file changes and any warning about replacing local edits.
Deleting a skill is confirmed with the wording of what is done: a link alone is
removed, a shipped copy is removed, anything else is moved to a backup. The
list is read again after anything was changed, or may have been.

On the phone each step is a screen of Settings that Back leaves one at a time:
the list, one skill's `SKILL.md`, **Get a skill**, and the confirmation of a
proposal. What is typed to get a skill, and the list as read, are kept while
those screens are left and returned to, and are dropped when the connection
changes to another machine. One change is sent at a time: every button that
changes something waits while one is on its way. A
result that arrives after the connection was replaced is not shown.

#### MCP servers

The MCP servers page follows [MCP servers](mcp-servers.md#in-the-settings-window).
It lists the servers kept on the machine with whether each is on, off or waiting
for confirmation, the agents each is given to and where it connects, and says
that a change applies to new sessions only. A switch, a delete and the save of
the form are each one change of the list from the revision last read; the phone
sends that change and the core makes the whole list, so a list changed elsewhere
is refused with the fresh list and nothing written.

When the work host asks to confirm what a server runs, the page shows the
host's review — who provides it, the address or the whole command line, each
header or variable with how it is given, and the secrets kept — and sends the
save again only when the user confirms that review, never on its own. Names of
headers and variables are shown with whether they are set, never their values.

A secret typed on the phone is write-only: it is in the save that carries it and
nowhere else, and is not kept by the core, shown, logged or put in any answer; a
field left empty keeps the stored value. Registry search asks nothing for fewer
than three characters and pages by cursor. Checking a server, and scanning the
other tools' servers, are done only when the user asks.

On the phone each step is a screen of Settings that Back leaves one at a time:
the list, the form of one server (new or changed), the review the work host
asked for, **Registry** and **Other tools**. A form opened from Registry or
Other tools goes back to it. The list's row shows the server's name, where it
connects or what it runs, where it came from, and whether it is on, off or
waiting for confirmation; a switch, **Edit**, **Delete** (confirmed) and, for a
server the work host can start, **Check** are on it, and a server waiting for
confirmation has **Review**, which asks the work host to say what it asks to be
confirmed. The page says who is given servers and that a change applies to
sessions started afterwards, in the words the core gave, and that a bot's Google
and Slack connectors are set up in the bot's sheet.

The form is a draft that lives only while its screen or its review is in front:
leaving it, the page going out of front, a connection to another machine and a
save that was made or may have been made drop it, and with it every secret typed.
The draft is kept, secrets included, while the review is shown and when the
save is refused as changed elsewhere or invalid, so that sending it again or
confirming needs no retyping; a refusal as changed elsewhere says so beside the
list it also shows fresh, and what the work host finds wrong with an entry is
shown beside the form. A secret is typed into a hidden field, is never put in
saved state, and a stored one shows only as set or not set. The phone gives a
new server its id when the form opens, so that the review the work host made of
it and the save it confirms are of the same server.

Registry shows the core's hint below three characters and searches when the
user submits, or after the typing stops at three or more. A result lists the
name, description, version and repository, and each way to run it: one with a
form opens it filled in, and one without is greyed with the reason. **More**
loads the next page, and an answer to a query since typed over is dropped.
Other tools lists the servers found there by tool and file, with the files that
could not be read and the note that not every place was looked in; one opens
the form filled in with its names and no values.

## Connection

The app reads the selected session and open views while it is in front. For a
short absence of up to one minute, the display can keep its common work stream
on the same machine and Android default network. It pauses foreground reads
while away and restores the views on return. On a healthy retained stream, the
app catches up through patches and confirms it has the host's current
sequence using a [display watch barrier](work-protocol.md#the-work-as-a-window-shows-it).
A sequence gap, including a missing final patch, requires a fresh snapshot.
An expired or lost connection, a changed machine or network, or a stream
that cannot confirm it has caught up requires a fresh watch. The display also
reconnects on return if the host does not advertise the display watch barrier
or the agreed protocol is older than 51. While disconnected,
the app shows the work it last received and how long ago that was. Sending
is available once the foreground view is current.

The display waits for a network and for the app to be in front before dialing
or retrying. It can reconnect over the last verified route for this machine
and network. It falls back to the saved local address, discovery and Tailcat.
Messages use the active connection route and are never retried on another route.
If the saved address fails, the app looks for the paired key on the local
network and can follow the machine to a new address after verifying its key.
The app tells an unreachable machine apart from a different machine at the
saved address and from one that no longer knows this device. It also reports
when the gateway answers but the work host does not. A phone that has been
revoked is told to pair again. An app and a work host that share no
version of the [work protocol](work-protocol.md) say which of the two is to be
updated.

## Updating

On the work machine, run `tsumugi remote publish-apk <apk> <build-tools-dir>`
with the signed APK and the Android SDK Build Tools directory containing
`aapt2` and `apksigner`. Make Java available for `apksigner`. The command
verifies the APK, reads its version code, and keeps a copy for the gateway
of that instance. Publishing an
identical build again is safe. A different build must have a higher version
code. A failed publication leaves the current update available.

While the app is open, it checks the selected machine's paired gateway for
a newer version once the gateway answers, even when the work host is
unavailable or its protocol is incompatible. Retrying the work connection
over the same working route keeps the current offer.
It checks when it connects, when you return to it, and every ten minutes while
it stays open. Update checks pause in the background. When the same connection
is retained, the app restores its last offer.
The gateway accepts update requests only from paired clients. The app
downloads an update over that connection when you choose **Download update**.
If the transfer fails or the app leaves the foreground, you can retry from
the beginning. A replacement published during a download cannot change
the bytes of the APK being downloaded.

Before offering **Install update**, the app verifies the download's size
and SHA-256 and checks the APK's package name, version and signer against
the offer and the installed app. If Android requires permission to install
unknown apps from Tsumugi, **Install update** opens the setting for this
app. Return to Tsumugi and tap **Install update** again. Android asks you
to confirm the installation. An in-place update keeps the app's pairings.
On Android 12 and later the update is compiled as it is installed, so a new
version does not start out slower than the one it replaces.

## Building it

The app lives in `android/` and is built with Gradle, which builds the Rust
core from `crates/mobile` and the Tailcat bridge with Go and the Android NDK
for each ABI it carries. It is distributed as an APK.

To build an update for existing devices, set `TSUMUGI_ANDROID_KEYSTORE` to
the absolute path of their original signing keystore and set
`TSUMUGI_ANDROID_STORE_PASSWORD`. The alias defaults to `androiddebugkey`;
set `TSUMUGI_ANDROID_KEY_ALIAS` for another alias. Set
`TSUMUGI_ANDROID_KEY_PASSWORD` if the key has a different password.
Run `./gradlew assembleDebug` and publish
`app/build/outputs/apk/debug/app-debug.apk`. A signed distribution build
gets a version code from the build time. Pass `-Ptsumugi.versionCode=<code>`
when you need to specify a higher code explicitly. Builds using the
local Gradle debug key have version code 1 and cannot be published as updates.

An app built before the updater was added needs one in-place installation
using the same signing key to begin receiving updates.

The phone shows the same [turn errors](details.md#turn-errors) as the desktop.

## Live status

Working dots breathe together, fading and returning with a ripple around
them, while the app is visible and motion is enabled. A session waiting on
you keeps the amber it always had; it does not pulse.
Working session rows show elapsed time when known.

The Issues screen distinguishes queued and starting work from open issues,
shows elapsed time while a session works when its start is known, and
calls out requests for your reply without pulsing.

## Tests

- Only working issues pulse, even when queued and starting share their colour.
- A linked session asking for a reply takes precedence over running.

- polling stops in the background and refreshes immediately on return
- only working dots pulse, and only with motion enabled in the foreground
- a pulsing dot fades to a third halfway through its period and is full at rest
- the phone keeps the full turn error beside its preview
- a turn error keeps its message key

- a session sheet shows the recorded token breakdown and any estimated cost
- a started task's details show the recorded totals and mark the incomplete figures
- the phone can still show session and issue details from a host without task consumption

- a conversation or request can link to a synced issue taken off the lists
- following issue references lets Back return through the details already opened
- a running session's code links wherever it is said, an ended one's only alone in inline code, and neither where the phone knows no such session
- a session that ends turns its link from running to ended
- a card and a Catch Up event of an ended session open its summary, and one that runs again under its code opens the session
- a summary shows only the answer to what it last asked for, and stays through a lost connection
- a summary that cannot be resumed says why and offers no button
- a summary written by AI is offered only by a host that can write it, shows while it is asked for, and a failure leaves the record and can be tried again
- the first listing for a work host sets the baseline for notifications
- notifications follow permission, question, reply and done transitions
- a turn waiting for a reply notifies as a question, and one that reported as a turn ending
- a report the host later judges to wait for a reply notifies once as a question
- only the kinds switched on notify, and a session that changed while a kind was off stays quiet when it is switched on
- a worker's turn ending or failing notifies only as a worker's report, and its question or permission request as any question
- a session failing notifies once
- a session waiting on a permission shows the request and the answers it offers, and one that waits on a dialog it was not told of shows that it is answered at a window
- a long command identified by its visible end shows the command from the hook and accepts Allow once and Deny
- a different or insufficient command ending leaves the request at the window
- a permission request offers to allow for the session only where the dialog does, and never for a dangerous one
- a dangerous request is sent only after a second confirmation
- an answer to a permission request is sent once, and a second tap while it is sent is held
- a permission request of Codex, and one from a work machine too old for the answer, is answered at a window
- the notification kinds start with questions and permission requests on and the rest off, and each is switched on its own
- repeated listings and a change in how the same answer is shown stay quiet
- a new numbered wait can notify after a reconnect
- a selected foreground session stays quiet without deferring an alert
- notification targets keep the machine and session together
- a notification session carries the active question and the agent that can answer it
- an answer from an alert is refused if the stream shows a different wait
- an alert already posted is updated quietly when the question for its wait arrives
- a single-choice notification offers a numbered action for each of up to three options
- several questions, multiple choice and more than three options offer no option buttons
- a single question that accepts words can offer a reply action
- three option buttons leave the alert tap to open the app for an answer in your own words
- the notification watch leaves conversation and usage reads to the foreground client
- availability is lost only when the current default network is lost
- the seeded default network's first announcement leaves the display watch alone
- a short absence keeps the watch and a stale timeout cannot close it after return
- time spent asleep counts toward expiry and loss or a machine change discards the watch
- a suspended display drops heavy sight and restores the requested views
- the retained stream confirms its ordered patches before sending is allowed
- a sequence gap, even at the end of the stream, requests a snapshot
- a retained stream that fails to acknowledge the resume in time falls back to reconnecting
- an older work host starts a fresh watch before actions become available again
- update polling keeps the offer when the same route resumes, and asks again within 30 seconds of the last check at the earliest

- a new sign-in uses the work host generation across display revisions
- a completed sign-in clears the challenge and stops polling the attempt
- a sign-in for a previous machine or a previous attempt cannot update the current dialog
- the same attempt can be checked after the app returns from the browser
- the Android core signs in to a profile's own login across paired connections

- an empty input field shows the plus menu; a typed one floats a small plus over its top left corner, and send stays beside the field
- a session's command catalogue follows its agent, login and working directory
- recently used commands have their own section when the search is empty, and each command appears once
- a history read is tied to the selected session and live work connection
- an open history keeps its session across reconnects and reads again on the new connection
- a turn error never supplies text to the suggestions model
- command and history picks keep the draft's images and respect its send lock
- suggestions are offered while nothing is typed or being sent, each once
- a suggestion of a turn that has since gone on, or of a session at work, is not in its detail
- the agent's own suggestion comes before the generated ones, and none is shown twice
- images alone can be sent as messages or replies and removed from the draft
- attachments stay with their draft until delivery is confirmed
- the draft allows up to four images and locks them during a send
- pictures picked together are all taken in, and the reason one is left out is told
- images fit within 2048 pixels on the longer edge without enlargement
- a contact sheet takes the grid that shows its frames largest within 2048 pixels, without enlarging a frame
- the frames of a contact sheet are the first, the last and those that change most between them, at most nine
- a contact sheet that is too large is encoded smaller until it fits the upload limit
- a file is a video by its type, or by its name when the type says nothing
- the draft says it is extracting frames while a video is prepared
- a draft thumbnail is decoded near 256 pixels on its longer side and a smaller picture is not shrunk
- the same picture is not attached twice to a draft, and a draft cannot be sent while an image is being prepared
- a saved annotation replaces only its image in place, including in a full draft
- a locked draft or stale image reference cannot overwrite an attachment
- a saved image and its original both count as the same attachment
- zoom and pan preserve image coordinates, and letterboxed space cannot start a mark
- stroke widths and pin sizes follow the image's longer side
- small images keep visible strokes and pins stay inside the image
- an arrowhead follows the direction of its shaft
- undo and redo restore the marks, and a new edit replaces the redo history
- the pins are numbered in placement order, including after removal, undo and redo
- a second finger cancels the pending mark and keeps the gesture in Move until all fingers lift
- the prompt and issue routes replace only the target attachment
- assistant_pictures_follow_the_said_message
- assistantRepliesKeepMarkdownAndPictures
- a message's pictures, and the queued messages, come with the session's detail; Claude Code's queue only while the session works, a queue the host keeps whenever it holds something
- the queue panel names the session's agent, says when it takes the messages in, and offers Send now only for an agent with a key that stops a turn
- queued messages are listed a line each and sent now only while connected and once at a time
- a side chat accepts any sendable draft, including attachments alone
- a Send now failure stays with its queue until retry or the queue empties
- a picture's bytes are kept until they outgrow the cache, and a zoomed picture moves only to its edges
- decoded thumbnails share a byte limit and the least recently viewed goes first
- duplicate rows count the same picture once, apart for each conversation and size
- uploads fit the work host's mutation limit and their kept paths are
  submitted with the reply
- a refused upload leaves the prompt unsent
- a changed session after upload leaves the prompt unsent
- the Android core browses, reads and sends images to a session through the
  paired gateway
- the phone lists bot names with their project and stable address
- the Home Chat identity uses the project and bot ids, even when projects have same-named bots
- the Bot list edit action opens the editor alone and is absent from issue and feedback pickers
- tidy_now_leaves_the_chat_to_the_bots_switch_setting
- the_last_completed_tidy_reports_its_time_memory_and_chat_outcome
- tidyActionsFollowTheChatAndDisableTogetherWhileRunning
- slackRecheckStaysVisibleUntilRead
- savedProfileFollowsTheAddressedBot
- eachPendingEditKeepsTheSheetOpen
- a_new_schedule_is_asked_for_the_bot_in_the_mode_chosen
- a_draft_that_cannot_be_read_is_refused_before_it_is_sent
- the_editor_shows_only_the_bots_schedules_with_when_they_run_and_how_the_last_ended
- a_draft_starts_with_choices_the_editor_offers
- schedulesAreOfferedOnlyWhereTheWorkMachineTakesThemAndFollowTheBot
- aScheduleSaysWhenItRunsNextAndHowItsLastTimeEnded
- aScheduleNeedsANameAPromptAndADayWhenWeekly
- onlyASaveThatWasNotConfirmedInvitesSendingItAgain
- slack_is_hidden_before_protocol_88
- slack_uses_direct_asks_only_from_version_88
- only_the_selected_slack_sender_is_allowed
- slack_tokens_are_trimmed_redacted_and_never_returned_on_uncertainty
- slackTokenFieldsForgetBothValuesWhenSetupEnds
- slack_refresh_follows_recovery
- theLastTidyAppearsOnlyWithAResult
- changing a profile refreshes its model choices and a missing choice keeps its saved value
- a lost save keeps the draft and a repeated save still checks the original values
- a lost switch answer prompts a read of Home Chat standing and sends no second switch
- the phone lists each bot's role by its name, and none for a bot without one or with a role it does not know
- a work host that does not advertise protocol 59 is not sent the sign-in asks and its connector rows offer no button
- a connector row says signed in, not signed in or no client, and offers the buttons of that state
- the client is sent before the login begins only when it is new or replaced, and the secret leaves the dialog state as it starts
- a pasted address needs a web address with a code, and one the service refused on ends the attempt with its words
- a redirect caught on the loopback port finishes the login, and one of another login is not taken
- a busy loopback port leaves the paste field to finish the sign-in, and the port is freed when the wait ends
- a finish that fails or is not confirmed is never a sign-in, and a pasted address that fails leaves the wait for another
- a sign-in step is not sent over a connection that changed
- the phone lists issues and tasks with their numbers, grouped under their project or directory
- a group that holds no issue yet can take one, an archived project cannot
- the folders kept in a project's folder, its tasks' and its bots' homes, make no group of their own
- issues sort by priority and then by number
- the phone creates, edits, archives and restores a project through the gateway
- a blank project name is refused before sending
- archived projects remain reachable when their last active task ends
- project saves require a live connection, a name and an idle editor
- reopening during a save follows the same request on the same machine and prevents a second submission
- a save completed away from the editor leaves the project ready to edit or select after creation
- a failure away from the editor is reported once and does not follow the next edit
- the overview counts sessions by state and names those waiting on the user
- the overview counts each project's tasks by state and lists the running and waiting ones
- an issue is saved for a project or a directory with the id the app chose, and saving it again changes nothing
- a task title longer than twenty-five characters is refused before it is sent
- the Android core lists, saves and groups issues and tasks through the paired gateway
- the issues screen shows all groups, only project tasks, or only directory issues
- an issue's state is toned like a session's status, and a priority other than normal is shown
- an issue is toned and labelled by how it stands, and work left unmerged is amber
- issue details name the worktrees left behind and why
- a pull request is worded in title case and toned by how far it got, a last known stage keeps its tone and an unread one rests
- a group's header says whether it is a project or a repository, and only a group that takes an issue has a plus
- a written issue stays with its group, keeps its id across retries, and is cleared once saved
- an issue that may have been saved is asked again with its own id, or saved as a new one with a new id
- a task title is counted against twenty-five characters and an empty title cannot be saved
- an issue is saved with the paths of its uploaded images on lines of their own, only once every upload is confirmed
- a refused upload saves no issue
- an open issue's title and request are changed through the work host's edit ask, and a task keeps its title limit
- an issue that is not open, or not listed, is not edited by the phone, and a refused edit says why
- an issue taken off the lists is not listed by the phone, and one reopened is listed again
- the ✕ of an issue's row and Hide in its details take it off through the work host's ask, and are disabled while it is at work
- a work host that cannot take issues off is not asked, and the app says it needs updating
- an edit that may have been saved is asked again with nothing changed twice
- an issue not at work shows Edit, which opens its words in the sheet, and only an open one's words can be changed; the sheet takes images as a message does
- the State menu offers done and closed for an open, failed or cancelled issue, open for a done or closed one, cancelled for a queued one, and nothing for one at work
- a state chosen in the menu is asked of the work host at once, the words being edited stay as they were, and a refused or lost answer is said in the sheet
- a work host that cannot mark an issue done is not asked, and the app says it needs updating
- what was changed in an issue stays with it until it is saved
- an issue is offered to a bot as "issue #12 を進めて", and a task only to its project's bots
- a bot chosen for an issue opens with the text in its draft, unless the draft holds words already
- a long press on a row, or Select, starts selecting; a tap then checks or unchecks, and Back leaves selecting
- a selection keeps its issue ids when the board refreshes or sorts, and checking another group starts a new selection
- selecting all takes only the issues of the selection's group, and an issue that leaves the list or the filter drops out of it
- changing the machine clears the selection, and an issue taken off the lists cannot be selected
- Copy numbers lists the selected numbers once each in list order, leaves out an issue without a number, and needs no connection
- Ask a bot for several issues offers the same bots as for one issue, without editing, and drafts only the selected numbers
- a draft that holds words or attachments keeps them and gets the several-issue request below, also while a message is being sent
- the selection is cleared after the Home Chat opens and kept when opening it failed
- a bulk plan names each selected issue as eligible or skipped with the reason under the rules of the single-issue actions
- a bulk run re-checks every issue against the live board just before sending it, and skips one that is no longer listed or no longer eligible
- a bulk run sends one ask per eligible issue in list order and never sends one twice
- a bulk run stops when the connection is lost, skips the rest, and does not wait for a reconnect
- a lost answer is reported as unknown, stops the run and is never retried; Retry failed offers only the issues definitely not changed
- a bulk run reports succeeded, failed, unknown and skipped for each issue, and the issues that succeeded leave the selection
- Hide, Mark done, Close and Change priority ask the work host through hide, move and order of the issue, and need a live connection
- the overview rows leave out what is zero and name what waits on the user
- only a conversation with a reply target moves its waiting status into the input field
- only a rollup with several nodes shows a summary before a card for each session and task below
- the summary shows the share of the work completed with a bar
- a card that is running, blocked or awaiting starts unfolded, and a done or failed one folded
- a tap on a card's arrow folds or unfolds it, and a tap on its title opens its session
- a waiting task with no session is not tappable
- a standing is told in words as well as color
- a host that does not speak the rollup is not asked for it
- the detail offers Review after the conversation and timeline only when supported
- a folder outside Git stops count requests until the source changes, the phone reconnects or the app returns to the foreground
- a failed count keeps the previous number and retries
- an idle session checks once, checks every eight seconds when work resumes and checks once more when it stops
- a work host negotiating version 38 or 39 receives no mobile review asks
- the phone asks for the uncommitted changes alone only of a work host that advertised version 70, and tells the comparison and the choice for a review of either range
- a work host without version 70 is read as the whole change, named by no base and offered no choice, and sent no range by any of the reads and changes
- the phone reads the same change, guide, and Viewed marks as the desktop
- review line numbering, word marks and syntax highlighting preserve Unicode
- a text over 64 KB, a diff over 256 KB and a line over 2,000 bytes are left plain, and the pieces always make the text again
- a long line of multi-byte text is left plain without splitting a character
- common aliases of a language, such as cjs, mts, cts, svelte, astro, hcl, tf, terraform and docker, are coloured as their language
- guide sections put core and supporting changes first and start glue and tests folded
- a guide item shows only its referenced hunks, with whole files available separately
- comment drafts stay with their change, file, side and line until saved
- review sending keeps comments and marks only the unchanged versions that were delivered
- the phone asks to resume a review only of a work host that advertised version 66, and reading the position, the changes since and the comment history writes nothing
- a move is made by the core from the revision last read, one at a time; the latest navigation made meanwhile follows an accepted move, and a refused one adopts the other device's position and drops it
- a navigation to a section or item the shown guide does not have is refused before it is sent
- the core tells the position's state, the files the guide leaves out, the files whose history expired and the comments worth showing, so that the screen derives none of them
- "Reviewed up to here" sends the token of the changes shown, and a refusal returns the changes as they stand
- a navigation names the guide's own section index, not the place the section is shown at
- the offer to continue names the saved place, is not shown where the user already is, and moving to it sends nothing
- a refused move shows where the other device is and offers to continue there; taking it writes nothing and a later read keeps it only while that position stands
- a position that is gone shows its reason, the sections and files to review again with the missing ones struck out, and the others open from the list
- a file the shown guide does not name opens from the list of all files
- no move is sent before the position was read, or after one whose result is not known until it is read again
- a work host without positions hides the offer, the changes since and the comment history, whichever answer says so
- the changes since are listed as added, changed and removed, mark the files the guide does not mention and those whose history expired, and say when nothing was confirmed or nothing changed
- a refused confirmation shows the list as it stands, and the next confirmation sends that list's token
- the comment history lists the comments worth showing, or all of them when asked, and shows the lines as they were and as they read now without moving a comment
- segments join without a space in Japanese and with one between words of other scripts
- silence and an unrecognized stretch start the recognizer again and keep what was heard
- the words of a stretch that ended in an error are kept
- a second end of the same stretch starts the recognizer only once
- a busy recognizer is started again after a wait that grows, and given up after several failures in a row
- an error that cannot pass stops listening at once and keeps the words
- two quiet minutes stop listening, and resuming goes on with the same words and time
- the background pauses dictation with its words
- Done waits for the last words, but not for long
- Cancel drops the words and what the recognizer still tells
- leaving hands over the words heard and stops the recognizer
- a dictation that is over, or paused, leaves no timer waiting
- a correction that arrives after the sheet's words were edited or sent changes neither them nor what sending said
- settled stretches queue behind one request and share the corrected context
- Done reuses finished corrections and waits only for outstanding words
- a failed stretch waits for new words or Done before retrying
- a failed tail keeps earlier corrections and the whole original
- pause preserves progress and leaving cancels correction for that session
- a spoken trigger reuses corrections unless it cuts into corrected speech
- the sheet remembers the chat and retries a failed lookup only on Done
- corrected words replace the ones heard only while the draft still holds them
- the original and the corrected words can be swapped until the draft is edited or sent
- a failed correction leaves the words heard and says why
- an answer to an earlier dictation does not touch a later one
- the dictation button shows only on an empty field beside no pause button, and the menu holds it otherwise
- a work host without version 79 is not asked to correct dictation
- only the last piece completes a reading normally
- an error or interruption ends only the current reading
- a widget keeps why its bot could not be read until a read succeeds or another bot is chosen
- a widget shows a failure beside a saved reply even after the bot returns to idle
- a late read cannot update another bot or undo a newer successful read
- a new connection retries a failed automatic read once
- widgets of one bot share one read even when setup already has a preview
- a saved reply keeps code fences for speech and a reply of only marks counts as absent
- the whole of a reply whose start a list told is read once it is written, and not again by the lists after it
- a widget's reply keeps its lines and loses the marks of its Markdown
- a widget with no reply asks for one when it first hears that its bot is not working, and not on each list after a failed read
- a machine that cannot be reached or refuses the phone is reported while a widget's bot is chosen
- updates are served only to paired clients without consulting the work host
- an update channel opened after revocation is refused
- publication is monotonic and an open download keeps its original bytes
- a short or modified download is refused before it replaces the output file
- a download cannot switch to an update published after its offer
- an update must be newer and match the advertised version, app and signer
- an update hands over the compile profile packed in it, and one without a profile still installs

- a session whose turn ended with work still running says In background, not Working, in the working tone
- a session's status is worded by what it waits for, and toned by whether it works, waits on you, is done, is idle or has failed
- a worker's turn ending or reply is badged by whom it reports to in the idle tone, and its question is still waiting on you
- a session waiting on its workers is idle, badged as waiting on its opener for a worker and as waiting for workers for any other
- a question to choose from is badged "Choice needed" and a turn waiting for a reply "Waiting for your reply", both in the attention tone
- a turn that ended with a report is idle and one that waits for a reply is not
- a turn that only reported is a message to send and waits on no one, and a host that does not judge leaves every turn waiting
- the notification stream tells a turn that only reported from one that waits for a reply
- the sessions are rows for those that opened none, with the workers folded into the row of the session that opened them
- a worker that asks has a row of its own among those waiting on you, and one that reports does not wait on you
- a leader is folded as a chip into the row of its requester, and one whose requester ended into the bot's current Home Chat
- a leader whose requester ended and was no bot's is a row of its own
- a leader's subtitle says it was requested by its requester and never that it reports to it
- a leader whose turn ended waiting for a reply stays among those waiting on the user, and its row says whose task it is
- a leader whose turn only reported is idle, waits on no one and is folded into the row that holds its reports, in the list and in the notification stream
- the tasks list says by whom a task was requested, and says nothing for a task the user started
- a session whose opener is not listed, or that would open itself, is a row of its own
- a Home Chat folds only for the current consultation and stays independent on later direct turns
- the names of the sessions that opened one run from the first to the last, and a long line keeps the last
- the host tells a session subscriber which listed session opened each session, and reads the states of a host that does not
- the phone names the listed session that opened each session, in the list and in the notification stream
- the phone lists each session with its code, directory, profile and model, and none for what the host does not know
- a model id is worded as the model's name, a Claude model by its family and version, and any other as it was given
- the session detail carries the model its conversation reports
- the host lists the model a session was started with, and the one its conversation reported once it was read
- a session's second line shows its code, and the start of its id for one without a code
- an agent is shown by its icon where it has one, and by its initial otherwise
- Claude Code, Codex, OpenCode, Pi, Cursor CLI and Antigravity each have an icon
- the details sheet lists the directory, code, id, agent, profile, model and bot of the session, leaving out what is not known
- the phone names the bot that leads a task's leader session and the bot whose Home Chat a session is, and none for a worker
- a home chat lists its bot's tidy and wakes and not a queue
- the first three schedules show until all are asked for
- only a one-time wake is cancelled
- a row ends with when it runs or why not
- a failure is said before a wait
- a session's second line says the bot it runs as after the model, and leaves it out where the session is named as the bot
- the overview leaves out a worker whose turn ended but not one that asks
- the overview counts a turn that ended with a report as idle and names only one that waits for a reply
- the overview counts a session whose program exited as failed and not asleep, and names none of them
- the overview names a failed session in the error tone and one that waits in the attention tone
- the overview has no done count of sessions
- the count rows read waiting, working, in background, failed, idle and asleep for sessions and leave out zero
- the issue count rows are toned as the issue states are, and queued is working
- board_updates_follow_snapshots_resumes_and_board_inputs
- the_open_session_is_told_again_when_its_subagents_or_its_standing_change
- omitted_boards_preserve_rows_only_within_one_connection
- the rollup count rows say not started as the desktop does and tone as it does
- a card of the rollup is toned as the desktop tones its node, and not started rests
- Catch Up count rows skip zeros and keep the review order and tones
- Catch Up times use local day and year boundaries
- the period starts at coverage or confirmation and prefers the snapshot time for its end
- acknowledgment is visible only with a boundary or while confirming
- a turn that ended with a report is idle and never done in Catch Up
- a Catch Up event says its states in title case with their tones, and a pull's stages as Issues says them
- a project's reports are its own, newest first, and say whether they are unread
- a report is drawn as the one bot of its name in its project, and as a page when there is none or more than one
- a pinned resource is told by its target: a web page, another address, a memo, a picture or any other file
- a pinned text file is read by its path; a long one is cut between characters and says so
- a pinned folder, a file that is gone and one that is not text each say why nothing is shown
- a report leads to its listed session, and else to its issue
- a project without reports has no reports section
- a report in Catch Up opens its page by its id, and leaves once acknowledged
- a lesson in Catch Up is saved, edited or dismissed, leaves once settled and stays through an acknowledgment
- the phone settles a lesson only on a host that advertised version 82
- a report page shows only the answer to the report it last asked for
- a report read stays shown through a reconnection, and one that failed is read again
- the phone reads a report only of a host that advertised version 77, and shows the words it refuses with
- the six tones and every state word are the desktop's
- every status tone has a colour of its own in the light and the dark theme
- the drawer lists the screens, then the machines with the selected one marked, and Bots only opens while connected
- the drawer marks the screen in front and says how many sessions wait on the user
- the sign-in row says how many profiles are signed out or that a sign-in is under way
- an option is chosen by the number its dialog draws, and words of one's own go under the number after the options
- an answer that did not reach the session is told, and one that did is not
- a question in the conversation marks the options picked and keeps words written by the user, alone or beside the options
- a question that Codex, Antigravity or OpenCode asks is drawn as one of Claude Code's is, with the answer given to each of its questions
- a question turned away or left without an answer is drawn as not answered
- a question waiting on the user is offered with its options, one question or several
- a question Claude Code told the work host of and left out of the conversation is offered all the same, and only while it waits
- a question that arrives as an append to the conversation is offered at once
- the phone uses the question the work host read for the same wait
- a missing Secret notification opens the session without offering an answer
- the phone sends Secret values directly and keeps them for correction only while the question stays open after a failed send
- a work machine without question details leaves another agent's dialog at the window and takes no answer for it
- a question left from an earlier wait or a session no longer waiting for input is not offered
- sending one answer does not hold the next question's controls
- a choice-only question shows only the choice controls and discards stale free text
- a question the phone cannot press is left to a window
- a question that takes several options is answered by ticking options, and one that takes one by choosing one
- a call's questions are answered in turn and sent once the last is chosen
- a question left unanswered or answered with nothing is not sent
- the answers sent say how each question takes its options and what was chosen for it
- an answer to a single question that takes one option still reaches a work machine that speaks only the earlier ask
- an answer the older work machine cannot take is told and not sent

- a conversation reads as what was said, plans, questions and runs of work between them
- the thinking and calls between two things said are one run, and a lone call is one line
- a run is headed by what its calls did, or by what the latest call is doing while it runs
- a run counts the lines its edits added and removed and the calls that failed
- a summary of progress is drawn as a note of its own between the runs, never inside one, and thinking stays in the run
- a call's line says its kind, its verb and its target, and opens to what it was given and returned
- an edit opens to a diff whose lines carry the language of their file
- Markdown is read into headings, paragraphs, lists, quotes, tables, rules and code blocks
- emphasis, strong text, strikethrough, inline code and links keep their style in a span
- a list item keeps its marker and its depth, a task item its check, and a quote its depth
- a table keeps its alignment, header and rows
- text that is not Markdown stays as written
- a code block is coloured by comments, strings, numbers and keywords of its language, and left plain in a language not known
- a bare web address in text is a link

- the Catch Up badge counts live questions, asking held starts, lessons,
  reports, events and one item per pull with failed checks
- the badge caps its label at 99+ and keeps the full count for screen readers
- automatic Catch Up reads respect freshness and pending acknowledgment
- the Overview opens Catch Up, the bot list, an issue, Issues filtered to
  tasks or to repository issues, the session list and the agent login from
  what it shows, and only a signed-out usage row leads to the login
- Back, the arrow and the swipe go through the screens visited one at a time
- a screen opened again is in the history once, and the one just before is gone back to
- a screen chosen from the drawer is a step of its own, and Projects leaves no open project behind
- a session chosen beside an open one replaces it, and one opened from within it is a step
- a bot's chat still opening is a step that its own answer fills or takes away, and no later screen is
- a session or project that is gone is passed over, only while the machine is connected
- the history keeps twenty screens, survives being saved, and starts at the session list when what was saved cannot be read
- a notification and a widget start the history with a screen behind what they open
- the Overview lists each linked draft, open or review-requested pull request
  once for the selected machine and opens its GitHub page when chosen
- the Overview leaves other stages to Issues, which keeps their links
- the Overview uses the host's last stages while disconnected and drops
  its refresh demand when left
- an older host leaves out the pull request section without affecting the
  rest of the Overview or Issues
- Overview and Issues show one review comments action per pull request row.
  Overview adds pending or draft-ready requests absent from its handoff rows
- the phone reads feedback from the selected machine when the view is opened
  and Send names only the selected read revisions
- a send shows the session, queue or desktop draft result. Changed feedback
  stays available and a disconnected phone cannot send
- Ask a bot opens the selected project's Home Chat with the pull request
  URL, keeps existing draft text and waits for the ordinary Send button
- the notification service takes a baseline on connection, alerts for newly
  arrived feedback without showing comment text and opens the matching pull
  request on the right work machine
- a host that speaks 46 still shows the ordinary pull request links while
  omitting review comments, bot shortcuts for them and their alerts
- the overview's usage lists each profile with limits, the login nearest its limits first and those without numbers after
- a usage row carries its agent's key, and names the agent only where the profile is not named as it
- a profile that is signed out, not polled, unread or whose ask failed says so in place of numbers
- a limit past its reset is shown as reset, and a limit is toned by its severity and by being high
- profiles whose agent has no limits are not listed, and profiles sharing a login show their own selection of limits
- the phone declares the agents in sight only while the overview is open
- an older work machine is told apart from one with no profiles
- the details sheet declares the open session's login alone, and only while it is open: neither the agents nor the machine's resources are in sight for it
- a session whose agent has no usage limits declares no login and its sheet has no Usage section
- the sheet's usage is the Overview's row for the profile that has the session's login, and shows held limits at once while the profiles are not yet known
- the Android core lists the machine's profiles and reads their logins through the paired gateway
- the machine's resources are requested only while the overview is open
- system readings keep each percentage and note and distinguish missing from zero
- a resource shows its rounded percentage or N/A and uses desktop warning thresholds

- a part of the conversation is kept by the message it begins at, so a longer conversation keeps what is open
- a conversation read from its end names its parts by their place in the whole, and tells how to read further back
- reading further back is asked of the open session alone, and again after a new connection
- a plan counts the steps done, and an edit tells the lines it added and removed
- every kind of work has an icon and a colour of its own in the light and the dark theme
- every coloured word of code has a colour of its own in both themes and plain text has none
- code keeps its text whatever it is coloured by
- only a web or mail address is opened when tapped
- the composer's plus menu and the issue sheets offer choosing any file, and a picked image goes the way a photo does
- a file picked shows as a chip with its name and can be removed, and the same file is not attached twice
- a file over the work host's upload limit is refused as it is picked, naming the limit
- files are uploaded as persisting to the work host when a message is sent, and as persisting for an issue or a task when it is saved
- the paths of uploaded files are added to the end of a message or a request, one to a line
- a failed upload sends and saves nothing and keeps the draft with its files
- a work host before version 35 is not sent a file, and the app says it needs updating
- the drawer lists Settings below Bots and above Work machines, always enabled even while disconnected
- Settings separates Work machine categories from This phone settings and preserves the previous screen when returning
- the model search matches a model's id, name and description in any case and any word order
- a model outside the list stays chosen and shown, and what was typed can be used as a model
- an effort is offered from the chosen model, else its agent, and dropped when a new model or agent does not take it
- a bot's effort change counts as a launch change and clearing it is sent as none
- the switch for other projects shows what the bot has and is offered only where the work host takes it
- a work host that does not take efforts shows no new effort field
- work machine settings send only changed fields, preserve unedited and hidden fields, and never transmit raw commands, environment variables or login paths
- a concurrent PC edit rejects a stale Android save, preserves the user's draft and offers reloading the latest host settings
- a lost save response or mid-save disconnect preserves the draft and never falsely reports saved
- a work host that does not explicitly advertise protocol version 104 receives no settings asks and cannot falsely save
- invalid host settings or invalid field values are rejected without overwriting settings.toml
- the Skills and MCP servers pages read only when opened or asked, never on resume of another screen
- a phone disconnected, switched to another machine, or paired with a host that does not advertise 62 or 64 is sent nothing and says why
- a change whose answer was lost is reported as possibly done and the page reads again, never as saved
- the skills list gives each skill its origin, description, place and how a delete is worded, and each shipped skill its standing in each place
- a preview says it was cut at the cap
- installing and updating shipped skills answers each place, names the copies left because they were changed, and replaces them only when asked to with their places named
- naming a skill gives a proposal or the skills to choose from, and an install is sent only for a proposal the core holds, confirmed, nothing blocking
- the confirmation names the repository and commit, the place, every file and every conflict
- deleting a skill is confirmed with the wording of its origin and refused for one the list does not hold
- Back leaves a skill's text, Get a skill and a confirmation one screen at a time, and out of Settings returns to the same session, draft and scroll
- the skills list is grouped by place and narrowed by origin, place and words, and a place with nothing in it says so
- Install, Update and Update all are offered from what the core says each place can do, and none while a change is on its way or the page is unavailable
- a copy left because it was changed is replaced only after a yes to the question the core asked, and a no leaves it
- a change that may have been made is said so, is never shown as done, and reads the list again
- a result that arrives after the connection was replaced is dropped
- what was typed to get a skill is kept across its confirmation and back, and a blocked proposal cannot be installed
- an install is sent only from the confirmation screen's own button, with the proposal it showed
- the MCP servers list shows names and whether a value is set, never a value
- a switch, a delete and a form each send one change that the core makes into the whole list from the revision read
- a stale revision answers with the fresh list and writes nothing
- a save the host asks to confirm is sent again only with the review it showed, and a confirmation the core does not hold is refused
- a typed secret is in the save request alone and in no outcome, state or debug print
- a registry search of fewer than three characters asks nothing, and a page gives each option's draft or why it cannot be added
- Back leaves the MCP review, the form, Registry and Other tools one screen at a time, and a form opened from Registry or Other tools goes back to it
- a server's row says whether it is on, off or waiting, and offers Check only for a server the work host can start, and Review only for one that waits
- a switch the work host asks to confirm shows its review, and nothing is sent again until the review's own Confirm is tapped; Cancel leaves the form as it was
- the confirmation sends the same change with the secrets typed and exactly the references the review showed
- a typed secret is dropped when the form is left, when the page goes out of front, when the connection changes and when the save is done or may have been, and is never in saved state or printed
- a save refused as changed elsewhere keeps the typed form and shows the fresh list; one refused as invalid keeps it and shows what is wrong beside it
- a new server is given its id by the phone, and the same id is sent by the save and by its confirmation
- a registry answer for a query typed over is dropped, a query under three characters asks nothing, and More asks with the cursor of the query shown only
- a template from Registry or Other tools opens a form with names and no values, and a registry option that cannot be added is not opened
- a second tap on a switch, Delete or Save while one is on its way is held, and an answer after the connection changed is dropped
- older hosts show no Secrets and Variables section
- only Variables show their values and an empty edit keeps an existing Secret
- a failed save keeps the typed value until the user saves, cancels or leaves
- deleting an entry requires confirmation
- a project without repositories has no Repositories section in its details
- merge readiness is offered for a session in a repository or a task's folder, and not for a Home Chat outside Git
- merge readiness is asked only of a work host that explicitly advertises protocol version 58, and an older host is never sent the ask and is said to need an update
- a refused readiness read says why, and a phone never judges a row itself
- a readiness read through the paired gateway keeps every field of the host's answer
- a session's working directory and a project task's folder are what the phone asks readiness for, and a task folder lists its worktrees to ask for each
- readiness is shown as current only when it was read over the live connection of this foreground view
- a disconnected, failed, refreshing or reconnected readiness keeps its last data marked as last known, with no verdict of Ready to merge
- a read for another path, or an older read, never replaces what is shown, and a newer head replaces the older reading whole
- a check that was not read, not configured or not applicable is never shown as passed
- Merge readiness opens from a session's details for its working directory and from a project task's details for its folder, and is offered for neither when there is none
- the readiness row says the counts once they are read, and says nothing of a verdict before
- the headline is green only for a current reading with nothing to attend to, and a last known or unconfirmed one is muted with when it was read
- a row shows a check not read, not set up or not applicable as such, never as passed, and an unconfirmed reading shows no passing tone
- a failed GitHub check opens its log, a pull request and review threads open on GitHub, and an address that is not a web address is not opened
- the local review opens the session's Review when one lists the worktree, and says it is opened at the desktop when none does
- a check whose log is on the desktop or whose links could not be read says so
- a task folder lists its worktrees with repository, branch, commits ahead and unmerged, each opening its own readiness, and Back returns to the task
- a pending check, and a summary of only pending checks, are drawn in the working tone and not the warning tone, from the host's `pending` and not from the text
- readiness is read when the screen opens, on returning to the foreground, by hand, on reconnecting and periodically while connected, and never while hidden or disconnected
- a read answering after the screen left or the connection changed settles its own attempt and never leaves the screen reading for ever
- a work machine that needs an update is told so and is not read again by the interval
- the counts line says Ready to merge only for current data with no blocker or warning and every check that applies read

- the send button's place holds Pause only while the session works, the field is empty, nothing is attached, the connection is live and the work machine takes the ask
- typing, an attachment, an idle session, an agent without a stop key, a lost connection and an old work machine each keep the send button
- a pause is asked once at a time, a failed one says whether it never reached the work machine, was refused or is unconfirmed, and what it said is forgotten once the session cannot be paused
- the console view is read only while the view is shown, the app is in front and the connection is live, and a Refresh reads at once
- keys from the console view go only while it can be read, one batch at a time, and the screen is read again right after those sent or unconfirmed
- Ctrl+C is sent only after a confirmation, and an unconfirmed key is never sent again by the app
- a screen that cannot be refreshed stays shown as out of date with the reason, and a view with no screen says why none can be read
- a span without colours takes the console's own, and an inverse span swaps its colours

### Claude MCP requests

The phone and desktop can expand a recognized single-choice Claude MCP
request and show the server, operation, choices and a decline button.
Submission stops if the form changes. Answer other forms at the PC.

Tests

- only_single_choice_forms_expand
- accept_requires_the_chosen_label

### Remote MCP sign-in on Android

After saving a remote server, review its discovered or manual OAuth client
in Settings. Sign in through the browser, returning automatically or by
pasting the redirect. The phone shows when to sign in again and lets you
sign out. Older hosts retain static header management.

Tests

- oauth_uses_the_advertised_plain_route
- oauth_reports_reauthentication

### Preview a development server

Open **Ports** from Overview to see listening processes across live sessions
and running terminals. Copy a machine address or open a loopback server in the
phone browser.
The phone requests this list only while it is visible.

A session with a web server shows a ports button with their number beside its
pages. It lists the servers, each to open in the phone browser or stop
previewing. A listening port that serves no web page is not offered there.
One preview at a time uses the paired route and a phone loopback address.
Stopping, leaving the session, losing the connection or leaving
the app for a minute closes the preview and its connections.

Tests

- a_port_subscription_round_trips
- machine_ports_follow_running_terminals
- a_terminal_s_server_can_be_previewed_from_the_machine_s_list
- only_loopback_servers_are_offered
- only_ports_that_answer_with_an_http_status_are_web
- aSheetRowNamesThePortAndOffersToOpenOrStopIt
- a_forwarded_port_carries_bytes_to_the_work_machine_s_loopback_and_back

### Failed CI checks

Overview and Catch Up offer failed CI checks for review through the pull
request inbox. A new failure can notify you there. Sending requires choosing
the feedback to send.
