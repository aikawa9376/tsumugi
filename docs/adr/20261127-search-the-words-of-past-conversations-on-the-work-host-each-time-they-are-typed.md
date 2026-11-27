# Search the words of past conversations on the work host each time they are typed

Status: Accepted

## Context

The user remembers a conversation by something said in it, not by its title,
and the list of past conversations matches only titles and directories. The
conversations are in files the agents keep on the work machine, together far
larger than anything the window holds, and most of every file is what tools
printed rather than what the user and the agent said. Agents write to these
files as they go, and remove them when they clean up.

## Decision

The picker's conversations are searched by the work host, which reads the
files the agents keep for the words typed, each time they change, and answers
with the conversations whose prompts or replies hold them. No index of what
they say is kept: every search reads the files again. The window lists what the host found in the order it found
it, rather than ranking it again.

## Alternatives considered

- An index on the work host, brought up to date as the files grow. A search
  would be faster, but the index has to follow every agent's files as they
  are written and removed, takes room of its own, and answers from whatever it
  last read. Reading the files is quick enough at the size they have.
- Send the conversations to the window and search them there, as the other
  sources are. Most of each file never reaches a search, and the window would
  hold all of them on every computer that shows the work machine.
- Rank the conversations by the fuzzy match of the other sources. Across a
  conversation's text, scattered letters match nearly anything, so only the
  words as typed are looked for.

## Consequences

- A search costs one read of every conversation's file, which grows with what
  the agents keep.
- A conversation is found as it stands when the words are typed, including
  one still running.
- A conversation its agent keeps in no file a person can read is not
  searched.
