# Deliver Android session notifications from a foreground service

Status: Accepted

## Context

Sessions can ask for input or finish a turn while Android is in the
background. The phone already connects directly to its paired work machines
under [20261203-use-the-paired-work-machine-s-gateway-directly-from-android.md](20261203-use-the-paired-work-machine-s-gateway-directly-from-android.md).

## Decision

An opt-in Android foreground service posts local alerts from one long-lived,
server-driven session-state stream per paired work machine. The stream carries
the session states and waits used by the alerts. Conversation, timeline, usage
and update reads belong to the foreground app. A quiet stream allows a small
keepalive at intervals measured in minutes.

The service follows Android's default network callbacks. It releases its
connections while offline and uses capped exponential backoff for failures
while a network is available.
[Android network callbacks](https://developer.android.com/develop/connectivity/network-ops/reading-network-state)

Use Android's `specialUse` foreground service type for monitoring agent state.
The ongoing notification uses a silent, low-importance channel. Session alerts
have their own channel.
[Android foreground service types](https://developer.android.com/develop/background-work/services/fgs/service-types)

## Alternatives considered

- A relay or cloud push service adds infrastructure and a route through a third
  party.
- Periodic refresh, scheduled by alarms, background jobs or a timer, wakes the
  phone and can miss states that change between refreshes.
- Using snapshots as heartbeats resends the whole common work view. The older
  work protocol also sends unrelated common work patches to passive watchers
  and has no keepalive across both LAN and Tailcat.
- Android's `remoteMessaging` type serves text-message continuity. The
  `connectedDevice` type covers interaction with an external device. This
  service monitors software session state. Android 15 time-limits `dataSync`.
  [Android foreground service timeouts](https://developer.android.com/develop/background-work/services/fgs/timeout)

## Consequences

- The service runs without permanent CPU or Wi-Fi locks or a request for a
  battery-optimization exemption. Doze can delay delivery.
  [Android Doze and App Standby](https://developer.android.com/training/monitoring-device-state/doze-standby)
- Older hosts still deliver through their passive common work stream. The
  phone does not periodically fetch snapshots to test these connections, so
  a silent drop can go unnoticed until the network changes or the socket fails.
- Tailcat can still exchange its own transport maintenance traffic, such as
  DERP keepalives. The work-stream interval only controls work-protocol pings.
