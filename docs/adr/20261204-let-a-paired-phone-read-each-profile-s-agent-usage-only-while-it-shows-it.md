# Let a paired phone read each profile's agent usage only while it shows it

Status: Accepted

## Context

A user away from the work machine wants to know how much of each AI's usage
limits is left before starting work there. The work host already asks each
agent for its limits, but only for what some client has in sight, so as not to
spend the agents' own rate on nobody.

## Decision

A paired phone gets the usage limits the way a window does: it declares that it
lists the machine's agents while it shows them, and takes the limits from the
work the host keeps for every client. The host asks no agent for a phone that
shows none. The phone has no poller of its own.

Which profiles there are, and how each login stands, is told to the phone by
the work host in a separate ask, since the phone does not read the machine's
settings.

## Alternatives considered

- Have the phone poll the agents through an ask of its own. It would ask the
  agents again for limits a window already holds, and a second schedule would
  have to keep to the rules of the first.
- Have the phone read and parse the machine's settings, as a window does. The
  phone would need the window's whole configuration reader to learn which
  profile keeps which login.

## Consequences

- Usage is asked of an agent only while some client shows it, on the phone as
  on a window.
- The phone shows what a window shows of a profile's usage, so the two do not
  disagree about which login is nearest its limits.
- A work host that predates the ask cannot tell the phone its profiles, and
  the phone says the machine is to be updated.
