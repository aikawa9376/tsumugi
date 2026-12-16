# Keep the review resume position and confirmed point on the work host and move them only by explicit, revision-checked writes

Status: Accepted

## Context

A guided review is read on a phone and resumed at the desktop, or the other
way round, while the agent keeps changing the worktree. Each device needs to
continue where the other left off and to see what changed since the user last
said the change was reviewed. Neither device may overwrite the other's
progress by merely being open or by being stale.

## Decision

The work host keeps, for each worktree and compared change, one reading
position and one confirmed review point, apart from the per-file Viewed marks
and the guide.

- The position is moved only by the user's explicit navigation. A write names
  the revision of the position it was based on, and the host refuses a write
  based on an older revision, answering with the current position
  (compare and set). Reading never writes.
- The position belongs to one guide version. A regenerated guide is a
  different version even when its titles are the same, so the position is
  reported gone with what to review again, never moved onto the new guide.
- The confirmed point is set only when the user confirms it, naming the state
  they were shown, as the Catch Up checkpoint is acknowledged. The host keeps
  a bounded snapshot of what was confirmed and says, for each file whose lines
  it had to give up, that its history expired instead of dropping it
  silently.
- What changed since is judged against that snapshot over every changed file
  of the change, whether or not the guide mentions it.

## Alternatives considered

- Keep the position on each device. The other device could not continue it.
- Move the position when a screen is opened or closed, last write wins. A
  stale screen would overwrite what the user did on another device.
- Take the guide's generation time as the point to compare with. It says
  nothing about what the user has read.
- Fold the position into the Viewed marks. Those are per file and go away with
  the file's diff; a reading order and a confirmed point are neither.

## Consequences

- A client that lost a race learns the current position from the refusal and
  can offer it instead of writing.
- Comparing needs the confirmed lines kept, so the host bounds them and may
  keep only digests.
- Hosts and clients without the feature keep reviewing as before.
