# The agents panel

The left sidebar keeps Tree and Agents visible together. Focusing a section
gives it most of the room while the other stays available. The Find field
stays in place above both and searches the focused section. Each section
keeps its own query, cursor and folds when focus changes.

Tree keeps the view by directory; Agents shows sessions across connected
machines independently of the tree's folds. Sessions can be opened with
the keyboard or a click. Moving the cursor to a session shows its tab while
the keys stay in Agents. Agent rows offer session actions in their context
menus, applied to the row the menu was opened on. A session already shown is
shown where it is, not in a second window.
When the keys come into Agents from elsewhere, as `]]`, `[[` or two Escapes
bring them, or from the tree with `Tab`, the cursor goes to the row of the session the focused window
shows, a bot's Home Chat included, unfolding the family it hangs in; a window
showing no session leaves the cursor where it was.
An agent can also be shown in Tree: its directory path is unfolded and its
session row selected, clearing Tree's search so the row is visible. This
moves focus to Tree while keeping the content's windows as they are.

Agents groups sessions by the parent that started them, followed by its
children. It shows each session's reported state,
and keeps the family's activity visible when its children are folded. A
parent no longer listed remains identifiable above its children, without
pretending that it is still running. Relationships come from Tsumugi's
session records; a shared directory does not imply a parent relationship.

The panel summarizes activity across its sessions, counting each as it is
marked ([how a session is marked](sessions.md#how-a-session-is-marked)): one
waiting for a reply with those waiting on a dialog, one that sleeps apart, and
one whose turn ended with a report with the idle. A session that is no longer
listed is marked by what it was, never as a branch. Filtering finds sessions
without losing the parents that explain where they came from. Machine
connection status remains separate from agent status, so a disconnected
machine's last report is not presented as a fresh connection.

## Tasks under the session that queued them

A task's leader is grouped under its requester
([local issues](local-issues.md#telling-the-requester)), and the workers the
leader opened under the leader, so a bot's Home Chat holds the tasks it
queued and each task holds its workers. That is one level more than a worker
alone, and no more than the panel already nests. The same task is not listed
again under the bot elsewhere: the tree keeps its one row
([in the tree](projects.md#in-the-tree)).

A leader whose requester has ended hangs under the bot's current Home Chat,
which is where its notices go. A leader whose requester ended and was no
bot's stays at the top, names the requester in muted words, "requested by",
and does not pretend that it still runs. A task the user started has no
requester and is grouped as it was. Folding a requester keeps the activity of
its leaders and their workers summarized in its row, as it does for workers.
The panel reads the requester from the work host and does not work it out.

## Tests

- a session waiting for a reply is counted with those waiting on a dialog
- a session whose turn ended with a report is counted idle
- a worker whose turn ended is counted idle
- a session that sleeps is counted apart and one whose program exited is counted failed
- a parent that is no longer listed is not drawn as a branch
- a leader is grouped under its requester, and its workers under it
- a leader whose requester ended is grouped under the bot's current Home Chat
- a leader whose requester ended and was no bot's is at the top, with the requester named as requested by
- a task the user started is grouped as before
- a folded requester summarizes the activity of its leaders and their workers
- a task is listed once in the tree, under its project's Tasks, and not under the bot
- the keys coming into Agents put the cursor on the session the focused window shows
- the keys coming into Agents unfold the family of that session
- switching from the tree to Agents puts the cursor on the session opened from the tree
- the keys coming into Agents with no session shown leave the cursor
