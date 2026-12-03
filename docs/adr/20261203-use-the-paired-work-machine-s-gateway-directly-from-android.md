# Use the paired work machine's gateway directly from Android

Status: Accepted

## Context

The Android app lets the user take up a session from a phone. Tsumugi's
gateway already knows each paired client by its key and serves the same work
protocol to the machine's own windows and to paired clients.

## Decision

The Android app pairs with a work machine's gateway and uses its work protocol
over a direct connection. Tsumugi needs no relay, push service, or account
of its own for this connection.

## Alternatives considered

- A web client the gateway serves. A browser would need a second way to identify
  the client and verify the work machine.
- A relay and push service. Someone would have to run the service, and work
  machines would depend on reaching it.

## Consequences

- The phone has the work protocol authority of the user the work machine runs as.
- The phone needs a route to the work machine to see its sessions or send to them.
- The app and the work host negotiate a version of the work protocol.
