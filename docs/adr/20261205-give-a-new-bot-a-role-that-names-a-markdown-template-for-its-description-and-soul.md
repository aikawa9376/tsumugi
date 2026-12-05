# Give a new bot a role that names a Markdown template for its description and soul

Status: Accepted

## Context

A new bot started from empty headings, so every user began by writing the
same kind of soul: a reviewer's, a researcher's, a lead's. Orca offers
templates when a bot is made, each coming with a purpose, so that a bot
starts as something. Orca has no role of its own: the template is the only
kind a bot has, and it is forgotten once the bot is made.

## Decision

A bot may have a role, chosen from a fixed set when it is made or changed.
Each role is a template: a Markdown file shipped with Tsumugi that holds a
short description and a soul for that role. Making a bot with a role fills
its description, when the user left it empty, and its `SOUL.md` from the
template. After that the bot's soul is the user's file, as for every bot, and
the role is only a label kept with the bot.

## Alternatives considered

- **Templates without a role**, as Orca has them. A bot could not say what
  it is for to the agents and commands that list bots, which is what a lead
  needs to decide whom to hand work to.
- **A free-text role.** The sheet could not offer it as a choice and no
  template could stand behind it.
- **Templates the user writes in the work host's data.** Cheap to read, but
  the window and the work host may be on different computers, so the window
  could not offer them without a new way to list them; they can be added
  later without changing this decision.
- **Rewrite a bot's soul when its role changes.** The soul is the user's to
  edit and Tsumugi never rewrites it once made.

## Consequences

- A role is optional, so bots made before keep working without one.
- Adding a role is adding a Markdown file; no code names the roles.
- The role shows wherever bots are listed, so an agent can pick a bot by
  what it is for.
- Changing a bot's role changes its label only, never its files.
