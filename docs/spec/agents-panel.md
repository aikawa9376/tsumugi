# The agents panel

Clicking Tree or Agents or pressing Tab gives that panel the sidebar and the keys.
Each keeps its query, cursor, scroll position and folds. Find searches the active panel.
When the egui window reopens, it remembers which groups were folded in the
full tree and in Agents.

Tree keeps the view by directory; Agents shows sessions across connected
machines independently of the tree's folds. Sessions can be opened with
the keyboard or a click. The cursor moved to a session shows its tab once it
rests there a moment, so that a held `j` or `k` passes the rows between; the
keys stay in Agents. Whatever is done next, sooner than that, finds the row
shown. Agent rows offer session actions in their context
menus, applied to the row the menu was opened on. A session already shown is
shown where it is, not in a second window.
When the keys come into Agents from elsewhere, as `]]`, `[[` or two Escapes
bring them, or from the tree with `Tab`, the cursor goes to the row of the session the focused window
shows, a bot's Home Chat included, unfolding the project and family it hangs in; a window
showing no session leaves the cursor where it was.
An agent can also be shown in Tree: its directory path is unfolded and its
session row selected, clearing Tree's search so the row is visible. This
moves focus to Tree while keeping the content's windows as they are.

Agents groups sessions by project, under a heading for each project that has
one, in the tree's order, with the sessions of no project last under "No
project". A session's project is the one the tree lists it under: its task's,
its bot's, or else its repository's. A family stays together under the
project of its top parent, wherever its children work. A heading counts its
project's sessions by state, folds them, and offers the tree project's start
menu. With several environments the projects are listed under each.

The headings also fold together. `z O` keeps open only the heading the cursor
is under, unfolding it, and folds every other; the cursor stays. `z M` folds
them all and leaves the cursor on its heading. `z R` unfolds them all.
Families keep their own folds.

Within a project, sessions are grouped by the parent that started them,
followed by its children. It shows each session's reported state and marks its
agent by its icon, whose tip names it,
and keeps the family's activity visible when its children are folded. A
parent no longer listed remains identifiable above its children, without
pretending that it is still running. Relationships come from Tsumugi's
session records; a shared directory does not imply a parent relationship.

Both tabs summarize agents across environments. Each counts once, with sleeping
agents and completed turns included in idle. A session that is no longer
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

- switching tabs keeps both lists mounted and Find in place
- the summary groups all states once and omits waiting and failed at zero
- sessions are grouped under their project's heading, the tree's order, and those of no project last
- a task's leader, a bot's Home Chat and a repository's session go to their project
- a family goes to its top parent's project
- no session is lost or listed twice by grouping, also under Find
- a project with no session is not listed
- a heading counts its own sessions once each
- folding a heading hides its sessions and keeps the cursor on it
- folding the other headings or all of them keeps the cursor under its own,
  and unfolding all of them leaves families as they were
- j and k stop on headings, and h, l and Enter fold and unfold them
- an action on a session does nothing on a heading
- opening a heading's menu or its `+` stays in Agents, and choosing from it goes to the tree
- a heading's row and its sessions' rows keep one line in a narrow sidebar
- every session row starts its name at the same place, idle ones with a dot
- the second line says who requested a leader, what is under a parent or where a session runs, and leaves the agent to its icon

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
- a held key passes rows and shows the one it rests on, in Tree and Agents
- the details gone into from Agents go on telling of its row
