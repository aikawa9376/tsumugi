# Content

The middle of the window is the content. It holds tabs, each tab is split into
windows, and each window shows one thing: a session, a session not started
yet, a terminal Tsumugi runs ([terminals](#terminals)), a page of an
machine's browser ([browsing](#browsing)), or a file in the viewer
of its kind ([viewers](#viewers)).

Above it, the header names the machine, workspace and worktree of the
focused window, and counts the sessions waiting on you and
those working. A click on the workspace or the worktree shows the window's
row in the tree, as `tree.reveal_current` does, and one on the sessions
waiting goes to the next of them, as `waiting.next` does
([keys](reference/keys.md#actions)).

The desktop window supplies its Latin interface font offline and uses system
fonts for Japanese. Tabs identify sessions. Pane titles appear in splits,
and bot storage identifiers stay out of navigation. Opening and dismissing
panels never delays input. The system reduced motion preference suppresses
interface animations.

## Tabs

Moving through sessions and terminals in the tree previews unopened work
outside the tab bar. Opening it, entering its console or prompt, or changing
its layout keeps it as a tab. Selecting a tab or ending the previewed work
returns to regular tabs. Opened in a split, it goes beside the tab its preview
covers. Previews have no number and do not survive restart.

The tabs line up above the windows, numbered from 1. Conversations, the tabs
of sessions and sessions not started yet, come first and tools, such as
terminals, diffs, pages and files, after them, set apart by a small gap; a new
tab goes after the one shown without crossing from its group into the other,
and a tab dragged goes where it is dropped. Each tab carries an icon of its
kind, and the one shown is filled. A tab is named after what
its focused window shows, with how many windows it holds when it holds more
than one, and keeps its own
focused window while another tab is shown. Each project shares one layout
across its bots, tasks, repositories, worktrees and resources. Shared
repositories follow the selected project. Outside projects each workspace
has its own layout, as does scratch. The board follows the current group.
Moving the sidebar cursor or clicking a row shows the layout of its group,
even when the row has no running work. An empty group shows no tabs.
Switching groups puts the previous layout away. Hidden sessions, terminals and
Neovims run on, and what ended meanwhile is not among them when they come
back. They are kept while the window runs ([across runs](#across-runs)).

A place is a group of tabs. Next and previous visit places with open tabs
in sidebar order, wrapping across connected machines. Last switches back
to the most recently visited place still available. Switching restores
the tab, focused pane and zoom, leaving unfinished prompts intact.

Closing a tab closes every window in it. The tab shown
is moved a place to either side by keys ([keys](reference/keys.md#actions)),
and any tab is dragged to another place among the tabs.

A switcher over the window lists the tabs by when each was shown last, the one
shown now first, or in their order when this computer's settings say so
([settings](reference/settings.md)); one set in its `settings.toml` counts
until Settings → Window chooses another. Each press of its key moves to the next
tab in the list, and the tab moved to is shown once the modifier keys are let
go; Escape gives the switcher up and leaves the tab shown as it was. Switching
only shows a tab: what it holds, a console, a Neovim or a viewer, keeps running
as it was. A session or draft receives keys in its prompt. Keys also show the next or previous tab that
holds the same kind of thing as the tab shown, and close every file tab at
once.

## Windows

A window is split side by side or one above the other; the new window lies
right of it or below it, opens a fresh draft and takes the prompt focus. Splits
nest. Windows are resized by keys or by dragging the border between them,
moved to a side of their tab, exchanged, rotated and moved to a tab of their
own ([keys](reference/keys.md#actions)).

The tab shown is merged into another, named by its number or as the tab shown
before, or else the tab beside it: every window of it, split as it was, comes
right of the windows there, the window focused in it keeping the focus, and
the tab merged closes. With the mouse, a split window's strip is dragged onto a side
of a window, in its own tab or another, or onto a tab, and that window alone
goes there; while dragging, holding it over a tab shows that tab. A tab
dragged onto a side of a window puts every window of it there; the tab shown,
dragged onto a window of its own, goes to that side of every window of the
tab it would be merged into. Dragged onto another tab, a tab takes its place. Dropped anywhere else, nothing moves.

A session, terminal, bot start screen or draft has one window across all
groups. Opening it again finds that window. Asking for a separate tab or a
split moves it there. Reference material such as files and diffs can be
opened in several places by explicitly asking for a tab or split.
A program is told its window's size when the size changes, not each time the
tree refreshes, so its screen does not flash while nothing about it changes.

A split window can fill its tab temporarily. Toggle zoom from its strip or
with the keyboard to return to the same split sizes. Hidden sessions keep
running. Each tab remembers its zoom until you focus another pane, change
the splits or restart Tsumugi.

In a split, each window has a strip on top that tells what it shows: its state, its name,
its agent's icon, and the worktree it is in; a file's window shows the file's icon
and name, and a `×` at its right end closes the window. The focused window is
marked while the keys are in its console or prompt, and not while they are
in the tree or the details; it is marked again when they come back.
A session's window shows the agent's interface; the focused one shows the
prompt below it as well ([prompt](prompt.md)). A terminal's window takes every
key but the window commands' prefix and `Mod` keys. A viewer's window has no
prompt and takes the `viewer` area's keys; a pull request's or an issue's window
is the exception, which shows the prompt it is written on GitHub with
([tree](tree.md#writing-on-a-pull-request-or-an-issue)), and takes the `github`
area's keys before the `viewer` area's. A check's log
([tree](tree.md#reading-a-checks-log)) is a viewer's window that takes the
`check` area's keys first.

## Reading a conversation

A session can show its conversation in place of its console, with the prompt
still available below it. The button on its tab switches between the two;
switching keeps the session running and the message being written. The view
opens at the latest reply and follows the conversation as the agent records
it, for Claude Code, Codex, Pi, OpenCode, Cursor and Antigravity, unless the user scrolled
back to read earlier messages. What it already shows stays drawn as it is
while new messages come in.

Messages delivered through Antigravity notifications appear in the conversation
even alongside a prompt. Notifications never count as user turns or supply
the first prompt for a conversation title.

The conversation shows the user's words and the assistant's
replies, without injected instructions or the tags an agent wraps pasted text
in. All replies addressed to the user
remain visible, including progress reports. What Claude Code says before a
tool call it records as a summary of its thinking, the words themselves lost;
that summary is not thinking to fold away but the agent's own progress, so it
stays in view between the calls as a dimmed note headed *Progress (summary)*,
and the thinking proper stays folded. A window or phone that is older than the
host shows it folded with the thinking. The thinking and tool calls
between two replies fold into one line that tells what they did, such as the
files read and the commands run, with the lines the edits changed and the
calls that failed; while the latest of them runs, the line tells what it is
doing. Opened, it shows a line for each call, saying what it did to which
file or command, coloured by the kind of work; a call opens to the edit it
made as a diff highlighted in its file's language, the command it ran,
highlighted, and what it returned. Whichever agent made a call and whatever it
names its tools, the same work reads the same: a file edited or written opens to
its diff with the lines it changed counted, a command, a search, a web search
and a sub-agent are told as what they are, and a call that failed shows as
failed. The commands and searches of OpenCode and Pi are among the calls too,
though what they print is not searched for links. An edit or a file written
too long to keep whole opens to the start of its diff, which says it was cut,
and its changed lines are counted from the whole of it. A plan the assistant writes shows as a checklist.
Messages from other sessions and Slack appear in their own cards, with the
sender and the message in view. A sender's session code opens the session
or its summary. Worker reports and scheduled prompts open from a one-line
summary. Choose *Show more* to read the rest of a long message. Older
windows and phones show these cards as notices folded with the calls.
Other background task notices still fold with the calls.
What the user typed while a turn ran, which Claude Code takes in once the
turn reaches a point to, is the user's own message as well. It appears
where it was taken in, in order with the rest.
A question the assistant asks shows as a card of numbered options, which
keeps the answer given once it is answered. Claude Code, Codex, Antigravity and
OpenCode each ask through a question tool of their own, and a question of any
of them shows as the same card, waiting and answered, however long it is, with
the options picked marked and words the user wrote kept, alone or beside the
options picked, on the lines they were written on and with whatever quotation
marks they hold; one the user turned away shows as not answered. Pi has no question tool of its own, and Cursor
records neither what a call returned nor when, so a question it asks stays a
line among its calls. A message can be copied as it was
written, and tells when it was said; a turn that ended tells how long it
worked, when the agent recorded when it began and ended. A
script Codex runs shows as the commands, edits and tools it ran. A Codex
session whose terminal title does not name its conversation, and a Cursor
session, are matched to the one each began in its directory, when that is
unambiguous; an Antigravity session tells Tsumugi its own, and until it does is
matched to the latest conversation Antigravity kept for its directory, in a
folder that is not a Git repository too. Cursor records neither what a call returned nor when anything
was said, so its calls open to what they were given alone.

Reading keys move through the conversation rather than reaching the hidden
console. The keys that write in the prompt from the console write in it from
the conversation too, and what is typed or pasted there is written in the
prompt. While the session waits on a numbered choice, such as a question
or an approval, a number pressed picks that option; anything else in the
agent's interface is answered by switching back to the console.

A [session's code](sessions.md#a-sessions-code) in what is said links to that
session, and a [local issue's number](local-issues.md) to that issue.

Clicking a picture an agent drew in its console opens the file it was made from:
the one named right above it, else the newest of the session's images that looks
the same. When neither is found it opens as the agent drew it.

On desktop and phone, open a thumbnail to enlarge a picture. When a file is
replaced, every message that names it shows the new picture in the thumbnail
and when enlarged. Thumbnails
stay still. A play mark identifies animated GIF and WebP pictures that
play when opened. Your messages
show managed attachments. Agent replies show each available local image
linked or embedded in Markdown once per message. Relative paths start in the
session directory. Missing images leave the words in place. The pictures the
agent looked at while it worked, such as an image file it read or a screenshot
a tool returned, show in a row under the line that tells the work, folded or
not. They come from what the calls returned, as Claude Code, Codex, Antigravity,
OpenCode and Pi record it. Where a record holds no picture, as Cursor's never
does, an image file the agent read is shown from its place.

The host can discard old cached conversation images. Images embedded in the
transcript are restored when the conversation is reopened.

### Tests

- `only_managed_user_images_become_previews`
- `assistant_markdown_previews_local_images_once`
- `conversation_thumbnails_replace_broken_local_images`
- `a_picture_with_no_file_named_above_it_opens_the_image_that_looks_the_same`
- `a_picture_made_smaller_finds_the_copy_of_its_original`, whatever filter made it smaller
- `the_images_a_call_returned_are_kept_by_its_message`
- `a_picture_a_call_returned_belongs_to_the_call`, for Codex, Antigravity, OpenCode and Pi
- `an_image_a_call_looked_at_is_shown_once`
- `the_pictures_work_looked_at_show_under_its_line_while_it_is_folded`
- Open conversations keep their pictures during cache cleanup.
- Cleanup removes expired images and then the oldest excess images.
- `a_long_input_is_cut_in_each_of_its_strings_and_stays_json`
- `a_long_edit_is_counted_whole_and_opens_to_a_diff_that_says_it_was_cut`
- `a_long_claude_edit_and_write_keep_their_diff_and_exact_counts`
- `a_long_antigravity_write_file_keeps_its_diff_and_exact_counts`
- `a_long_opencode_and_pi_edit_keep_their_diff_and_exact_counts`
- `a_long_patch_is_counted_whole`
- `a_question_longer_than_a_tool_s_cut_is_kept_whole_with_its_answer`
- `a_running_session_s_code_links_in_plain_words_and_in_inline_code`
- `an_ended_session_s_code_links_only_alone_in_inline_code_and_is_marked`
- `codes_in_blocks_links_addresses_and_paths_are_left_as_they_are`
- `a_code_is_matched_across_the_formatting_around_it_but_never_split_by_it`

## Answering a session's question

While the work host tells the question a session waits on, the window shows a
card for it above that session's prompt, in the console and in the
conversation alike: each question's header and text, its options with what
each is about, drawn as one to choose where the question takes one and as
boxes to tick where it takes several, and a field for words of one's own where
the question takes them. The same question the phone answers
([android](android.md#sessions)) is answered here, so a connector's approval,
which the agent does not draw a dialog for, is answered here too. A session
shown in a console has its question and permission request read and sent for
the card; only a conversation has its transcript sent.

The number keys pick for the first question not yet answered, Enter answers,
and Escape gives the keys back to the window; the card has the keys as it
appears, unless the prompt has them, when it waits to be clicked so digits
typed there stay the prompt's. **Answer** is offered once every question has an
answer, and sends it once for the wait it was made for. **Leave it** folds the
card to a bar, and the question is left to the session's own screen. A refusal
from the work host, such as a question answered elsewhere first, is shown on
the card. The card goes when the host no longer tells the question, and a new
question starts with nothing chosen.

The card answers the questions of Claude Code, Codex and Antigravity. An
Antigravity question, one or several, each taking one option or several, is
answered from the card the same way, with words of one's own written under
the dialog's last row; the work host presses nothing until its terminal shows
the first question drawn as the agent asked it and untouched.
OpenCode's question is drawn in the conversation but not answered from the
card, since its keys have not been checked against a running OpenCode, and
Pi and Cursor have no question tool to answer; each is answered in the
session's own screen.

## Opening

Nothing opened takes the place of what a window shows, but for a document
switched between its viewer and its Neovim ([viewers](#viewers)). Opening
something moves the focus to a window of any tab of its group already showing it; when no
window shows it, it opens in a new tab after the one shown. Going to the next
or previous session or workspace opens it so too.

From the tree, the key says how a row opens and the row says what: opened,
in a new window split below or beside the focused one, or in a new
tab though a window shows it already ([keys](reference/keys.md#actions)). A
row clicked is opened, but for one with rows under it, which a click folds or
unfolds: a worktree too, which a key opens once it is unfolded. A file opened from the tree opens by its kind, in a
viewer or in Neovim ([viewers](#viewers)).

## Choosing a model and effort

Wherever a session, a worker, a leader, a bot or an attempt is given a model
(a draft and the empty window, a bot, a new task, a local issue and its
attempts, and the Presets, Suggestions and Agents pages of the
settings), the model is chosen in a field that filters as it is typed. It
matches the model's id, name and description, lists the models its profile's
provider reports, and offers Default first, which leaves the choice to the
agent. The arrow keys move through the list, Enter chooses and Escape closes
it. Until the provider has answered, or for a model it does not list, the text
typed is used as it is, and a model already chosen that the list lacks stays
chosen. Changing the profile lists that profile's models.

Beside it, a reasoning effort is chosen from the efforts the chosen model
takes, with Default, which leaves the choice to the profile, first. An agent
with no effort option of its own, such as OpenCode, Cursor or a command agent,
shows none. An Antigravity model whose ID fixes the effort also hides the
picker. Changing the model clears an effort it does not take.

## Closing

Closing a window or a tab only hides what it shows: sessions and terminals run
on, and the tree still reaches them. A viewer ends with the last window
showing it. A Neovim started on a file is asked to quit, as `:qa` would
quit it, once no window of the instance shows it any longer; closing Tsumugi's window
itself leaves it running. One holding an unsaved change refuses and runs on,
and opening the file's row shows it again. A Neovim a window switched to its
document's viewer counts as shown while that window shows the viewer. A session not started yet that no window shows any longer is
given up.

A terminal that ends or a session that ends closes every window that shows
it. One the window has just started stays shown until it ends, even when the
work host has not listed it yet. When that leaves nothing open, the next session or terminal of
its worktree is shown.

## Across runs

The content as it was when the window closed comes back when a window with the
same number opens ([windows](sessions.md#windows)). Every group comes back,
including those put away, with its splits, sizes, focused windows and selected tab.
Tabs saved together without groups or under the wrong project return to the
group of their focused window. The active tab determines which group shows.
Shared repositories keep their saved project while it still owns them.
What cannot come back is left out, the layout closing around it as it does
when what a window shows ends: a session or terminal no longer listed, a
viewer, a session not started yet. With nothing left, the content opens
empty, and something opened before the sessions are first listed takes the
kept content's place.

## Browsing

Open Browser in the application menu or a row's start menu opens a new page
of that machine's browser, listed under the Browser heading of what it was
opened from: a worktree or a task's folder, beside the sessions and terminals
there, a bot, for its Home Chat or its row, or a project, for its row and
headings ([the tree](tree.md)). A page opened from none of these hangs under
the scratch folder, never under a worktree it has nothing to do with. A page is shown, closed and told apart from the others
as any row there is, and is named after the site it shows. Its address field
opens web pages and local development servers; the toolbar goes back, forward
and reloads, and a Shift-click or right-click on reload does it past the cache,
to see changed assets, and opens the page in the system's browser. Links requesting a new window open in the same page.
Where Chromium draws the pages ([Linux](linux.md#browser-pages)), a window a
page opens at a size of its own, or empty to fill it, as a sign-in with another
service does, opens as a window over Tsumugi's that shows the site it is at,
hands its result back to the page and closes with it.

Find in the page opens a bar under the toolbar that searches the page's text,
without regard to case, and says how many matches there are and which is
shown. Enter shows the next match, Shift+Enter the previous, and Escape closes
the bar and lets go of the match. Reopen the closed page opens again the page
closed last in the worktree the keys are in, at the address it was closed at;
it says so when there is none. A page closed before it showed anything is not
kept, and closed pages are not kept across application runs. With the keys in
the page, Ctrl+F (Cmd+F) searches it and Ctrl+Shift+T (Cmd+Shift+T) reopens,
as in a browser.

A page can be shown at the size of a phone, a tablet or a laptop, chosen in
its toolbar: the page is drawn at that size, in the middle of the room it
has, or at the room's size where that is smaller, and sees it as its window's
size and in its media queries. Only the size is emulated, not the device's
pixel density, touch or user agent. Each page keeps its size while it is
open.

The web links of a conversation, a pull request or issue and a Markdown
document open in the system's browser, or in a new page of Tsumugi's browser
under the worktree the keys are in when the settings say so; when a page of
that worktree is already at the same address, it is shown instead of a second
one, unless a new tab or window is asked for. Pressing a link
with Shift and Ctrl (Shift and Cmd on macOS) sends that one link the other
way; the setting that lets it open Tsumugi's browser from the system's is off
until it is chosen ([settings](settings.md)). Only web addresses are opened
from a link.

A page is in the Default profile until the user moves it to another from its
toolbar, or makes a new one by name; moving a page loads it again at its address
in the profile's website data, so cookies and local storage never mix between
profiles. A page an agent opens is in the profile of the page it works on, and
a link opens in, or shows, a page of the Default profile. Profiles are not
removed.

A file a page downloads is kept in this computer's downloads folder, never over
a file already there. A shelf under the toolbar lists the downloads, running and
ended, of the pages that share website data; a finished one can be opened or
shown in its folder, and a row that is no longer running can be dismissed. The
shelf does not follow a download's progress and cannot cancel it.

Switching tabs or worktrees keeps the page and its unfinished input, and the
tree keeps listing a worktree's pages while another is shown. A page that is
not shown and goes unviewed for hours frees its memory, unless the settings
turn that off or change the hours ([settings](reference/settings.md)). It
stays listed, marked as freed, and loads again at its address and scroll
position when it is shown, with the address that was being typed into its bar
as it was. A page an agent is using, or one with unsent input or notes, is not
freed, and freeing one page never frees another worktree's. Closing a page
ends it; pages are not restored across application runs.

When a worktree is deleted, or a task's folder goes once the task is over, the
pages opened there close, shown or not, and the status line says so. They close
only once the work host confirms that the directory is gone: a worktree where
nothing runs any longer keeps its pages, and so does one whose machine is
disconnected, reconnecting or cannot list its sessions. A bot's pages stay when
its Home Chat is switched for a new one, and go only with the bot.

Website data belongs to the machine and to the profile a page is in, shared by
the pages of that pair, and stays separate from every other pair's. On macOS
before 14, website data is temporary.

The page takes its own keys. Ctrl+Shift+Escape gives the keys back to the
workspace. When there is room, the toolbar shows this shortcut only while
its page has keyboard focus. On Linux, a page that had the keys when the user
left the window has them again when the user is back. Browsing runs on the
computer displaying Tsumugi, including for a work machine:
localhost reaches this computer, not its work host.
A development server the work machine runs is listed in the details panel's
ports ([details](details.md#components)). In a page of a work machine,
an address on `localhost`, `127.0.0.1` or `[::1]` with a port reaches that
port of the work machine through a forward, however the page is opened, and
the address field shows the address as the work machine writes it; links
inside the page are not rewritten. Such a page shows the work machine it goes
through in its toolbar. While the work machine is not connected the page is
covered by a notice that it cannot be reached, with a retry; the address field
keeps what it showed and what was typed into it. When the connection returns,
or on a retry, the page loads again through a forward made anew.

Annotate lets the user select page elements, one after another until they
turn it off or press Escape. Selecting an element shows a card by it, over a
still of the page, to write what should change or ask about it; the user
adds the note or cancels it. Each selected element is numbered on the page,
and the same number marks its note in the list under the page, where a note
can be edited, deleted or all of them cleared. Grab selects one element and
adds it to the prompt as it is, without a note. Draw shows a still of the
page to draw on with a pen, a highlighter, arrows, boxes, ellipses and text,
and adds the drawing to the prompt as an image.

A note keeps the page address, the element and the text it holds, its size and
source location when the page exposes one, and an image of the visible part of
the element; the element's HTML and computed styles are added when the user
asks for page details. When an image cannot be captured, the note says so;
images are available on Linux and macOS.

Feedback is added to the prompt of a session of the page's machine, or
copied as text; the sessions of the worktree the page hangs under come first
and the first of them is chosen until the user chooses another. Its existing
text and attachments are preserved. The user reviews the prompt and sends it
as usual. Notes stay with the page when switching tabs until they are added to
a prompt or removed; closing the page ends its unsent notes.

### An agent's browser

A session's agent can drive the pages of its own worktree's browser, the ones
the user watches, through the `tsumugi` MCP server's browser tools and
`tsumugi browser` ([sessions](opening-sessions.md#what-a-session-can-do)). It
opens an address, reads the page as a tree whose controls carry references,
clicks and fills by those references, waits for an element, text, address or
load state, takes a screenshot of the visible part or of the whole page, exports
it as a PDF, and lists the worktree's pages and chooses the one its commands act
on. It reads the latest of what the page wrote to its console and which
requests it made, since the page loaded or capture last started, and shows the
page at the size of one of the browser's device sizes, as the user's size menu
does. The pictures and the PDF work on a page the user is not looking at. A wait
takes no script of the agent's own. A page an agent opens is an ordinary page,
listed, shown and closed like any other, and opens behind the tab shown. The
user can use a page while an agent does.

An agent reaches the pages of the worktree its session works in, on its own
machine, and no other: it cannot name another worktree's page or another
session's, and a session working outside every worktree has none to reach.
Password fields are never read to an agent. The page's scripts cannot reach the
workspace or the agent's tools; what a page shows an agent, its text and what it
wrote to its console, is the web's content. The console and the requests are
kept without bodies or headers, and only the latest entries are given. On Linux
the engine that draws the page decides how much they take in
([browser pages](linux.md#browser-pages)).

The pages render on the computer displaying Tsumugi, so a command needs a
window of Tsumugi open for the machine: with none open, or when it closes
before it answers, the command fails saying so. An address is held to the
rules of the address field, a loopback one of a work machine reaching
the work machine through a forward.

## Terminals

A terminal runs a shell, Neovim or any other program, apart from agent
conversations, and is listed beside the sessions of the worktree it runs in
([the tree](tree.md)). A shell is the account's login shell unless configured
otherwise; Neovim reads the user's own configuration. A command terminal runs
its program through the shell, as an interactive login shell would run it,
with the environment a shell gets, and is listed among the shells under the
name of its program unless given another. A command terminal outlives its
program: its screen stays, saying the status the program ended with, until the
terminal is stopped; a shell or Neovim terminal ends with its program. The
Neovims of the prompt and the console's reader are part of the window, not
terminals.

Open a shell to the right of a window or below it from the keyboard or
the context menu of its tab or window bar. The split leaves zoom and
takes keyboard focus. If the window closes during startup, the shell
opens in its own tab.

On this computer, a split shell and a shell opened in a new tab from a
terminal follow its reported current directory while it exists. A split
from a file can start in the file's directory. Opening a shell from the
tree still uses the selected worktree.

When a command finishes successfully, its tabs and splits close automatically.
Settings lets each machine keep those windows open instead. Its output
remains available by opening the terminal from the tree. A failed command
keeps its windows open.

Closing a terminal's windows hides it and leaves its program running, save a
Neovim started on a file ([closing](#closing)); its row in the tree opens it
again, and closing the window leaves it running too. Stop
Terminal (`terminal.stop`) ends the selected or shown terminal, as its program
quitting does; on a terminal's row in the tree, ending a session
(`session.stop`) ends that terminal the same way.

Ending one idle shell or an exited command skips confirmation. A shell
with background jobs counts as busy. If the host cannot tell, the window
asks first. Before ending a shell without confirmation, the host checks
again and leaves it running if it can no longer verify that it is idle.

A terminal has an identity apart from its name and its directory. It is not an
agent session: it neither starts sessions nor sends or receives messages
between them.

### The floating terminal

The floating terminal is a panel of shells over the window that belongs to no
worktree: it is not listed in the tree, and what the content shows does not
change it. `floating.toggle` opens it with the keys; pressed with it open
but without the keys, it gives it them; pressed with the keys, it closes
it. Closing only hides the panel: its shells keep running, their output
and the programs in them untouched, and opening it again shows them as they
were, whichever worktree, session or machine was shown meanwhile and
after the window restarts. Bringing back an interrupted floating shell
returns it to the panel.

The panel has a tab for each shell. `floating.new` opens another,
`floating.close_tab` ends the one shown and closes the panel with the last,
and `floating.next` and `floating.prev` step through the tabs. Each
machine has shells of its own, started on it; the panel
shows those of the machine the window shows. A shell starts in the
folder `floating_terminal.directory` names in that machine's settings, its
home folder unless one is chosen ([settings](reference/settings.md)).
With `floating_terminal.follow_cwd` enabled on that machine, new floating
shells start in the active pane’s folder when it is on the same machine
and still exists. Otherwise they use the configured folder.

Drag free space in the header to move the panel and its edges or corners
to resize it. Each window remembers the size and the distance from its
right and bottom edges. A smaller window fits the panel temporarily.
Double-click free header space to return to the default size and position.

`floating.move` moves the focused shell into the panel, or the shell with
the keys in the panel into the current group of tabs. The shell keeps
running and takes the keys with it. Other windows on the same machine
see the change in their panels without opening a new tab.

The panel moves the keys only when asked to: by its key, or by a click on it.
A shell starting, a shell's output, closing the panel and a click elsewhere
leave the keys where the user put them, and give them up to the prompt or
the area clicked. While the panel has them, every key and every text typed
goes to its shell but the keys bound in `floating` and `global`; running any
other action of the window takes the keys to where it acts
([keys](keys.md#areas)).

### From the command line

These commands are run by the instance's work host, started when none runs,
and work without a window:

```sh
tsumugi terminal start --program shell --dir /src/api --json
tsumugi terminal start --program neovim --dir /src/api --json
tsumugi terminal start --program command --dir /src/api --json -- claude --debug
tsumugi terminal list --json
tsumugi terminal input --terminal <resource-id> --text "hello" --keys Tab Enter --json
tsumugi terminal screen --terminal <resource-id> --json
tsumugi terminal wait --terminal <resource-id> --text "ready" --timeout 60 --new --json
tsumugi terminal stop --terminal <resource-id> --json
```

`start` accepts an optional `--name`. Without `--json` it prints the new
resource ID. `list` prints resource IDs and names separated by a tab, one per
line; `screen` prints the visible screen without trailing empty rows. A
resource is addressed by ID, not by a name or the caller's directory.
`start` creates a terminal in the given directory, or the caller's current
directory when omitted. A command terminal takes its program and arguments
after `--`, and only it does.

`start --split right|down` places the new terminal beside a terminal or
agent session named by `--beside ID`. By default it splits the calling
agent's pane or, outside an agent, the selected pane. If placement fails
after startup the terminal survives, with a warning and `placed: false`
in JSON.

In an open window, `show --terminal ID` reveals or opens a terminal,
including a floating shell. Only `show --focus` asks for the keys, and
agents cannot ask for them. While writing in the prompt the tab stays put.
A new tab opens behind a pane receiving keys. Zoom cannot hide that pane.
Broadcast turns off if the set of recipients changes.
For a docked pane, `zoom --terminal ID on|off` sets its zoom and
`layout --terminal ID tall|fat|grid|equal` arranges its tab around it
or gives the splits equal shares.

`rename --terminal ID` takes `--name NAME` or `--clear` to restore automatic
naming. Shells can move with `float --terminal ID` and `dock --terminal ID`.
Docking returns the shell to the tree without opening a tab.
`start --floating` starts a shell without opening a tab and uses
`floating_terminal.directory` unless given `--dir`.

`list --json` includes the program's title. Each `--match KEY:VALUE` narrows
the list. A name or title contains the given text, a program or state
(`running` or `exited`) matches exactly, and `dir` includes descendants.
The directory is where the terminal started, even after a change of directory.

`screen --scrollback` includes retained history. `--last-output` selects
only the last command's output and exits with status 1 if the shell supplies
no OSC 133 marks. `--ansi` preserves colours and styling. Oversized replies
keep the newest lines and indicate truncation in text or with `truncated`
in JSON.

An ordinary `start` opens a terminal in the window without moving keyboard focus.
While the user is looking at the session that started it, its tab is shown,
unless the input area has focus; otherwise it opens behind the shown tab.
`start --background` keeps it to the tree.

`input` sends what it is given to the terminal's program, in the order given,
and returns once the terminal has taken it. `--text` is typed as it is, so a
newline in it is Enter; `--paste` is pasted, bracketed when the program asks
for it; `--keys` presses each key it names, written as the keys file writes a
key ([keys](keys.md#keys)): `Tab`, `Shift+Tab`, `Ctrl+g`, `Escape`,
`Enter`. A key reaches the program as it would from the window, in the
keyboard protocol the program asked for. A key that never reaches a program,
such as one held with Command, is refused, and nothing is sent. `screen`
reads the screen as it is and does not wait.

`wait` waits for a line of the terminal's output that holds `--text` as it
is written, or that matches `--regex`, and prints that line. It looks at the
screen and the lines scrolled off it, as text without colours, and counts
the lines already there, so it returns at once when the line was written
before it was called. With `--new` it counts only lines written or changed
after it was called; a line written between an earlier command and the call
is then missed. It waits 60 seconds unless `--timeout` gives the seconds;
when none matches in that time it exits with status 1 and says how the screen
ends, and when the terminal ends first it exits with status 1. Stopping the
command ends the wait.

A JSON resource contains `resource_id` (UUID), `name`, `cwd`, `program`
(`shell`, `neovim` or `command`), and for a command terminal `command`, its
program and arguments. `list --json` returns an array of these resources.
A command terminal whose program has ended adds `exit`, the status it ended
with: its exit code, or 128 and the number of the signal that ended it.
`screen --json` returns `resource_id`, `lines` and `exit`, null while the
program runs; `wait --json` returns `resource_id` and `line`; `input --json`
returns `resource_id` and `sent`; `stop --json` returns `resource_id` and
`stopped`. A split start adds the boolean `placed`. The window commands
`show`, `zoom` and `layout` return `resource_id` in JSON or the ID alone.
Without `--json`, `input` and `stop` print the resource ID.

Invalid arguments exit with status 2. A missing resource, a failed launch or
an unreachable host exits with status 1.

## Viewers

A file that is read rather than edited is shown by a viewer of its kind,
drawn by the window itself: images, movies, HTML pages, Markdown documents and
PDFs. Every other file, including one of a kind Tsumugi does not know, opens in
Neovim. A pull request or an issue on GitHub has a tab of its own, drawn
as its conversation is on GitHub ([the tree](tree.md)), which takes the
viewer's keys.

A file is opened from the tree as any row is: in its viewer, or in a Neovim started on it in its worktree, which the file's row stands
for in the tree. The keys stay where they are until that Neovim shows, and then go to it. A file already open in a Neovim started on it opens that Neovim
again, a Markdown document included. A viewer ends with the windows showing it; it keeps its zoom, page and
playback while the focus moves between windows. A viewer reads the files of
this computer alone ([remote execution](remote-execution.md)).

A file's kind is decided by its extension alone, whatever its case. The common
image formats open in the image viewer, the common movie formats in the movie
viewer, `.html` and `.htm` in the HTML viewer, `.md` and `.markdown` in the
Markdown viewer, and `.pdf` in the PDF viewer.

- **Image** draws the picture whole within the window, and zooms in and out
  from there; zooming back to the fit shows it whole again.
- **Movie** plays and pauses the movie and moves back and forward a few
  seconds at a time. The time played and the movie's length are shown.
  If the built-in browser is missing or cannot play the file, the viewer
  offers to open it externally.
- **HTML** draws the page as a browser would, scripts included. It shows a
  file, never an address. Local and remote pages run apart from browser
  sign-ins. The source is available alongside the preview and on its own
  when the built-in browser is unavailable.
- **Markdown** draws the document as [Arto](https://github.com/arto-app/Arto)
  draws it: diagrams, formulas, the colours of code and GitHub's alerts
  included, in the colours of the theme in force: its ground, text and lines
  are the window's, and its links, alerts and code take the theme's own
  colours. It draws the document
  again whenever its file changes, at the place it was read; a document
  removed stays as it was last drawn and says it is gone. A link to another
  file opens that file as its row in the tree would, and a link within the
  document scrolls to its place. It zooms like an image.
- **PDF** shows one page at a time, turned by keys, and zooms like an image.
  The page shown and the page count are shown.

In every viewer the content scrolls by lines, by half the window, and to its
top and bottom, and the file's path can be copied.

A Markdown document's window switches to a Neovim on the document, and back,
in place ([actions](reference/keys.md#actions)). The Neovim switched to is the
one the window switched away from, or else any Neovim on the document, or else
one started for it in its worktree, which takes the keys. The Neovim switched
away from runs on, hidden, while the window shows the document, so switching
back finds it as it was; the document is drawn again from what it saved. A
document read in a window comes back at its zoom and its place when the window
switches back to it.

A viewer only reads its file, and reads nothing else, with two exceptions: an
HTML page also reads the files under its own directory, which it links to by
relative paths, and a Markdown document reads the images it shows from under
its worktree, or its own folder outside one. Neither reaches the window it is
drawn in, nor Tsumugi. Images a Markdown document takes from an address load
from there.

A viewer's keys are actions of the `viewer` area, bound in the keys file like
any other ([actions](reference/keys.md#actions)). They reach the viewer of the
focused window alone. Keys pressed while an HTML page or a Markdown document
has the focus reach the viewer as well, except those typed into the page's
own fields.

## Images in the console

Programs in a session or a terminal can show images with the
[kitty graphics protocol](https://sw.kovidgoyal.net/kitty/graphics-protocol/),
so tools that draw plots or previews in a terminal draw them in Tsumugi too.
Claude Code draws its own pictures, such as diagrams a mod renders, in the
sessions Tsumugi starts: they are told the console draws images, which Claude
Code otherwise believes only of kitty and Ghostty.

The protocol is understood as felis understands it, which follows kitty:
images sent in the escape sequence, in a file or in shared memory, at once or
in chunks, as PNG or raw pixels, compressed or not; put as they are sent or
later by id or number, whole or a part of them; put by placeholder
characters; moved with the lines they are on and taken away as kitty takes
them away. A program asking whether images work is answered.

In the live console, pictures follow the layers the program requests. Text
can appear over a picture, and an animation follows the frames the program
selects. In the reader, pictures appear over the text.

Images drawn in a session's console appear in the details panel and stay listed after the console lets them go
([details](details.md)). A click on an image in a session's console looks at
it in the lightbox, as a click on it in Resources does, and does not reach the
program. When the text above a preview identifies an image file known to the
session, the lightbox opens the original at full resolution. Otherwise it
shows the image the program drew.

Opened in a split or a new tab from Resources, one is shown in the
image viewer like an image file, in a window of the content; its tab is not
kept for the next run.

The **lightbox** shows one image at a time over the window, the images of
the session's Resources before and after it a step away, going round at
either end; an image not among them is shown alone. The image is drawn whole,
and is zoomed and moved about by keys, the mouse's wheel and dragging; going
to another image draws it whole again. While the lightbox is open it takes
every key, by the actions of the `lightbox` area
([actions](reference/keys.md#actions)), and nothing behind it acts. It closes
by its key, its close button or a click outside it.

## Tests

- the variable interface face is served locally
- bot folders have readable labels
- desktop motion respects reduced motion
- reopening an overlay cancels its exit without removing its replacement
- both palettes use hairlines

- a model is found by any part of its id, name or description, in any order of
  the words typed
- the model list always offers Default first, and offers text it does not list
  as typed
- the arrow keys stay inside the model list
- an effort is offered only from the efforts of the profile's model, and
  an agent without any offers none
- changing the model clears an effort it does not take and keeps one it takes
- the card shows while the host tells a question and goes when it clears it
- a session shown in a console is sent its question but not its transcript
- a question that takes one answer keeps the last option picked
- a question that takes several ticks and unticks in number order
- own words displace the option of a question that takes one answer
- own words go beside the options of a question that takes several
- words a question does not allow are left out
- the replies are refused until every question has an answer
- a number the question has no option under picks nothing
- a draft for other questions than the ones read sends nothing
- the number keys pick for the first question left unanswered
- the question tools of Claude Code, Codex, Antigravity and OpenCode read as the same questions, and what each returned is read back to the question it answered
- a question of any length is kept whole, in the call and in what it returned
- an answered question marks the options picked and keeps the words written beside them, whatever commas, quotation marks and line breaks the options and the words hold
- an answer is read back to its question whatever quotation marks the question and the answer hold
- an Antigravity question is offered once its dialog is open, and answered by the number of each option picked, with a question that takes several options ticked by number and moved on, and words of one's own written under the number after the options
- an Antigravity question is not answered while its terminal shows another question, a partly ticked one, or a field already opened
- a question of OpenCode, Pi or Cursor is not answered from the card
- a question that came back with no answer, or was turned away or skipped, shows as not answered
- the calls of Pi and Cursor are never drawn as a question
- the edits and file writes of Claude Code, Codex, Antigravity, OpenCode, Pi and Cursor each open to a diff with its lines counted
- Antigravity shows each incoming message in order and keeps notification tags typed inside a prompt as text
- an Antigravity edit of several places opens as one diff, and a file it writes as lines added
- the web searches and sub-agents of Antigravity and Codex are told as a web search and an agent, and Antigravity's MCP calls by the tool they called
- the commands, searches and listings of OpenCode and Pi show among their calls
- what a command or a search of OpenCode or Pi printed, and what it was given, is not searched for links
- a call OpenCode or Pi recorded as failed shows as failed
- a summary Claude Code wrote before a call is told from thinking by the label its signature carries, and thinking, even with words, stays folded
- a summary of progress stands between the runs of work, and splits a run that it falls in
- a host that does not mark a summary shows it folded with the thinking, as before
- a file opened from its row leaves the keys in the tree until its Neovim shows
- a terminal just started stays shown though a listing leaves it out, and closes once it ends or a later listing drops it
- a listing read while a terminal opens or closes neither drops the one nor brings back the other
- project folders and shared repositories follow the selected project
- parked layouts survive a round trip and old layouts still load
- worktrees share workspace tabs and follow the focused directory
- project headings, idle bots and worktrees switch layouts without opening tabs
- legacy and mixed layouts separate by project on restore
- previews stay outside numbered and saved tabs until promoted
- a previewed row splits the tab its preview covers
- live tabs move between splits and tabs and references may repeat
- replacing and restoring live tabs removes duplicates across groups
- window splits start a new draft in either direction
- a page opened from a bot, its Home Chat or its start screen hangs under the bot
- a page opened from a project's row hangs under the project, not under another worktree
- a page opened from nothing listed hangs under the scratch folder
- the pages of a deleted worktree close in the layout shown and in those put away
- a page whose worktree leaves the listing stays until the host says the directory is gone
- a page stays while its host is silent, fails to list or has listed nothing yet
- a page of a directory never seen is not closed for its absence
- a bot's page stays when its Home Chat is switched
- a directory is taken as gone only when the host reads the folder that held it
