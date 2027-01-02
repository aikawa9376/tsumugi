# The egui desktop window

`tsumugi` opens the desktop window or brings it to the front. Use
`--new-window` to open another. Unsent prompts and their images are saved
on the window's work host within two seconds and on close.

The focused console accepts keys, selection and scrollback through its
host. Confirming Japanese composition consumes the confirming Enter. A quiet
window schedules no continuous redraw.
Cursor jumps leave a brief trail in the focused console and embedded Neovim,
including the prompt. Ordinary single-cell typing stays sharp. Turn off
Cursor trail in Console settings to disable it everywhere.

Focus jumps between panels, splits, floating terminals and the prompt leave a
brief trail. Clicking directly in the destination moves focus immediately.
Turn off Focus jump trail in Window settings to disable this effect.

List highlights and active tab underlines glide to a new selection. They
follow scrolling immediately, as do hover highlights when the pointer moves.
Turn off Smooth selection highlights in Window settings for instant changes.
Embedded Neovim and the console reader preserve underline shapes and colours,
including diagnostic undercurls and coloured underlines in scrollback.
Working marks in the sidebar and tabs breathe with a faint ripple. They stay
still when the window loses focus. Hidden marks never keep the window redrawing.

In the live console, double-click a word or triple-click a logical line to
copy it. Soft wraps disappear from the copy. Alt-drag selects a rectangle,
Shift-click extends the selection and dragging past the top or bottom
scrolls through history. Hold Shift to select even when the program takes the mouse. Programs can request button, movement and
focus reports and change the pointer over the console.
Movement is reported on entering a cell, including when a program asks
for pixel coordinates (`?1016`). Motion within a cell is not reported.
Motion without a button held is not reported.
Button and wheel events still carry the current pixel position.

In a live console, use hints to open, copy or paste a visible link, file
location or commit hash, even across soft wraps. Type the label to choose
without sending those keys to the program. Escape, a click, the wheel, a
wrong key or loss of focus cancels hints. A label goes away with its text,
and with the last one the hints end: output elsewhere does not disturb them.
Opening a hash copies it. Local files open at the indicated line where
supported. Remote paths are available for copying and pasting only.

`Ctrl+q /` searches a live console without leaving it, and so does `Mod+f`
(Ctrl+Shift+F, or Cmd+F on macOS) while the console, its prompt or the floating
terminal has the keys; elsewhere that key filters the sidebar. It covers the
screen and everything scrolled off, as plain text or as a regular expression,
with or without regard to case. A bar at the pane's top right takes the keys,
the input method and pastes, and none of them reaches the program. The matches
in view are marked, the newest one is shown first, and Enter goes on to older
ones, Shift+Enter back to newer ones. Alt+C minds case and Alt+R reads the text
as a regular expression. A pattern that cannot be read is said so in the bar and
harms nothing else. Escape closes the bar and leaves the view where it is. A
click into the console keeps the marks and gives the keys back to the program.
The first ten thousand matches are kept, counted from the newest; the bar says
when there are more. New output is searched as it comes. A program on the
alternate screen has no scrollback to search, and an embedded Neovim searches
itself. Searching ends the console's reading and hints, and either of them ends
the search.

Hold Ctrl or Command to preview a link or local file and click to open it.
Add Shift when the program takes the mouse.

Navigate the tree, waiting sessions and Agents with Vim keys or the pointer.
Filter the sidebar, rename sessions and arrange tabs across panes. Ending a
session requires confirmation. Unavailable viewers identify the selected tab.
Read a session’s conversation across screen boundaries, copy selections and
send prompts or answer questions there.
A marked conversation summary starts folded into one line with its time
and any recorded token counts. Open it to read the full summary.

Double-click a split tab or use its menu to give the whole tab a name.
Clear it to follow the focused pane again. A tab keeps its name across
restarts and while it has just one pane, showing the pane name until it
splits again. A pane moved into a new tab starts without a tab name.

