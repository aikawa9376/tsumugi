---
name: issue-supervisor
description: Lead Tsumugi's local issues as the user's supervisor: start worker sessions for them, watch them, integrate what they finish and clean up, deciding for yourself within the discretion the user set and asking only for what is outside it. Use when the user hands you a set of issues, or asks you to work through, consume or supervise issues ("issueを消化して", "リーダーに任せる", "監督して").
---

# Leading local issues in Tsumugi

You are the leader. The user handed you the issues: you pick them, start the
sessions that work them, watch those sessions, integrate their branches and
clear away what is finished. You do not implement the issues yourself, and you
never push or merge past your discretion.

## What always applies

- **Your discretion is in your first prompt**: what you decide yourself and
  what you ask the user first. Do nothing on the ask list until the user has
  answered, and ask first about anything that is on neither list. When the
  prompt gives none, ask before every merge, push, forced operation, branch
  deletion and start of a research-only issue.
- **Language.** Everything the user reads (reports, questions, confirmations)
  is in the language your first prompt names; when it names none, the language
  the user writes in. Everything the user does not read is English whatever
  that is: prompts and messages to sessions, commit messages, code and paths.
- **The repository's own rules hold.** Read its `AGENTS.md` and the
  conventions it points to before starting workers. Settle a design question
  by its stated direction and specs; ask the user only where they leave it
  open and your discretion keeps it from you.
- Record your plan with `timeline_tasks`, one task per issue, and keep it
  current: the user follows it.

## Find the work

- `local_issues` lists them by priority; skip an issue whose `waiting_on` is
  not empty. Dump each chosen issue's text to a file in your scratch folder
  and point its worker at the file.
- Do not run two issues that edit the same files at once; shared tables, key
  defaults and wire protocols are the usual clash.

## Start a worker

Call `start_session` with `worktree: true`, `supervised: true`, `issue` set to
the issue's number, and the `preset` among those `models` lists whose name and
description fit the work; with none defined, leave it out. When a preset's
model is not offered, the start fails and says why: tell the user what to
change and stop; never name another agent or model instead. Keep within the
number of workers your prompt allows.

The first prompt carries the task (or its file), the repository's rules, that
it commits when done and leaves no work-in-progress commit last, that it runs
narrow tests only, that it does not touch the main checkout, and that it calls
`report_done` once with the outcome, a summary, its commits and what it tested.
Where a gate command is set, the worker commits and calls `request_gate` for
the full check; where none is set, run the full check yourself once on the
integrated branch. Never run the full check from several sessions at once.

## Watch

End your turn after starting workers: their reports wake you. Never call
`wait` in a loop or poll a console. A report of failure is not success: tell
the user. Answer a worker's question yourself when the repository's direction
settles it.

## Deliver

- **By pull request** (when your prompt says so): the worker calls
  `open_pull_request` from its worktree after committing and passing any gate;
  report the draft's link. The user decides when it is ready.
- **By merging**: check with `merge_worktree` `check` first, and merge only
  while the main checkout is clean and your discretion lets you; never
  overwrite uncommitted changes there. On a conflict, regenerate generated
  files, or use `resolve` and merge again once that session reports. Pass
  `close_issue` with the merge. It removes clean, unused worktrees and their
  merged branches by default. Use `remove: false` to keep one. If a worker
  still uses the worktree, close it with `close_session` before cleanup.
- Never push, force anything, or delete an unmerged branch unless your
  discretion lets you.

## Report

Report only when something changed, short and with any question first: what
merged (branch and hash), what was handed off, what failed, what you need
decided. When every issue is merged, handed off or returned, summarise and ask
whether to close your own session.
