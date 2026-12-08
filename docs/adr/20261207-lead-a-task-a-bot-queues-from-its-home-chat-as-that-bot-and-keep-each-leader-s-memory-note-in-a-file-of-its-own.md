# Lead a task a bot queues from its Home Chat as that bot, and keep each leader's memory note in a file of its own

Status: Accepted

## Context

A bot that queues a task is asking for its own work to be done, and carries
what it learned of the project in its soul and memory. A leader started
without the bot starts blank, so the bot has to name itself in `bot` every
time it queues, which it forgets. In Orca a side chat is another conversation
that carries the bot's soul and memory and does the work; the worker does not
inherit them by itself.

Leading as a bot means the leader writes what it learned into the bot's
memory. Several tasks of one bot can be led at once, and as many Home Chats
and tidies run beside them, so two of them would edit `MEMORY.md` together
and lose each other's lines.

## Decision

A task queued from a bot's own Home Chat is led by that bot unless the caller
names another bot or names none. A task of another project than the bot's, or
queued by a session that is no bot's Home Chat, has no bot unless one is
named. Tasks the user starts from a window, the command line or the phone are
led as they were: by the bot the user chose, or by none.

A task's leader writes what it learned into a note of its own, named by the
task, in its bot's journal, and never edits the bot's `MEMORY.md`. The bot's
tidy, which already reads what the bot's tasks taught it, folds the notes
into the memory.

## Alternatives considered

- Lead only as the bot the caller names, as before. The default that nobody
  remembers to set is the one that fails, and the bot's work done blank is
  not the bot's.
- Serialize the leaders' writes to `MEMORY.md` in the work host. A leader
  would wait on another's, the host would have to know when a model is done
  editing, and a crash would leave the lock held.
- Let each leader append lines to `MEMORY.md`. Appends interleave with the
  tidy's rewrite, which replaces the file whole, and the lines the tidy did
  not read are lost.
- Give each parallel leader its own copy of the memory and merge afterwards.
  The merge is the tidy's job already, with one copy to rewrite instead of
  several to reconcile.

## Consequences

- A bot's memory is rewritten by one writer at a time: the tidy, or the
  bot's Home Chat curating it by hand.
- What a task taught the bot reaches `MEMORY.md` at the next tidy, not when
  the task ends.
- The bot can do the same work through a task as in its own chat, with the
  user steering the leader in its own console.
