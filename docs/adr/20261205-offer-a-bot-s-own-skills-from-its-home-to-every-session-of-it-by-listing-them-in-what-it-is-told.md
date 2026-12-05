# Offer a bot's own skills from its home to every session of it by listing them in what it is told

Status: Accepted

## Context

A bot's soul says who it is and its memory what it learned, but a procedure
the user wants it to follow the same way each time — how it reviews, how it
cuts a release — belongs in neither. Orca keeps such procedures as skills
beside a bot's files. The agents load skills each from its own folders, and
a session of a bot starts in its home or, as a task's leader, elsewhere.

## Decision

A bot's skills are folders of its home, each holding a `SKILL.md` in the
format agents already read. Every session started as the bot is told, with
its soul and memory, which skills it has: their names, what each is for and
where each lies, to read one when its work fits.

## Alternatives considered

- **Install them into each agent's skills folder.** That is global to every
  session of the user, not the bot's, and differs per agent and profile.
- **Load them as an agent plugin of the session.** Only some agents have
  one, so the skills of a bot would exist on one agent and not another.

## Consequences

- A bot's skills work on every agent that can read a file.
- A session reads a skill when it judges it fits; no agent loads one by itself.
- A skill is a file of the bot's home, so the bot's own sessions, which may
  write the home, and the user can add and edit them as any file.
