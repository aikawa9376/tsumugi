# Roll what a session queued and opened up into its timeline, built by the work host within fixed bounds and only when something below it changed

Status: Accepted

## Context

A session that hands work on, a bot's Home Chat that queues tasks, a leader
that opens workers, a session the user opened to supervise others, shows in
its Timeline only what its own agent recorded. To see how the work it handed
on stands, the user opens each task's leader and each worker by hand, on the
PC and on the phone alike. The facts are all on the work host: which session
opened which, which tasks a session queued and which leader works each, how
each session stands, and every session's journal.

## Decision

The work host builds, for a session whose details are shown, a rollup of
everything below it, and tells it with the session's details as a change of
its own beside the session's own timeline, which stays as it is. Clients draw
the rollup and read nothing else to build it.

The rollup is a tree. A session's children are the sessions it opened, and the
tasks it queued, a task standing for its leader's session once it has one and
for a waiting node of its own until then. A task belongs to the session that
queued it, or to that session's bot's current Home Chat, which is where its
reports go. Each node says what it is, how it stands, how far it has come, when
it began and ended, how to reach its session, and what its agent recorded, and
has the children of its own.

The tree is bounded so that a deep or tangled graph costs a fixed amount to
build and to send: a session is met once however it is reached, which also
ends a cycle; the tree stops at a fixed depth; and of the finished children of
a node only the newest few are sent, the rest only counted. A node whose
children were cut says so. The summary of how many nodes stand in each way is
counted over the whole graph within the depth, the cut ones included.

The host builds a rollup again only when something it reads has changed, told
by a cheap stamp of the journals, the sessions and the tasks, and of how the
sessions it holds stand now. A rollup that comes out as before is not sent.

A client is sent the rollup only if it speaks the protocol version that
introduced it; an older one is sent its own timeline alone and nothing it
cannot read.

## Alternatives considered

- Let each client build the rollup from the work it already holds. The tree
  holds the sessions and issues but not the journals of the sessions below, nor
  the ended sessions, and the phone would repeat the graph rules the window
  already has to follow.
- Open every session's timeline and let the user fold them together. That is
  what the user does by hand today, and it shows nothing about a session
  until it is opened.
- Send the rollup whole inside the session's own timeline change. An older
  client could not read the change, so it would lose its timeline altogether.
- Rebuild on every beat of the timeline watcher. The graph and the journals of
  every node would be read each second for as long as the details are shown.
- Send every finished child. A session that has handed on work for days would
  send, draw and keep an ever longer list that no one reads.

## Consequences

- The graph rules, the bounds and the way a node's standing is judged live
  in one place, so the window and the phone agree.
- A node can name a session that has ended, which a client opens by its code
  and not by a live terminal.
- A window of an older version shows what it did before.
- The work host reads the journals below a session only while the rollup is
  built again, and a quiet graph costs one small read a beat.
