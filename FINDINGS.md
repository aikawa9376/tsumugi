# Host watch and bot fault hunt

Source review against 64552314. Paths below are under `crates/host/src` unless qualified.
No builds, tests, live host or database inspection. The 1.1 GB RSS report is
context. Source alone cannot apportion it among live data and allocator overhead.

## Findings

- **Retained history, left.** `watch/conversation.rs:61,82,443–491` keeps a reader even with zero windows for every unrested delegated session with usage limits or a budget and a transcript. A long-lived Codex session continues accumulating messages through `refresh_stats` → `refresh` → `found` (`crates/agents/src/codex/transcript.rs:93,104,496`, `links/conversation.rs:237,373`). Claude's own read also feeds its collector (`claude/transcript.rs:47–63`). Only loss of eligibility or a key change drops the reader. No message count or total byte bound. Give stats-only watches a metrics-only reader, switching to a full reader on demand.
- **Retained history, left.** Open an all-ports view in A, read many conversations in B, then close B. `work.rs:814,1229,1421` considers every session in sight solely for ports, so shared work still holds each full transcript, including sessions subsequently removed from the listing. A window switching from conversations to all ports can also keep its own copies. This lasts until all-ports is left and pruning runs. Keep ports separately or clear unrequested details while preserving current port targets and client patch consistency. See `watch/processes.rs:86–116` and `crates/core/src/details/panel/sight.rs:118`.
- **Idle allocation, fixed in 9e666921.** `watch/conversation.rs:188,207,254,305` copied all messages for question checks even on unchanged two-second polls of working or done sessions (`crates/agents/src/links.rs:266`). `questions.rs:130` consumes those messages only in a live input wait. Skip the copy outside that wait and still clear the question. Test filter `checking_for_questions_only_copies_messages_while_waiting_for_input`.
- **Cache growth, left.** `watch/commands.rs:17,66–85` keeps each agent and home for the life of the watcher. `crates/agents/src/commands.rs:29–65` keeps the commands for every directory ever requested, including deleted worktrees. The 60-second TTL controls re-probing only. Bound settled entries by recency across homes and directories while retaining in-flight probes.

## Retention notes

- `work.rs:75,595–692,777–821,901,1178` keeps shared work plus one copy per connected window. A tail limits the initial delivery only. It grows from the held start as messages arrive. Shared work takes the full transcript. Selected sessions, console questions or suggestions can keep it after the conversation view closes. The ordinary release path is a changed sight or disconnect. `Work::common` also clones all details and tree data before discarding sessions, repositories, task usage, marks and entries on a new connection, causing transient allocations. Clone just the common fields.
- Tokio watch senders hold the latest value only. Seen and input maps cover connected windows and their reported targets. `work/session_questions.rs:30–108` rebuilds one entry per supported input wait for capable subscribers and the last such disconnect clears it. History, redraw, job and quit channels are unbounded until drained. Redraws are handled serially with a 300 ms read timeout apiece (`watch/dialog.rs:17–40`).
- `watch/conversation.rs` flushes pending stats by delegation id every ten seconds or sooner. Quoted codes and picture paths follow a reader's last full transcript. Image headers clear at 512 per reader. Shared thumbnails prune on refresh above twice the current file count plus 64 (`pictures.rs:39–56`). The hourly 100 MiB picture prune is on disk and exempts active paths.

## Files read in full under `crates/host/src`

- `questions.rs`
- `questions/antigravity.rs`
- `questions/codex.rs`
- `questions/form.rs`
- `watch.rs`
- `watch/commands.rs`
- `watch/conversation.rs`
- `watch/dialog.rs`
- `watch/history.rs`
- `watch/processes.rs`
- `watch/session_questions.rs`
- `work.rs`
- `work/session_questions.rs`
