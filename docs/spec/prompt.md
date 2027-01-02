# The prompt

The prompt under the focused window's console is where messages to the
session or draft it shows are written, in Neovim
([content](content.md)). Ctrl+Enter, or Ctrl+s, sends what it holds there: a session gets
it as its next message, and a draft starts its session with it.
The prompt is left empty, in Neovim's normal mode. Sent
empty, it passes Ctrl+Enter itself to the session, as Claude Code's own
input would take it; a draft gets nothing from an empty prompt.
Tab on an empty prompt likewise goes to the session, where Claude Code takes
the prompt it suggests into its input, and then brings that input into the
prompt to edit; with no suggestion nothing comes. An agent whose input Tsumugi
cannot take back, such as Codex, gets the Tab alone. On a prompt holding text
or images, Tab is Neovim's.

The prompt starts in Normal mode and returns to it when focus leaves.
An insertion key focuses the prompt and starts editing at the position
that key selects. Clicking places the cursor on the displayed text.
Browsing history keeps the current mode, and each replacement can be
undone in one step. Press Escape twice in quick succession to return
to the sidebar. A later Escape starts a new pair.

Opening a session or draft and cycling through windows land on the prompt.
Each window has one stop. Move up to operate the console and down to
return. Clicking a session's live console selects its window with the keys
in the prompt. Reading and direct input keep the keys on a click.
The footer shows who takes the keys. The prompt dims while the console
has them, but stays legible when a choice takes keys from the prompt.

A shell's window shows no prompt: its console takes the room and every key,
and the keys that would go to the prompt stay with the shell.

## Messages that wait

While messages wait in the shown session's [queue](queued-messages.md), the
card says how many above what is written, and with none waiting it takes no
room. A click lists them, a line each, and another folds them away. **Send
now** stands beside the count for an agent that has it; while one is under way
it cannot be pressed again, and one that fails says why on the card.

A prompt the work host queues leaves the prompt empty, as a sent one does; a
refused one stays in it, with the reason.

