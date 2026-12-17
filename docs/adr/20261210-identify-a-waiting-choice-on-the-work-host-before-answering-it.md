# Identify a waiting choice on the work host before answering it

Status: Accepted

## Context

The phone can show the options in a conversation while the agent's terminal
is already holding a different dialog. Some choices belong to the terminal
interface itself and leave no record in the conversation.

| Agent | Structured source | Coverage of this change |
| --- | --- | --- |
| Claude Code | `AskUserQuestion` in the conversation and the existing pre/post-tool hooks. | Use both sources and retain the current single and multiple choice and free-text replies. |
| Codex | The [0.175.0 turn loop](https://github.com/openai/codex/blob/rust-v0.175.0/codex-rs/core/src/stream_events_utils.rs) records a function call before dispatch, and the [rollout policy](https://github.com/openai/codex/blob/rust-v0.175.0/codex-rs/rollout/src/policy.rs) retains calls and outputs. The app server also emits [`item/tool/requestUserInput`](https://developers.openai.com/codex/app-server#toolrequestuserinput) to the process running the TUI. The [tool registry](https://github.com/openai/codex/blob/rust-v0.175.0/codex-rs/core/src/tools/registry.rs) runs pre-tool and successful post-tool hooks for this function call. Tsumugi's Codex tool hooks currently match patches only, and hooks require user trust. | Use the rollout for `request_user_input` choice questions and verify each page before sending its answer. Leave text-only prompts and unfamiliar layouts at the window. Recognize the local rate-limit picker from its screen. |
| OpenCode | The [v1 question schema](https://github.com/anomalyco/opencode/blob/dev/packages/schema/src/v1/question.ts) defines asked, replied and rejected events with session and request IDs. The `question` tool call is in the conversation with its answers. In the v1.19.6 source the TUI dialog takes number keys, arrows and Enter, tabs between questions and ends several with a Confirm tab, but only its source was read. | The conversation shows the question. Answering is deferred until its keys and the screen that identifies its dialog are checked against a running OpenCode, or the plugin or server API can deliver and resolve the matched request. |
| Pi | [Extension UI requests](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/rpc-extension-ui.md) are structured in RPC mode. Pi has no built-in question tool. Extensions in TUI mode can explicitly report their own calls to `ctx.ui`. | None: there is no question to show. Deferred until there is a reporting extension or a connection that owns the RPC requests. |
| Antigravity CLI | The [SDK](https://antigravity.google/docs/sdk/tools/) exposes a structured `ASK_QUESTION` tool. In `agy` 1.5.31 the transcript holds the call, with its questions and options, as soon as the dialog opens, and the answers as `A1: …` lines once it is answered or skipped. The dialog numbers its options and a write-in row, and takes the number keys at once; no hook reports it. | Use the transcript call and verify each page of the dialog on the screen before pressing its keys. Single and multiple choice, words of one's own and several questions are answered. |
| Cursor CLI | The documented lifecycle hooks do not establish coverage for every question. The [CLI question hook report](https://forum.cursor.com/t/cursor-cli-askquestion-tool-skips-pretooluse-and-posttooluse-hooks/161836) shows missing events, and a usable pending record in the transcript has not been verified. | Deferred. No question call with a verified shape has been seen. |

## Decision

The work host identifies the active question and publishes its choices in the
session's details, tied to the wait that an answer must name. Agent hooks,
plugins and conversation records take priority. For a known terminal-only
dialog, the host may read the matching dialog's visible region when its
layout identifies the entire question unambiguously.

Each agent can provide an answer adapter. Before using it, the host checks
that the same question is still active, validates the choices against it and
takes its wait once. A client that predates the question details retains the
existing Claude Code conversation and answer formats.

## Alternatives considered

- Read all numbered prompts from the terminal. An ordinary transcript may
  contain identical rows, and different prompts assign different actions
  to the same keys.
- Let the phone infer the active question from the transcript or press raw
  keys. Only the host can check the live terminal and reserve the wait.
- Replace the agents' terminal interfaces with API clients. This would give
  a client structured requests for some agents and lose the terminal-only
  dialogs that motivated the change.

## Consequences

- An unknown or incomplete dialog can still be answered at a window.
- An adapter can add a structured source without changing the phone's choice
  interface. A screen-only fallback needs evidence for both its layout and
  its controls.
- Codex's [rate-limit picker](https://github.com/openai/codex/blob/rust-v0.175.0/codex-rs/tui/src/chatwidget/rate_limits.rs)
  uses the standard [list selection view](https://github.com/openai/codex/blob/rust-v0.175.0/codex-rs/tui/src/bottom_pane/list_selection_view.rs).
  Its automatic shortcuts accept immediately, Enter accepts the selected
  row and Escape goes back. The [tool question view](https://github.com/openai/codex/blob/rust-v0.175.0/codex-rs/tui/src/bottom_pane/request_user_input/mod.rs)
  uses arrows and Enter, with a separate notes field. Escape can interrupt
  the tool question, so the phone does not use it for that view.
