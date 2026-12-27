# Host queue, schedules and restoration

Source review from 16e58d46. Paths are under `crates/host/src` unless marked.
The hunt prohibits builds and test runs. Regression cases were checked by inspection.

## Gate

- **Wrong pass, fixed in 3b8546c8.** `gate.rs:411–419` previously judged only the last 256 KiB. An unexpected failed test followed by 320 KB of progress and one known failure passed on exit 101. Scan failed runs line by line on the blocking pool and limit only the displayed tail. Filter `an_unexpected_failure_before_the_output_tail_fails_the_gate`.
- **Stale pass, left.** `gate.rs:110–112,159–174,538–540` and `delegation/service/commands/pull_request.rs:91`. Rerun a passed commit with the verdict directory readable but unwritable. The rerun fails, replacing the verdict fails, and the host logs a warning then removes the active entry. The next PR request sees the old pass. Invalidate the previous verdict durably before running and refuse the rerun if that fails.
- **Wrong queue order, left.** `gate.rs:101–112`. While A runs, B and C enter in order. If C's spawned task is polled first it takes the next mutex slot before B. Even in order, C's reported count stays at two after A finishes. Reserve order at insertion, use a FIFO worker and derive the count from remaining predecessors.

## Files read whole

- `gate.rs`, `gate/tests.rs`, `gate_cli.rs`, `../tests/integration/gate.rs`
