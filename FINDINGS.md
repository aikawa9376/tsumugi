# Network and work protocol fault hunt

Static review only. No builds or tests run.

## Findings

- **High, user-visible, left.** In `crates/protocol/src/client.rs:219-225`,
  a valid JSON patch with an unknown change variant is discarded as if
  the event type itself were unknown. If it is the last patch, the desktop
  keeps stale work indefinitely. An unreadable answer can also leave the
  local CLI waiting in `crates/host/src/work_host.rs:396` on a live socket.
  The phone already distinguishes these cases in
  `crates/mobile/src/link/transport.rs:229`. Return an incompatibility error
  for unreadable snapshots, patches and answers while skipping unknown
  event kinds. The loops at `crates/window/src/link.rs:526` and
  `crates/window/src/link/remote.rs:519` must surface it and stop retrying.
- **User-visible, fixed in b51523cc.** `crates/connect/src/remote.rs:248`
  matched the whole target. CLI pairing at a new address created a second
  environment for the same key. Pairing at the original address after
  forgetting the machine left it archived and invisible to
  `crates/window/src/environments.rs:73`. Match by key, prefer a listed
  entry, restore it and update its address while retaining its ID and name.
- **Waste, left.** Each snapshot on a remote link triggers
  `crates/window/src/link/remote.rs:536-537`. Its single-thread runtime
  (line 297) reads every journal record twice in
  `link/remote/changes.rs:45`, then again for each pending ID at line 254.
  `crates/connect/src/journal.rs:212-235` reads and serializes even the
  discarded records, including retained drafts. With many drafts, disk
  reads, JSON work and synchronous writes at `crates/connect/src/work.rs:206,228`
  stall the socket forwarding on that thread. Scan once off-thread, split
  by extension and read only the requested record on recovery, preserving
  serialized writes and the durable prepare before sending.
- **User-visible, fixed in 5e2c79e1.** `crates/connect/src/lib.rs:57`
  accepted numeric IP destinations with port zero through the socket
  parser. An unusable target could replace a valid saved one. Require a
  nonzero port for IPv4 and IPv6 as for hostnames.
- **Spec mismatch, left.** `docs/spec/remote-execution.md:77-85` promises
  machines.toml and [[machines]] without this computer. The CLI and window
  use `crates/connect/src/environments.rs:174-190,252-264` instead, reading
  environments.toml and [[environments]] including the local environment.
  A hand-written machines.toml is ignored. Document the existing format.

## Files read in full

- crates/connect/Cargo.toml, src/{environments,journal,lib,remote,work}.rs
  and tests/integration/{environments,main,target_settings}.rs
- crates/protocol/Cargo.toml and src/{client,lib,message,mutation,remote,wire,work}.rs
