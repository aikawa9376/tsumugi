# Notices

When you are away, the work host notes each time a session begins waiting on
you, fails, or finishes its turn, so you can go through what needed you
afterwards, in the order that suits you, without opening every conversation.
A state mark says how a session stands now; a notice says what happened.

[Catch Up](catch-up.md) shows current questions and recent work on one host
using a shared acknowledgment.

## What is noticed

A notice records the session and its workspace as they were called, when it
happened and, in a few words, why. A session is noticed when it enters one of
the three states, once however often it is looked at: waiting for something
else instead of what it waited for, a connection coming back or a second
window looking is not another notice. A session that works and then waits
again is noticed again.

A failure notice includes the same short reason as the session status.

The host keeps the newest two hundred, across its own restarts, in its
instance's state. What stood when the host started is not news, so a restart
adds no notice for sessions still waiting, failed or finished.

## Going through them

**Notices…** in the Session menu (`notices.open`) opens a list of the notices
of every machine the window shows. Type to narrow it by session,
workspace, kind or reason. A row whose session still stands as the notice
says is marked as current and comes first; then those not read, each newest
first. A notice whose session has moved on is marked past, and one whose
session no longer runs is marked ended.

Choosing a row marks it read and shows its session. For an ended session it
marks the row read and stays in the list. The list marks the row under the
cursor read or unread, and every row it shows read, from the keys it shows
along its foot.

What you have read is kept by each window, apart from other windows and
under the window's own number, so a window opened again remembers it and
another window does not share it. A window forgets the marks of notices the
host no longer keeps.

## Outside the window

A notification outside the window is told when a failure or a completion
happens while the window is not in front, as for a session that waits
([settings](settings.md)); each of the three is on until Settings turns it off.

A limit of an agent's account that passes 80% used is told the same way,
once each time it does, as **Notify when a usage limit runs low** in Settings
says; what already stood over it when the window first heard from a host is
not news, and a login whose profile does not poll is not told of. Muting does
not silence it.

**Mute or unmute notifications** (`notifications.mute`), on the row of a
workspace, a worktree, a project or a session, silences the three kinds for
what runs in that workspace or worktree, a session's meaning the worktree it
runs in, and tells them again when used a second time. A muted row is marked,
and its rows and the notices list stand as they would: only the notification
outside the window is not told. On a project's row it mutes the project's
folder, which silences what runs in the project's tasks, its bots' homes and
its repositories, and no other project; the project's row is marked as a
workspace's is. Android has no mute action, so this is the desktop window's. A window remembers what it muted across runs, apart from other
windows, and forgets a mute whose workspace, worktree or project is gone once
its host has listed them; a host it has not heard from yet costs it nothing.
Nothing is told of what the host kept before the window first heard from it,
nor twice of the same notice, and with several windows open the one holding
the lowest number tells.

## Tests

- A muted workspace or worktree silences the sessions it holds and no others.
- A muted project folder silences the sessions of its repositories, its tasks
  and its bots, and not those of another project.
- The mute action on a project's row toggles its folder, and the row is
  marked while it is muted; another project's row is not.
- A project's row offers the mute action in its menu.
- A mute whose worktree is gone is forgotten once the host lists, and the
  window keeps the mutes it has just changed.
- The mutes of a host not heard from, or whose sessions are not listed yet,
  are kept.
