# Host queue, schedules and restoration

Source review from 16e58d46. Paths are under `crates/host/src` unless marked.
The hunt prohibits builds and test runs. Regression cases were checked by inspection.

## Gate

- **Wrong pass, fixed in 3b8546c8.** `gate.rs:411–419` previously judged only the last 256 KiB. An unexpected failed test followed by 320 KB of progress and one known failure passed on exit 101. Scan failed runs line by line on the blocking pool and limit only the displayed tail. Filter `an_unexpected_failure_before_the_output_tail_fails_the_gate`.
- **Stale pass, left.** `gate.rs:110–112,159–174,538–540` and `delegation/service/commands/pull_request.rs:91`. Rerun a passed commit with the verdict directory readable but unwritable. The rerun fails, replacing the verdict fails, and the host logs a warning then removes the active entry. The next PR request sees the old pass. Invalidate the previous verdict durably before running and refuse the rerun if that fails.
- **Wrong queue order, left.** `gate.rs:101–112`. While A runs, B and C enter in order. If C's spawned task is polled first it takes the next mutex slot before B. Even in order, C's reported count stays at two after A finishes. Reserve order at insertion, use a FIFO worker and derive the count from remaining predecessors.

## Triggers and restoration

- **Security, fixed in 8e7d1024.** `pull_request_comments/inbox.rs:124,212–216`, `delegation/store/triggers.rs:249–258` and `triggers.rs:299`. An external check name appeared unquoted in the opening instructions via `run.line()` despite quoting in the request. Quote each line there too. Filter `the_leader_is_told_what_happened_and_to_keep_it_on_the_machine`.
- **Wrong commit, fixed in defaa821.** `triggers.rs:171,222` and `crates/vcs/src/github/fix.rs:40–50`. Push B between noticing check X on A and reading logs for X. The log for B used to go into a request describing A and drafting against A. Skip that snapshot on a mismatched head. Filter `a_check_read_on_a_newer_commit_waits_for_the_next_inbox_refresh`.
- **Duplicate work, left.** `triggers.rs:105–117,171–186`, `pull_request_comments.rs:451–511` and `delegation/store/triggers.rs:236–248,531–590`. While a detached trigger awaits logs, the user sends the pending check to an agent and the inbox saves the handoff. The transaction rechecks the old list against trigger history alone, so it still queues that work. Revalidate pending events against the saved inbox in that transaction.
- **Security, left.** `restore.rs:245–261,438–455,540`, `delegation/app.rs:310–320` and `delegation/store/triggers.rs:334–349`. A trigger leader without a parent exits before learning a conversation. Restart permits a fresh launch with no issue, opener or conversation. The host cannot recover the original run from those fields and omits confinement. Pass the old record's run binding through preparation and registration independently of conversation discovery.
- **Restore refused, left.** `restore.rs:286–293,516–525` and `delegation/store/sessions.rs:73–79`. Bring back an opener, restart that replacement, then bring back its still-interrupted child. Only the first replacement is consulted. It has ended, so registration refuses the child even though the second is live. Follow the replacement chain and order a batch by the latest opener.
- **Lost restore action, left.** `restore.rs:147–182,373–382,413–427`, `watch/sessions.rs:200`. A window can offer a missing old-generation terminal before the delegation watcher records the interruption. Bring Back and Let Go only act on recorded interruptions. An immediate click can succeed with nothing done. Reconcile chosen ids before acting or explicitly return a retryable error.

## Files read whole

- `gate.rs`, `gate/tests.rs`, `gate_cli.rs`, `../tests/integration/gate.rs`
- `triggers.rs`, `triggers_tests.rs`, `delegation/store/triggers.rs`, `delegation/store/triggers_tests.rs`, `restore.rs`
