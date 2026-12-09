# Consult opener when supervised sessions get stuck

Status: Accepted

## Context

When supervised workers and project task leaders hit operational trouble or a
choice inside their task — a database schema version bump, a profile
substitution, an unreadable state file, a worktree or procedural choice — they
paused to ask the user directly even when the session that opened them or queued
their task already knew the answer or had already fixed the cause. Meanwhile,
when a supervised worker stopped to wait on the user, its supervisor received
only `"The worker waits on the user"` without the question or choices, and had
no way to tell when a worker stopped without reporting because Tsumugi's MCP
server never connected or mismatched the host.

Orca coordinates multi-agent work through the same channel as completion
reports: a worker's report, question, or unexpected stop wakes its coordinating
session, which answers what belongs to the task and escalates to the user only
what needs the user's own decision.

Tsumugi already routes task completion reports to the session that queued a
task — following a requester bot to its current Home Chat when the original
Home Chat ended
(`20261207-tell-the-session-that-queued-a-task-how-it-ended-from-the-work-host-and-follow-its-bot-to-the-bot-s-current-home-chat.md`) —
tracks open structured questions through hooks and transcripts
(`20261115-learn-what-a-session-asks-and-does-from-the-hooks-its-agent-runs-and-draw-its-console-from-its-terminal-alone.md`),
and judges on the work host whether an ended turn waits for the user's reply or
stands idle
(`20261206-judge-on-the-work-host-whether-a-turn-that-ended-waits-for-the-user-s-reply.md`).

## Decision

Consulting the opener is controlled by a workspace-wide delegation setting
(`[delegation] ask_opener = true` in `settings.toml`, toggled in the Leader
settings pane). Supervision runs outside projects and bots as well — standalone
repository sessions, scratch sessions, `>leader` mode, and project tasks with
no bot — and a single project task can involve up to three sessions with
different bot identities (a requester bot, a leader bot or none, and a non-bot
worker). Placing the toggle beside `[delegation] enabled` covers every
supervised session and task leader without a SQLite schema migration or a wire
protocol break.

A dedicated MCP tool, `ask_opener`, lets a supervised worker or a task leader
with a requester send a structured question (with optional choices) to the
session above it:

- For a supervised worker, `ask_opener` routes to its supervisor. For a task
  leader, it routes to the session currently holding the task's requester
  notices, following a requester bot to its current running Home Chat if the
  original Home Chat has ended, and wakes a hibernated recipient before
  delivering.
- It refuses empty questions as invalid, and refuses telling the caller to ask
  the user directly when `ask_opener` is disabled in settings, when no session
  supervises the caller or requested its task, or when the opener or requester
  has ended with no running Home Chat.
- It delivers a worker message (`worker_question`) carrying the task label
  (when from a task leader), who asked and its session code, the question, any
  options, and instructions to answer via `send` or ask the user (naming who
  asked and the original question and choices) and `send` their answer back.
- It marks a supervised worker's worker event as `"asking"` until the worker
  resumes work, so ending a turn immediately after `ask_opener` (as Antigravity
  sessions do to wait for messages) does not emit a spurious `"turn_ended"`
  stop notice. It leaves a task requester's completion report flag unsettled so
  a leader can consult multiple times before calling `report_done`.

A session waiting on its opener stands idle rather than waiting on the user.
Blocking in `wait` already puts a session in `Awaiting` (`Idle`); in addition,
reply judgment treats a turn that called `ask_opener` without a subsequent
`await_reply` as not awaiting the user's reply even if its text ends with a
question mark, so an Antigravity worker or task leader stands `Idle` and keeps
its project task `Running`.

When `ask_opener` is enabled, prompts for supervised workers, task leaders, and
delegation instructions draw a consistent boundary: sessions consult their
opener via `ask_opener` for task-scoped technical judgments, operational,
environment, tool, database, worktree, or profile trouble, and procedural
choices, and ask the user directly only for product decisions (major
specification or ADR changes), external or irreversible operations, consent to
merge into `main`, or what the opener told them to ask the user. Openers
receiving `worker_question` answer via `send` when they can, or escalate to the
user naming who asked and what they asked and `send` the user's answer back.
When `ask_opener` is disabled, prompts omit consult-opener guidance so sessions
ask the user directly as before.

When a supervised worker enters `Waiting` on the user anyway, its
`worker_stopped` (`event: waiting`) notice includes the pending structured
question and options (from hook state or the transcript's open question tool
call across Claude Code, Antigravity, and Codex), or when no structured
question is present — such as a permission dialog or terminal TUI prompt — the
trailing visible lines on its terminal screen. Permission prompts remain
answered by the user in the console.

To surface MCP failures instead of silent stops:

- For per-session MCP unavailability on a healthy host store, the work host
  tracks in memory which sessions started during this host run, which
  authenticated any non-hook MCP command (such as startup context fetch), which
  failed the delegation socket's protocol version check (mapping the peeked
  credential back to its session), and which run as generic command sessions.
  When a supervised worker stops without usable MCP under those rules,
  `worker_stopped` appends an explicit `mcp: unavailable` reason. Restricting
  "never connected" to sessions started during the current host run (plus
  command sessions) avoids false positives for already-running sessions across
  a host restart without bumping the SQLite schema.
- When the work host's SQLite store itself mismatches `SCHEMA_VERSION`
  (`Unsupported`), no session can read or write delegation messages; the MCP
  bridge enriches `Unsupported` errors so the agent immediately knows Tsumugi's
  MCP store is unavailable across all sessions until the host/database mismatch
  is resolved, and tells the user once instead of retrying MCP calls.

## Alternatives considered

- Put `ask_opener` on each project. Supervision outside projects (standalone
  repository sessions, scratch sessions, `>leader` mode) would have no setting,
  and adding a column and project payload field would require a SQLite schema
  migration and wire protocol version bump.
- Put `ask_opener` on each bot. Supervised workers rarely carry a `bot_id`,
  project tasks can run with `bot: "none"`, and a requester bot and leader bot
  in the same task could disagree on the flag; it would likewise force a schema
  migration and wire protocol bump.
- Have sessions use plain `send` without `ask_opener`. Callers would have to
  resolve whether an opener still lives or follow a requester bot to a switched
  Home Chat themselves, ending a turn after asking on Antigravity would fire a
  spurious `turn_ended` stop notice, and reply judgment could mark a prose
  question as waiting on the user.
- Persist per-session MCP connection state in SQLite. Recording connection
  health in `state.sqlite3` would force a `SCHEMA_VERSION` bump, causing the
  very live host/CLI mismatch that interrupts active sessions during upgrades.

## Consequences

- Supervised workers and task leaders take operational blockers and task-scoped
  questions to their opener or requester first, waking it over the worker
  message channel while standing `Idle` so user-attention badges stay quiet.
- Product decisions, external or irreversible operations, consent to merge into
  `main`, and terminal permission dialogs stay directly with the user, and
  openers can escalate any worker question to the user and relay the answer
  back via `send`.
- Turning `[delegation] ask_opener` off restores direct-to-user questioning in
  both tool behavior and session prompts without restarting sessions or
  migrating data.
- Supervisors see the exact question and choices (or visible terminal lines)
  whenever a supervised worker waits on the user, and see an explicit
  `mcp: unavailable` diagnostic when a stopped worker could not reach Tsumugi's
  MCP server.
