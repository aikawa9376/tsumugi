# Open the shared review guide first on Android

Status: Accepted

## Context

A phone offers less room to navigate a change than the desktop diff tab.
Review can continue on either device.

## Decision

Android opens the work host's saved guide as the first view of a session's
change. The file list gives direct access to the same change. The work host
continues to own the guide and review state.

## Alternatives considered

- Open the file list first. A reader has to find the important parts of the
  change before seeing its explanation.
- Keep a phone review separately. Review progress would diverge between
  devices.

## Consequences

- A review started on either device can continue on the other.
- The phone needs host support for reading a session's change and using its
  review recipe.
