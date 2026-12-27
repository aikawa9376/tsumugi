# Delegation fault hunt

Paths are relative to crates/host/src/delegation/. The brief forbids builds and tests. Regression tests below have been inspected only.

## Findings

- **Fixed in e7dcabc6, user-visible** — service/watcher.rs:109–134. A terminal attached after the daemon snapshot but before reading SQLite looked missing in its own generation. The watcher ended its live record, so it could no longer authenticate or receive messages. Read records before requesting the terminal list. Filter `an_attachment_after_the_terminal_snapshot_is_not_judged_by_it`.
- **Open, duplicate delivery** — service/watcher.rs:546–556 and bridge.rs:1117–1134. Codex queue and Claude channel read a pending message and acknowledge it after an asynchronous handoff. In between, service/stopping.rs:301 or service/commands.rs:1300 can take the same message for a stop hook or wait. Both transports send it. The per-session JoinSet only excludes a second watcher task. Coordinate all consumers with a shared reservation and release on known failure. Codex also retries uncertain results such as a queue timeout after acceptance (../../agents/src/delivery.rs under crates). This needs a decision about ambiguous receipts.
- **Open, lost messages** — service/stopping.rs:300–308, store/workers.rs:388–402, protocol.rs:1313,1324. Two individually accepted 600 KiB plain-text messages fit separate requests. A stop hook takes and commits both, joins them and writes one reply. The caller rejects the frame over 1 MiB. Bound the encoded response before committing the batch, leaving excess messages queued. Reserve room for envelopes on a single send too.
- **Open, lost messages on sleep** — store/sessions.rs:403–428,470–500 and store/messages.rs:186. Send commits to a live idle session. Before pickup, ../hibernation.rs:149–159 marks it ended and stops its program. Waking it transfers supervision and tasks to another id, leaving the unread message on the ended record. The wake-on-send path only covers a recipient already asleep. Transfer pending deliveries at wake and coordinate outstanding acknowledgements with sleep.
- **Open, host memory leak** — service/stopping.rs:46–52 and reach.rs:57–67. Each new session that reaches MCP and uses a stop hook leaves its id and reminder state for the lifetime of the host. Both collections only insert. Prune ended ids during the watcher sweep, respecting the process-wide scope of reach across environments.
- **Open, waste** — service/serve.rs:330–343 and store/messages.rs:93–101. Each channel receipt loads and decodes the entire incoming and outgoing history just to check one recipient, then updates one row. Use an indexed id and recipient lookup in the store while preserving wrong-recipient refusal and idempotent acknowledgements.


## Whole files read under crates/host/src/delegation/

- app.rs
- awaiting.rs
- budget.rs
- reach.rs
- service.rs
- service/fixtures.rs
- service/serve.rs
- service/stopping.rs
- service/watcher.rs
- service/watcher/tests.rs
- store.rs
- store/budget.rs
- store/held_starts.rs
- store/messages.rs
- store/questions.rs
- store/reports.rs
- store/reports/tests.rs
- store/sessions.rs
- store/terminals.rs
- store/workers.rs
