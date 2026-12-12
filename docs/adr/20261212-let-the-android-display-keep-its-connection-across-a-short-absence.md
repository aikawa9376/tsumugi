# Let the Android display keep its connection across a short absence

Status: Accepted

## Context

Locking the phone or briefly switching apps interrupts the display even when
the same route still works. Reopening the watch repeats the gateway handshake
and the transfer of the common work, which can be costly over cellular.

## Decision

The Android display owns a work watch across short absences. While away, it
keeps the common work stream with a bounded lifetime and releases its demand
for foreground reads. Returning to the same machine on the same network can
reuse the stream after confirming that it has caught up.

Background alerts have their own lifetime and continue to use the streams
owned by the opt-in service.
[Deliver Android session notifications from a foreground service](20261205-deliver-android-session-notifications-from-a-foreground-service.md)

## Alternatives considered

- Close the display watch on every stop. Even a brief interruption then
  incurs the cost of rebuilding the view.
- Hand the display watch to the notification service. The display would
  depend on a service that the user can leave off, and keeping the display
  ready would increase the service's demand for work.

## Consequences

- The display can resume without downloading the common work again.
- Android can suspend or kill the app during the grace period. The display
  checks the deadline and the retained connection when Android lets it run.
- After a loss or the end of the grace period, the display waits for the
  user to return and for a network before reconnecting.
