# Tidy a bot's memory in a session of its own that the work host guards, keeps the previous memory of, and schedules

Status: Accepted

## Context

A bot keeps its memory itself, but it adds to it while it works on something
else, so the memory grows, repeats itself and holds what no longer holds.
Claude Code consolidates its memory in a pass of its own that may write only
memory files and keeps what it replaced; Orca's bots tidy their files on a
schedule in a run apart from their Home Chat, and the change can be undone.

## Decision

Tidying is a session of its own, started as the bot in its home with a prompt
for it, apart from the Home Chat. Tsumugi, not the session, holds the
guards: it starts a tidy only when no other tidy of the bot runs and its Home
Chat is not in the middle of a turn; it keeps the memory the tidy replaced; and
it puts back a soul the tidy changed, so a tidy can write the memory and
nothing else the user wrote.

A tidy runs when the user asks, or when a schedule says so: a bot's tidy is a
schedule of the work host, made with the bot and on by default, which the user
can pause or change as any schedule.

## Alternatives considered

- **Ask the Home Chat to tidy itself.** It would interrupt what the user is
  talking about, fill the conversation with housekeeping, and could not be
  refused while it works.
- **Tidy without an agent, by rules.** Deciding what is durable, stale or
  duplicate takes the bot's own judgement.
- **A timer of the bots' own.** Schedules already hold times, missed times,
  pausing and the host restarting.
- **Trust the prompt to leave the soul alone.** A tidy that reads many
  conversations may follow instructions found in them; the user's soul must not
  depend on that.

## Consequences

- A tidy is a session the user can read and stop like any other, and what it
  changed stays visible as a backup and a difference.
- A tidy that finds its bot busy waits for its turn to end, within the
  schedule's grace, and is otherwise skipped like any missed time.
- The user's soul is safe from a tidy, but the tidy's other writes inside the
  bot's home are not undone.