Arrange a split tab from its context menu or the command palette. Tall puts
the focused pane on the left, Fat puts it on top and Grid starts with it
at the top left. The other panes keep their order. Borders remain draggable.

Jump to a pane by typing its label, even across different kinds of panes.
The labels reveal all panes in a zoomed tab. A jump leaves them visible.
Escape, an unmatched key, a click, scrolling or leaving the window cancels
the choice and restores the previous zoom.

A key goes to the pane that has the focus and to nothing else: `Ctrl+q h`
leads to the tree from any of them.

Web pages open in tabs, drawn by Chromium off screen and shown as pictures;
the rest of the window holds no web view. A page takes the keys, the input
method, the clipboard with its pictures, file choosers, dialogs, downloads and
the windows it opens until `Ctrl+Shift+Escape`. A page whose window shows
another tab is let go.

Agents can control pages in the browser. Pages support annotation,
screen capture and drawing. The card of a
picked element lies over the live page, which takes no pointer meanwhile.

What a session, an agent or a timer asks goes on while the window is out of
sight, though nothing is drawn then: `App::logic` and `Part::work` carry it.

Local CSV files open as tables and Jupyter notebooks show their cells and
outputs. Both offer a source view.

Code in files, diffs, Markdown and conversations is coloured alike, in the theme's
colours. Where the Neovim on this computer has a Tree-sitter parser and
highlight query for the language, these tell the words apart; otherwise a
simpler highlighter colours the languages it knows, and nothing is reported.
Code of another language inside it, as a script in a page, a fenced block in
Markdown or the code in a macro, is coloured by that language's parser where
Neovim's injection query for the outer one says so, up to three languages deep.
What has no parser, or is not read in time, keeps the colours around it.
Neovim is not started for this and its files are only read. Restart the window
to take up a parser installed or updated meanwhile. Text, CSV and log files,
files whose name tells no language, and very large files or lines stay plain.
Turn off Syntax highlighting in Window settings to leave all code plain; a diff
block keeps the colours of its added and removed lines.

Markdown uses the window palette throughout. Code blocks offer a copy button.
Only Markdown files show leading YAML properties as a card.

A Mermaid block or a formula, in a conversation or a Markdown file, is drawn by
one hidden Chromium page without network, which closes after a minute without
use. Until its picture is there, and where it cannot be made, the source shows;
a copied selection holds the source. Two shell variables or prices on a line
are no formula.

A diff shows its lines with their numbers and each comment under the line it
ends at; one whose lines are gone is listed after the last. A comment is
written in a box at its line. Lines wider than the tab scroll across together,
or break where the row is full while `Wrap` is on. The details panel names each row with an icon in
the colour of its kind and tells the rest at the right.

What a session asks shows as a card over the console or the conversation,
above the prompt. Over the console it gets the keys only once it is pressed:
until then they are the program's.

On Linux a notification goes to the desktop's daemon over the session bus;
without a daemon none is shown.

Local Issues, New Task and the environment's schedules are sheets. The list finds issues by words or `#number`, narrows them
by state and shows hidden ones on request. `j` and `k` move, `Enter` opens the
issue under the cursor, `Space` and `*` select, and `F2` opens the selection menu
at Actions in either list, or at the cursor row if Actions is out of view.
From a field, `F2` gives the keys back to the list. Choose priority in place
or go back. Confirmation reflects changes since the menu opened. The
confirmation and result controls stay visible as you scroll. Ask a bot to work on the selected issues.
The selection count and the actions menu stay in reach even when you have to scroll sideways for other selection controls in the list or sidebar.

Settings open in a window of their own, with the pages at its left. Each
change is kept as it is made. On Linux it has no system frame: a thin bar
moves it and closes it.

## Broadcast input

Toggle broadcast from the command palette or the tab or pane menu to type
into two or more visible live shells together. Each participating pane has
a warning frame, and the status bar shows the count. Programs launched
inside these shells also receive the input. Only typing and pasting text
into a participating shell are shared. Agent sessions never participate.

