# Publish what the details read apart from the work's structure

Status: Accepted

## Context

The window hands its components one signal holding every environment's work.
The details of that work, the machine's usage, the processes, the journal and
the conversation statistics, change every second or two, while the tree, the
tabs and the sessions change when the user does something. Held in one
signal, each change of the details redrew every component that reads the work
and was compared and copied with it, so an idle window kept working.

## Decision

The window publishes the details of each environment's work in a signal of
their own. The signal of the work holds the rest, and a change that touches
only the details neither compares nor copies it.

## Alternatives considered

- Keep one signal and make its comparison cheaper, by version numbers or by
  sharing the details. Every reader would still redraw for a change it does
  not read.
- One signal for each part of the work. The parts that change together would
  be read together anyway, and every reader of the work would have to name
  the parts it takes.

## Consequences

- A component draws for the details only if it reads them.
- Whatever reads both the structure and the details joins them by reference,
  without copying either.
