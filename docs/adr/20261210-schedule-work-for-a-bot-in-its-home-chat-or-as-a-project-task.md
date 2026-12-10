# Schedule work for a bot in its Home Chat or as a project task

Status: Accepted

## Context

A schedule can wake an existing session or queue work in a directory. Neither
address follows a bot across Home Chat restarts or gives the work to the bot
as a task of its project. The nightly tidy already schedules a bot's memory
maintenance.

## Decision

A schedule can address a bot and choose whether to wake its Home Chat or queue
a project task led by the bot. A Home Chat run follows the same held-tick rule
as a session schedule, and a task follows the same single unfinished request
rule as a directory schedule. Scheduled work follows the bot's ordinary
memory policy and keeps durable findings in its journal for the nightly tidy.

## Alternatives considered

- Address the current Home Chat session. A resumed or replaced Home Chat can
  leave a schedule pointing to a session that has ended.
- Queue all bot runs as project tasks. Recurring work that belongs in the
  ongoing conversation would lose that context.

## Consequences

- The bot supplies the work's home or project, and the bot's launch applies
  to its Home Chat and task leader.
- A Home Chat run can open the chat and wait for it to be ready. An agent that
  needs a prompt to start a conversation can receive a scheduled run at its
  input. A project task can choose its worker profile.
- Deleting the bot removes the schedules addressed to it. Work already queued
  remains in its project.
