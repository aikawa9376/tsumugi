# Take an issue off the lists by a flag the work host keeps, and delete it only from its details or the command line

Status: Accepted

## Context

The ✕ on an issue's row in the window deleted the saved request. A user who
only wanted a finished issue out of the way lost its request for good, and the
phone had no way to clear its list at all.

## Decision

Every issue, in whatever state, stays in the lists of the window and the phone
until a person takes it off. Taking it off sets a flag on the issue in the
work host's data and changes nothing else: its state, its request, its
session and what it follows stay as they were. The flag is the host's, so the
window, the phone, the command line and the agents all see the same issues
listed.

An issue that is at work, starting, running or waiting, cannot be taken off,
as it cannot be deleted. An issue taken off that is reopened, or worked again
by any means, is listed again, since it is the person's work once more. Taking
an issue off leaves the queue alone.

The ✕ on a row, in the window and on the phone, takes the issue off. Deleting
stays, only from the issue's details in the window and from the command line;
a phone cannot delete. What was taken off is read, and put back, from the
command line.

## Alternatives considered

- Keep ✕ as deletion and add a second control for taking off. Two controls
  that look alike, one of them destructive, would be pressed by mistake; the
  safe one has to be the one on the row.
- List an issue by its state and drop finished ones after a time. A person
  cannot tell when an issue will vanish, and no one chose the rule.
- Keep the flag in each window or phone. The same issue would be listed in
  one place and not in another, and an agent could not tell which issues the
  user has stopped looking at.
- Take the issue off by closing it. Closing says the work is over, which a
  failed or finished issue's may not be.

## Consequences

- The ✕ of a row can be pressed without regret.
- A window or phone that cannot read the flag is not sent the issues taken
  off, so it lists what a new one does.
