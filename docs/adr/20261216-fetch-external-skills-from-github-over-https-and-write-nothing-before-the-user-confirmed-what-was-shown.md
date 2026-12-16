# Fetch external skills from GitHub over HTTPS and write nothing before the user confirmed what was shown

Status: Accepted

## Context

Skills other people publish are installed today by running another package
manager's CLI, which needs Node and puts files into the user's agent folders
without showing them first. A skill is text an agent follows, often with
scripts it may run, so what lands in a skills folder is code the user lets an
agent act on.

## Decision

Tsumugi fetches an external skill itself from its GitHub repository over
HTTPS, with no other package manager, and installs it in two steps. The first
step reads the repository at one commit and returns a proposal: the skill's
text, every file that would be written and where, and what conflicts with it.
It writes nothing. The second step names that proposal and the user's
confirmation, and writes only what the proposal showed, at the commit it named.

An external install never replaces anything: a folder that already exists, a
link, and a link on the way to the target all refuse it, and the user chooses
another name instead.

## Alternatives considered

- Run the other package manager's CLI. It needs Node on the work machine, and
  what it writes is not shown first.
- Fetch and write in one step, trusting the repository's name. The user would
  confirm a name, not the files an agent is about to follow.
- Replace an existing copy after a backup, as an update of a shipped skill
  does. A shipped stub is tsumugi's own text; an external folder may be
  someone's work, and a fetched one is not trusted enough to be put over it.

## Consequences

- The user sees the text of every skill before it is written, and what is
  written is what they saw, since the commit pins it.
- The work host needs outbound HTTPS to GitHub and the search service, and
  fails with a plain message where it has none.
- Updating an external skill is the user's decision each time: remove it and
  install it again.
