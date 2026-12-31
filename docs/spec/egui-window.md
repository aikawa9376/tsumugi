# The egui desktop window

`tsumugi` opens the desktop window or brings it to the front. Use
`--new-window` to open another. Unsent prompts and their images are saved
on the window's work host within two seconds and on close. `tsumugi-egui`
runs separately with its own layout and never launches a host.

The focused console accepts keys, selection and scrollback through its
host. Confirming Japanese composition consumes the confirming Enter. A quiet
window schedules no continuous redraw.
Working marks in the sidebar and tabs breathe with a faint ripple. They stay
still when the window loses focus. Hidden marks never keep the window redrawing.

Navigate the tree, waiting sessions and Agents with Vim keys or the pointer.
Filter the sidebar, rename sessions and arrange tabs across panes. Ending a
session requires confirmation. Unavailable viewers identify the selected tab.
Read a session’s conversation across screen boundaries, copy selections and
send prompts or answer questions there.
A marked conversation summary starts folded into one line with its time
and any recorded token counts. Open it to read the full summary.

A key goes to the pane that has the focus and to nothing else: `Ctrl+q h`
leads to the tree from any of them.

On Wayland, web pages open in tabs, drawn by Chromium off screen and shown as pictures;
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

Markdown uses the window palette throughout. Code blocks offer a copy button
and highlight recognised languages. Only Markdown files show leading YAML
properties as a card.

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

Local Issues, New Task, the hand-over to a leader and the environment's
schedules are sheets. The list finds issues by words or `#number`, narrows them
by state and shows hidden ones on request. `j` and `k` move, `Enter` opens the
issue under the cursor, `Space` and `*` select, and `F2` opens what can be done
of the selection; from a field, `F2` gives the keys back to the list. Ask a bot to work on the selected issues.

Settings open in a window of their own, with the pages at its left. Each
change is kept as it is made. On Linux it has no system frame: a thin bar
moves it and closes it.

## Terminal check

Run `tsumugi-egui --terminal-demo --log frames.log --seconds 30` without
a host. Measure frame rate and process CPU while coloured output scrolls,
and check that an open menu covers the terminal.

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