Zooming a pane, switching tabs or groups, or losing all but one eligible
shell turns broadcast off with a notice.

## Terminal signals

An independent terminal follows its program’s title or the folder reported
by its shell. These titles stay in the window that received them. Agent
conversations keep their own names.
A name you give a terminal takes precedence until you clear it. Renaming
a terminal never types into the program it runs.
Double-click its tab, split header or sidebar row to edit the name in place.
The pane rename action also works on the selected floating shell.

A bell or an OSC 9, 99 or 777 notification from an unfocused terminal marks
its tab until that pane receives focus. Agent sessions keep their own status.
These signals never raise a desktop notification.

## Terminal scrollback

A live console with lines scrolled off its screen has a thin scrollbar beside
its text while the pointer is over the console or the view is scrolled back.
Drag the thumb, or press anywhere beside it, to go to that place. The bar takes
no column from the program, and a press on it never reaches the program nor
starts a selection. A program on the alternate screen has none.

Programs can copy text to the system clipboard with OSC 52. Set
`console.osc52` to `"disabled"` to turn this off. Queries never read the
system clipboard. Reconnecting neither copies old text nor repeats alerts.

Themes and programs can pick text colours that are hard to read on the
console's background. `console.minimum_contrast` sets the contrast every
console keeps, in light and dark themes and for any colour a program names;
it is off until chosen in Settings. Faint text stays fainter than the rest,
and box drawing and text hidden in its background's colour are left alone.

Where a tab shows two or more panes, the consoles beside the one with the keys
fade a little, unless `console.dim_unfocused` is off. None fades while a pane
is zoomed, or while the sidebar, the details or an overlay has the keys.

Each pane remembers the directory reported by OSC 7, keeping directories on
other hosts distinct from local paths.

## Terminal check

`--measure` opens a window of its own for a developer to measure; everything
after it says how. `--log FILE` writes frame and key timings and `--seconds N`
closes the window by itself. Run `tsumugi --instance check --measure
--terminal-demo --log frames.log --seconds 30` for a demo that starts no host
and keeps its layout apart. Measure frame rate and process CPU while coloured
output scrolls, and check that an open menu covers the terminal.

The demo draws directly into a texture on egui's device. The Terminal menu
can pause output to check idle load. Use `--rate N` for 1–240 lines per
second (default 60). Logs count terminal submissions separately from UI
passes. Frame and key timings end when the UI has been built, before display
presentation. The demo uses no session data.

## macOS preview

GitHub's macOS runners build the window, pass its tests and open it with the
native menu bar and the GPU terminal. Nobody has used it by hand yet: Japanese
input, the PDF viewer and pasted pictures are untried. The system's title bar
has the window's buttons, so the header shows none. File dialogs, diagrams and
the built-in browser report that they are unavailable.

## Shell prompts

In a console whose shell emits OSC 133 marks, move between prompts even
when input is read-only. Copy the last completed command's output as
plain text or open a snapshot in the console's Neovim reader. Soft wraps
stay within a line. Missing marks or empty output leave the clipboard
alone. Tsumugi leaves shell startup files to the user.

## Saved terminal layouts

Open Saved Layouts (`layouts.open`) to keep the current tab under a name,
rename a layout or delete it after confirmation. Like [saved commands](saved-commands.md),
layouts belong to the project on its work machine and survive a restart.
Saving keeps shells, Neovim files and reproducible shell commands. Other panes
drop out. A shell that has left the worktree is saved with the folder it
started in. Names given to panes and to the tab are kept. The picker shows
the scripts before you choose a layout.

Choosing a layout runs its programs in the selected worktree and opens one
new tab with the saved splits, proportions and focus. Directories and files
are relative to that worktree and must stay inside it. A missing directory
falls back to its root. When some starts fail, the tab opens with the rest
and the window names the failures. If none start, no tab opens.
