# Keep a project's bots as a soul and a memory in Markdown files of the work host's data and start every session of a bot from them

Status: Accepted

## Context

The user wants agents of a project that last longer than one session: one
that reviews, one that knows the release process, each with a manner and a
purpose of its own, and each remembering what earlier work taught it. Orca
calls them bots, each with a Home Chat and a `SOUL.md` and `MEMORY.md`. A
session of any agent forgets its conversation's lessons once it ends, the
agents keep their own memories each in its own way, and a task's leader is
started read-only.

## Decision

A bot belongs to one project. Its soul and its memory are two Markdown
files in a home the work host keeps for it among its own data. The user
writes both in Neovim as any file; the bot keeps its memory itself and
changes its soul only when asked. Every session
started as the bot is told, before anything else, its soul and then its
memory as the files stand at that start, with their paths and how to keep
the memory curated.

A bot has one Home Chat, a session started in its home. A task can be led
as a bot: its leader starts from the bot's soul and memory, and its home is
left writable to the leader, which is otherwise read-only, so that what the
task taught it is kept.

An agent works with a project's bots as the user does: it can start a
session as a bot, open a bot's Home Chat and write to it, and save a task to
be led as a bot. A task's leader can so hand a part of its work to a bot,
which keeps what that work taught it in its one memory.

## Alternatives considered

- **Keep the soul and the memory in the work host's database.** The user
  edits them in Neovim and the agents write them as files, so every edit
  and read would turn a row into a file and back, as for memos.
- **Bots shared by every project.** One memory would mix what each product
  taught, and a bot's purpose is usually a product's.
- **Run the Home Chat in the project's first repository.** It would be
  listed and counted as work in that repository, could change it, and a
  project may have no repository; in its home it writes its own memory where
  it works.
- **Rely on each agent's own memory.** Each agent keeps it in its own place
  and form, so a bot started on another profile would start knowing nothing,
  and the user could not read and edit one file for it.
- **Leave bots to the user alone.** A leader would hand work to a bot only
  through the user, and what that work taught would reach no bot's memory.
- **Keep the leader of a task as a bot read-only throughout, telling the
  user what to remember.** Its memory would then grow only by hand.

## Consequences

- A bot's soul and memory follow it across agents and profiles, and every
  start reads them anew, so an edit holds from the next session on.
- Its memory is only as good as the bot keeps it: Tsumugi asks it to stay
  short and rewritten, and never trims it itself.
- Deleting a bot deletes its home, as removing a memo deletes its file;
  archiving its project keeps it.
- A read-only leader can be let write the bot's home only where its agent's
  sandbox allows one writable directory; on the others the bot cannot keep
  its memory from a task.
- A bot's memory is written by every session started as it, whoever started
  it, so a bot learns from the work agents hand it as from the user's.
- Schedules can later wake a bot by its Home Chat, as they wake a session,
  without changing where its soul and memory are kept.
