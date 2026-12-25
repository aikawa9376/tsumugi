# Event triggers

A trigger has a [bot](bots.md) of a project look into something that happened
outside, while you are away, and leaves the result in [Catch Up](catch-up.md).
The events are a review comment on a pull request and a check that failed on
one. Every trigger is off until you turn it on, and a project without one is
not touched.

## Setting one

A bot's sheet on the desktop and its editor on Android list the events under
**GitHub events**. For each you turn it on or off and choose:

- what the bot does: **Investigate only**, the default, or **Draft a fix**;
- how long the trigger rests after a run before the next one, 30 minutes
  unless you choose otherwise.

One bot of a project answers one event: turning it on in another bot's
settings moves it there. Turning it off keeps its choices. Deleting the bot
removes its triggers. An archived project starts nothing.

## What starts a run

The work host uses what it already reads of the pull requests whose branch is
checked out on the work machine, for the
[review inbox](review.md), and asks GitHub no more often for a trigger. An
event belongs to the projects the pull request belongs to there.

- A review comment counts when it is a review or a comment on a line, is not
  yours, is not resolved, and was written by someone who can write to the
  repository or by an app. Others' comments stay in the inbox for you.
- A failed check counts by its name on the commit the pull request ends at. The
  same check failing again on the same commit is the same event.
- What the review inbox held when you turned the trigger on starts nothing, nor
  does what you handed to an agent yourself.

An event starts one run, across restarts of the work host too. While a run of
the trigger is unfinished, or the trigger rests, later events wait, and those
still standing afterwards start one run together for each pull request. The
events stay in the inbox either way.

A run is a [task](projects.md#tasks) of the project, led by the bot, and waits
in the queue as any other, held by the same limits and the
[usage guard](resource-limits.md#usage-left).

## What a run may do

- **Investigate only**: every session of the run is read-only and gets no
  worktree. It reports the cause and how it would be fixed.
- **Draft a fix**: the run may also change a worktree of its own, made from the
  commit the pull request ends at, or from where its branch stands on the work
  machine when that commit is not there. The fix stays there, on a local
  branch, for you to take in.

Neither publishes anything. The work host refuses every session of a run to
merge into a main checkout, to open a pull request, to run a
[gate](gate.md), to file or start other tasks, to use the browser and to write
to sessions outside the run. It starts them without a sign-in for `gh` or a way
for `git` to reach a remote in their environment, and without the bot's
connectors and the MCP servers kept on the work host. Claude Code is started
without the servers of its own configuration too; another agent keeps those,
including those in global plugins.

The launcher for work-host MCP servers refuses a session the host identifies
as part of a run, even through a global plugin. If the session token is missing
or the host cannot answer, it refuses only in the restricted environment of
a run. Ordinary sessions and manual launches still work with an older host.

A run has the user's rights on the work machine otherwise: this keeps an agent
from publishing unasked, and is no sandbox against a program that sets out to.

This holds for a session of a run as long as it lives, also when you step in or
resume it. A draft goes on from the pull request's own commits, so take its
branch into the pull request's, by hand or with a session of your own.

What a review or a log says is handed to the bot as quoted material. For a
failed check the run gets the end of its log, read once as it starts.

## The result

The bot ends a run with a report. The run's sessions then close, unless you
wrote to the leading one since or it waits for you. One that ends its turn
without a report is closed after 15 minutes when you never wrote to it. Catch
Up shows the task as completed or failed with the event, the pull request's
address, the names of the checks and the report, or says that there was none.
A run that needs you shows as a question, as any session does.

## Tests

- `a_trigger_is_off_until_it_is_turned_on`
- `a_project_without_a_trigger_starts_nothing`
- `the_same_event_starts_one_run_across_restarts`
- `a_check_failing_again_on_the_same_commit_is_the_same_event`
- `events_wait_while_the_trigger_rests_and_then_start_one_run`
- `events_wait_while_a_run_is_unfinished`
- `what_stood_before_a_trigger_was_turned_on_starts_nothing`
- `one_bot_answers_an_event_and_deleting_it_removes_the_trigger`
- `an_archived_project_starts_nothing`
- `only_comments_of_those_who_can_write_count_as_events`
- `a_resolved_comment_and_an_approval_without_words_are_no_events`
- `a_session_of_a_run_is_refused_whatever_would_deliver_its_work`
- `an_investigation_opens_only_read_only_sessions`
- `a_draft_is_written_only_in_the_runs_own_folder`
- `a_run_binds_its_leader_its_workers_and_a_resumed_session_and_no_other`
- `every_start_and_resume_of_a_run_is_held_to_it_and_the_users_own_is_not`
- `a_bound_session_starts_without_credentials_or_servers`
- `a_run_reports_to_catch_up_with_its_pull_request_and_checks`
- `a_run_that_reported_is_closed_unless_the_user_wrote_to_it`
- `a_run_that_reports_nothing_is_closed_after_a_while_and_never_one_the_user_steers`
- `a_run_reported_as_failed_fails_its_task_once_and_starts_over_without_the_report`
- `what_others_wrote_reaches_the_bot_quoted`
- `a_session_of_a_run_writes_only_to_the_sessions_of_its_run`
- `a_database_from_before_triggers_gains_them`
- `events_are_offered_only_where_the_work_host_starts_a_bot_on_them`
- `a_trigger_is_shown_and_asked_for_by_the_ids_it_is_offered_under`
- `a_task_an_event_started_carries_where_it_happened_and_what_was_found`
- `eventsAreOfferedOnlyWhereTheWorkMachineStartsABotOnThemAndAChangeKeepsTheRest`
- `aTaskAnEventStartedOpensItselfAndItsPullRequestSeparately`
