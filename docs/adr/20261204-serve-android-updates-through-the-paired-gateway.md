# Serve Android updates through the paired gateway

Status: Accepted

## Context

The app is distributed as an APK. It already knows the key of each work
machine it pairs with and can reach that machine over several routes.
The app may need an update before it can speak to a newer work host.

## Decision

The paired gateway serves an operator-published Android update on a
channel independent of the work protocol. The app checks that the update
is signed by its installed app's signer and asks Android to require user
confirmation.

## Alternatives considered

- Transfer updates using the work protocol. An older app could lose
  access to its update as soon as the work host stops speaking its version.
- Host APKs on a separate download service. The operator would have to
  deploy and secure another service and make it reachable from the phone.

## Consequences

- The app can find updates wherever it can reach its paired gateway,
  including when the work host cannot serve it.
- The operator chooses which build the gateway makes available.
