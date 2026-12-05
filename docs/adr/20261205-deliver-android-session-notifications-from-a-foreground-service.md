# Deliver Android session notifications from a foreground service

Status: Accepted

## Context

A session can ask for permission or an answer, or finish a turn, while the user
is away from the Android app. The phone already receives these states from
the paired gateway under
[20261203-use-the-paired-work-machine-s-gateway-directly-from-android.md](20261203-use-the-paired-work-machine-s-gateway-directly-from-android.md).

## Decision

When enabled, an Android foreground service keeps a direct connection to each
paired work machine and posts local notifications as session states change.
Declare the service as Android's `specialUse` type for continuous monitoring
of the user's remote agent sessions.
[Android foreground service types](https://developer.android.com/develop/background-work/services/fgs/service-types)

## Alternatives considered

- Push through a relay adds infrastructure and a route through a third party.
- Scheduled refresh can miss short-lived waits and defers delivery until Android
  runs the next refresh.
- Android's `remoteMessaging` type serves text message continuity. The service
  watches agent states. The `dataSync` type is time-limited from Android 15.
  [Android foreground service timeouts](https://developer.android.com/develop/background-work/services/fgs/timeout)

## Consequences

- Android shows an ongoing notification while the service runs.
- Maintaining connections uses battery. The service listens for changes, backs
  off when a machine is unreachable, and can be turned off.
- Delivery depends on the phone's route to the gateway and Android allowing the
  service to run. A transition can go unseen while the connection is down.
