# Keep the Android update signing key outside the repository

Status: Accepted

## Context

Android uses the APK signer to decide whether an update may replace an
installed app and keep its data. The app's data includes its pairing keys
and the addresses of its work machines. Existing installations use the
signer from the original Android development builds.

## Decision

Keep the Android update signing key outside the repository and provide it
explicitly to distribution builds. Continue signing updates for existing
installations with their original key.

## Alternatives considered

- Check in the original key because it began as a debug key. Anyone with
  the repository could then sign an APK that takes over an installed app's
  data and paired identity.
- Start with a new signing key. Existing installations would need a
  migration before accepting updates and keeping their pairings.

## Consequences

- Maintainers need the original key and a private backup to issue updates
  for devices already using it.
- Development and CI can build with their own disposable debug keys.