With a work host that supports [side chats](bots.md#side-chats), you can
use **Side chat** beside the prompt to send its text and images to a
working bot in parallel, or choose **Side chat** on one message still
waiting at the host, attachments included. Messages queued inside the
agent stay there. A successful start clears a sent draft. A failed start
leaves the message in place and explains why. The current
conversation stays open and the start notice opens the new session.

## What is written stays with what it is written for

What is written in the prompt belongs to the session or draft the focused
window showed while it was written. Focusing a window that shows another puts
it aside and brings back what was written for that one, with the cursor where
it was left while the window stays open; nothing written for one session is
sent to another by moving between windows or tabs. Text the prompt is given
after what it holds, such as a session's input taken back, leaves the cursor
where it is. A tab or a session's row with something set aside for it is
marked.
What is written outlives the window: opened again, each session gets back what
was written for it, all but a new session's that was never started.
Each window of an instance has a prompt of its own. What one window writes for
a session is kept beside what another writes for another session; two windows
writing for the same session do not see each other's text, and a window opened
later gets back the one kept last.
What is written with nothing open becomes the first prompt of a new session
opened next. The empty page offers the same prompt as a draft. Opening an
existing tab and coming back keeps the unfinished prompt and its attachments.
Sending starts a [scratch session](tree.md#scratch-sessions) with the agent
setup chosen on that page. If the start fails, the prompt stays editable.
With no worktree in the middle, the empty page offers files and commands
from the scratch folder.

Closing a session's windows keeps its unsent text and attachments
with that session. Closing the last window of an unstarted draft transfers its
prompt to what the focused window shows next.

Text taken from Claude Code's input goes to the session it was taken for, even
when another window is focused by the time it arrives. A message that cannot
be sent goes back to its session. So does one the work host does not answer
for within a few seconds, with a word why.

While the focused window's session waits on an answer, the prompt's keys and text are
that answer, sent to the session; what the prompt holds stays for after.

### Tests

- the empty page keeps its prompt and attachments across tab changes
- a scratch send moves the prompt once with the chosen options
- a disconnected scratch send keeps the prompt on the empty page
- pressing the empty page dock focuses the prompt
- the empty page offers scratch files and commands when no worktree is shown

## What it offers as it is written

`@` at the start of a word offers what it can name: the sessions; the entries
of the open worktree, walked a directory at a time, or from the root of the
disk when the path starts with `/`; and the files git tracks there, found by
any part of their path. Sessions in the open workspace come first, followed
by those sharing a project with it, then other sessions and files. What follows the `@` narrows the offer. Picking a
directory goes on to offer what is in it. Hidden entries are not offered but
can be typed.

`/` at the start of a word offers the shown session's agent's commands,
narrowed by what follows the `/`. A Codex session or draft offers Tsumugi's
catalog of Codex built-in commands immediately; availability in Codex depends
on the installed release and its configuration. Enabled skills are fetched
from Codex for the current directory and offered alongside the commands.
Picking a skill inserts its Codex invocation, beginning with `$`. Typing `$`
also offers skills. Skills refresh periodically; an unsuccessful refresh
keeps the previous list, and built-in commands remain available.

A Pi session or draft offers Pi's built-in commands, and those its
extensions, prompt templates and skills add, as Pi lists them for the
login its profile runs in.

An OpenCode session or draft offers OpenCode's interface commands at once, and
those its server lists for where the session runs or a draft would start, as
OpenCode lists them for the login its profile runs in: its own such as `/init`
and `/review`, the project's and the user's custom commands, and the prompts
of its MCP servers. Until OpenCode has answered, or when it cannot, only its
interface's commands are offered. Those that appear only on some screens or
releases, such as `/update`, are not.

`Ctrl+p` in an OpenCode session or draft recalls the prompts sent in the
session's directory, taken from the conversations OpenCode keeps there, not
from the input history of OpenCode's own interface, which mixes every
project's. Only the latest conversations are read, and the first recall after
OpenCode has written may take a few seconds.

A Cursor session or draft offers Cursor CLI's built-in commands at once, and
after them the custom commands and skills it finds in the directory it runs in
and in the Cursor folder of its profile's login. They are read from files, not
asked of Cursor, so a draft offers them as a session does; a command Cursor
takes from a team's dashboard or a plugin is not offered. The prompts sent in
the directory's Cursor conversations are the history the prompt recalls, oldest
first.

An Antigravity session or draft offers Antigravity's built-in commands, and
the skills it finds for the directory, in the workspace and in the user's own
folders, as slash commands. Antigravity does not list its commands without
saving a conversation, so Tsumugi reads those files itself and never asks it.

A Claude Code session or draft offers Claude Code's commands, the account's own
skills and plugins among them, as Claude Code lists them for where the shown
session runs or a draft would start. Until
Claude Code has answered there, or when it cannot, `/` offers nothing. The list
is asked for again once it is a minute old, the older one offered meanwhile.

Sending the prompt closes what it was offering, leaving the words as written.

## A shell line

A prompt whose first character is `!` is a shell line for Claude Code, and the
card shows it as one. Sent to a session, it runs in Claude Code's bash mode,
as if typed there, and its output joins the conversation. A draft does not
take a shell line; its session is started with a message first.

## A pasted or dropped image

An image pasted into the prompt, with no text beside it on the clipboard, is
saved as an attachment, separate from the words being written. Pasted while
a session's console has the keys, it is attached all the same and the prompt
takes the keys, as it does for text, so Ctrl+Enter sends it.
Image files dragged onto the focused window's console or prompt are attached
as pasted images are, a copy of each in the order dropped, wherever a
pasted image would be; other files dropped there are attached as files
([attaching](#attaching-screenshots-files-and-links)). They are taken also
while the sidebar or the details have the keys, and the prompt takes the keys
then. Attachments
show previews and can be selected and removed with the mouse or keyboard.
While images are attached, the text area fits its actual screen lines, up to
the configured maximum, without reserving the minimum text rows. Attachments
belong to their session or draft, stay with a prompt set aside or restored after a
failed send, and are kept past the window alongside saved prompts.

Sending delivers the words and images in the receiving agent's format;
image paths are added only at sending, never to the Neovim buffer. A
running Claude Code or Codex session gets each image pasted into its input
as its own attachment, as a file dragged onto a terminal is, before the
words. Claude Code is given the words and Enter only once it shows each
image taken in as its `[Image #N]`, waited for up to ten seconds an image,
from a window as from a phone, so an image never joins the next prompt; a session started from a draft is given them with its first prompt,
which Claude Code receives as files named in the prompt. A running Pi
session gets each image's path before the words, which Pi reads as a file
of the conversation rather than an attachment. A running OpenCode session
gets each image pasted into its input as its own attachment; one started
from a draft is given their paths in its first prompt. Images
can be sent without text. A shell command cannot carry images.
PNG, JPEG, GIF and WebP images are accepted; another kind is refused with a
notice. A video is not taken. A saved image is kept for a week after it is
attached, so an older attachment may need to be attached again.

## Attaching screenshots, files and links

The prompt's `+` (`attach.menu`, [keys](reference/keys.md#actions)) offers
to attach a screenshot, now or after a few seconds, a screen clip, a file, or a
link. A screenshot is captured as a resource's is
([resources](resources.md)), and the part chosen is attached as a pasted image
is. **Record screen clip** (`attach.screen_clip`) records a clip as a
resource's is recorded, and attaches its sheet as a pasted image is. A file is chosen in the
picker, among the files where the tree's cursor is, as the picker's files
are ([tree](tree.md#searching-more-than-sessions-and-directories)), and the
project's resources; a link, or a path the picker does not offer, is typed
into a field of its own. The New Task and Local Issues forms have the same
`+`, and the same keys open it from their fields.

The `+` menu in the prompt, New Task and Local Issues lets you search local
issues by number or title and insert a reference at the cursor. In Normal
mode it goes after the character under the cursor. In the prompt, typing
`#` followed by part of a number or title also offers issue references.

The `+` also offers **Choose file from computer…** (`attach.browse`), which
opens the operating system's own file chooser, the desktop portal's on Linux,
and takes several files at once. What is chosen is attached as files dropped
on the prompt are: images as pasted images, other files as files. Where the
work machine is another computer than the one the window is on, the files'
paths mean nothing there, so a file that is not an image is read here and
uploaded to the work machine, and what is attached is the path it was kept at
([the work protocol](work-protocol.md#keeping-a-file)). A file larger than the
upload limit is refused with a notice, and a work machine too old to take an
upload says "Update the work machine to attach files". Cancelling the chooser
attaches nothing.

A file that is not an image, and a link, are shown beside the images and
removed as they are. They are never written into the Neovim buffer: at
sending, each is named on a line of its own below the text, for the agent to
open itself. A prompt put back after a failed send holds them as
attachments again.

Where the console's program has the text instead, as in a shell or while
Claude Code is answered from the prompt or passed every key, the program is
handed an empty paste, as a terminal hands on an image paste; Claude Code
reads the image off the clipboard itself. A file dropped there is not taken.

### Tests

- the plus menu offers choosing a file from the computer beside searching the work machine's files
- files chosen are attached as files dropped are, images as pasted images and the rest as file attachments
- a file chosen for a work machine on this computer is attached by its path
- a file chosen for another work machine is read and uploaded, and its kept path is attached
- an image chosen for another work machine is uploaded as a pasted image
- a file over the upload limit is refused before it is sent, and the others chosen are still attached
- a work machine speaking a version before 35 is not sent a file and the user is told to update it
- a file kept for a prompt is kept with the prompt's pasted images, and one kept for a task or an issue with theirs
- cancelling the chooser attaches nothing

## Annotating a draft image

Click an image thumbnail in the prompt or an attachment form to open its
editor over the window. Draw with the pen, rectangle or arrow, or place a
numbered pin with an optional short note. Zoom and pan while working on
the same image. Change the drawing color or width, undo or redo an edit,
remove a pin, or clear the marks.

Save replaces that attachment with an annotated PNG in the same position.
Open it again in the draft to revise the saved marks, or cancel to return to
the attachment as it was when opened. The editable marks stay in memory
while the draft is open. Sending the draft or saving the form uses the PNG.

### Tests

- saving replaces only the image opened and keeps its attachment position
- a later save response cannot replace a changed or removed attachment
- reopening uses the original and the saved marks, and cancel keeps the previous save
- a failed save leaves the draft and the open edit available
- undo and redo restore the shape list, including clear and pin removal
- pin numbering follows placement order after deletion and undo
- zoom and pan leave the coordinates of the marks unchanged
- flattening draws at original size and writes a PNG regardless of the input format
