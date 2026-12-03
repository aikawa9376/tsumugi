# Key a new profile by an id drawn at random and show a profile only by its name

Status: Accepted

## Context

A profile is referred to by an id that a rename leaves alone
(`20261025-start-each-session-from-a-named-profile-that-pins-its-agent-its-login-and-its-launch.md`).
The id of a new profile was made from its name. A copy of a Codex profile,
renamed and given Claude Code since, kept an id that said Codex, and the
window showed that id where the profile was meant: an id made from a name
reads as a name, and is wrong as one once the name changes. An id made from
a name was also taken again once its profile was deleted, so a session
started from the deleted profile could be read as started from the new one.

## Decision

A new profile, made or duplicated, is keyed by a short id drawn at random,
which tells nothing of its name or agent and is drawn again while a profile
or an agent has it. The id is a key alone: wherever the window names a
profile it shows the profile's name, never its id. Ids already in the
settings, made from names by earlier versions, stay the keys they are and
are never rewritten.

## Alternatives considered

- Keep making the id from the name and show the name beside it. The id
  still reads as a name the user did not give, and still goes stale.
- Number new profiles in order. The number of a deleted profile is taken
  again by the next one, so a session of the deleted profile reads as of the
  new.
- Rewrite the ids of the settings to drawn ones. Everything that names a
  profile, in the settings, the recorded sessions and the issues, would have
  to be rewritten with them, and one missed would lose its profile.

## Consequences

- A settings file holds ids a reader cannot tell apart by eye; the name says
  which profile each is.
- A deleted profile's id is not given to another.
- A login of a profile's own sits in a folder named by an id that tells
  nothing.
- A profile found under no id the settings hold can only be shown by its id.
