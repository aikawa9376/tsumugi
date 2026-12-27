# Catch Up

Catch Up is a snapshot of one selected work host. It brings together the
sessions that currently need the user's answer and the work that has happened
since the host's last acknowledged snapshot. Both are grouped by project where
the host can establish one.

Current questions go to the live session and are offered even after
acknowledgment. A start the [usage guard](resource-limits.md#usage-left) holds
until you choose is one of them, and leads to the issue or the session it
belongs to. The activity includes new local issues, including project
tasks, project tasks that completed or failed, standalone session failures
and linked pull requests the host observed entering review readiness. Each
event says when it happened or was observed. The snapshot also says how the
work currently stands, so a failed task that later finished can show both
events with its latest state. Issues and tasks carry their existing
destinations. Pull requests carry their observed link and the freshness of
their last observation. The [reports](schedules.md#reports) scheduled runs
wrote since the checkpoint come with their project, apart from the events, and
open to be read without leaving a mark.

After a [Home Chat switch](bots.md#switching-a-home-chat), the project's
ordinary activity includes the previous reply if it was written since the
last acknowledgment. It leaves when acknowledged or when the new chat
answers. Another tidy cannot bring an acknowledged reply back. From the
full reply you can open the ended session's summary and choose whether
to resume the conversation.

A task that [an event started](event-triggers.md) also shows that event, the
pull request to open and, once the task ended, what the bot reported.

Pending [lesson candidates](lessons.md) come with their project, like current
questions: they are offered until they are approved or dismissed, whatever was
acknowledged, and each can be settled from Catch Up.

Reviewing a snapshot leaves the checkpoint in place. An explicit
acknowledgment covers that snapshot's upper boundary and is shared by the
windows and devices of the work host. Later activity remains available for
the next review, and an older acknowledgment leaves a newer checkpoint in
place.

A report leaves Catch Up when it is acknowledged, as an event does, and stays in
its project's details. One discarded since, because newer ones took its place,
is no longer listed.

The host states when coverage began and through which boundary it has
discarded unacknowledged history, if any. An empty snapshot is a successful
read. Read and acknowledgment failures are reported to the client. Catch Up
uses the facts the host already observes and consults no external service to
read a snapshot.

Open Catch Up from the desktop Session menu or from Overview on Android. The
view names the selected work machine and dates the snapshot, its coverage
period and any missing history. It keeps the last fetched snapshot while the
connection is down. Refresh to review current activity after reconnecting.
Acknowledgment is available for a current snapshot and covers all projects
on the selected host.

Questions open the existing conversation. Issues and project tasks open
their details even when hidden from the lists. Pull requests use the link the
host observed. A standalone failure stays visible if its session has ended, and
opens [its summary](sessions.md#an-ended-session) then.
Acknowledgment leaves notices, session and issue read state, and current
questions in place.

See [keyboard shortcuts](reference/keys.md) for the desktop controls.

## Tests

- `catch_up_dates_the_review_period_without_rewriting_it_for_an_older_acknowledgment`
- `catch_up_migrates_an_existing_checkpoint_without_inventing_its_confirmation_time`
- `catch_up_checks_the_ask_connections_exact_capability_before_journaling`
- `catch_up_reads_only_on_the_supported_connection_it_started_on`
- `catch_up_checks_the_actual_asks_welcome_and_exact_capability`
- `catch_up_preserves_the_selected_host_and_opens_the_live_session_by_id`
- `catch_up_opens_a_hidden_done_task_by_id_from_the_keyboard`
- `catch_up_initial_unsupported_empty_and_failed_reads_have_distinct_states`
- `catch_up_acknowledges_only_the_displayed_boundary_and_retains_questions`
- `catch_up_keeps_its_cache_and_rejects_an_ack_from_a_lost_connection`
- `catch_up_reopens_offline_with_the_cached_snapshot_for_the_same_environment`
- `catch_up_rejects_a_confirmation_from_an_older_rendered_snapshot`
- `confirmationUsesOnlyTheDisplayedBoundaryAndPreservesQuestions`
- `disconnectionRetainsTheSnapshotAndRequiresRefreshBeforeAnotherAcknowledgment`
- `anEarlierRenderedBoundaryCannotConfirmANewerSnapshot`
- `unsupportedEmptyAndFailedReadsStayDistinct`
- `routesAnIssueByIdAndAQuestionToTheConversationPage`
- `catch_up_lists_an_unread_report_until_it_is_acknowledged`
- `catch_up_opens_a_report_from_the_keyboard`
- `an_acknowledged_report_leaves_catch_up`
- `catch_up_names_a_failed_session_by_the_code_it_keeps_once_it_ended`
- `catch_up_opens_the_summary_of_a_failed_session_that_ended`
- `routesASessionThatEndedToItsSummary`
- `catch_up_lists_a_lesson_and_opens_it_to_edit`
- `an_approved_lesson_leaves_catch_up`
- `lessonsSettleFromCatchUpAndLeaveTheList`

Failed CI checks appear alongside activity as live pull request feedback.
Open them to review and send a repair request. Acknowledging activity does
not dismiss a failure or answer a session question.
