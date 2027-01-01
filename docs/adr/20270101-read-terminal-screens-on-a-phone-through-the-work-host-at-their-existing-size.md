# Read terminal screens on a phone through the work host at their existing size

Status: Accepted

## Context

An agent can ask the user to answer a prompt in a terminal. The prompt
may appear only there, and a desktop window may already be showing the
same program.

## Decision

The phone reads conversations and status from the work host. For a console
it asks the same host for the visible rows at the terminal's current size
and sends input through that host. Terminal emulation stays on the work
machine.

## Alternatives considered

- Show only the conversation and status. A prompt in a separate shell can
  leave the user with no way to see what needs an answer.
- Attach a second terminal emulator on the phone. It would have to follow the
  program's output even while the user is reading something else.
- Resize the terminal to the phone. This can reflow the desktop view and
  change the program's layout under someone using it there.

## Consequences

- Opening a console on a phone leaves the desktop layout alone.
- A wide row may extend beyond the phone's display.
- A screen shows one moment. Output may change before input arrives.
