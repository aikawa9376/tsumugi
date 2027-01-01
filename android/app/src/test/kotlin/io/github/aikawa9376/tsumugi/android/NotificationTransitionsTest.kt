package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.PendingPermission
import io.github.aikawa9376.tsumugi.core.PendingQuestion
import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry
import org.junit.Assert.assertEquals
import org.junit.Test

class NotificationTransitionsTest {
    @Test
    fun an_auto_nudge_limit_alerts_once_without_a_reply_prompt() {
        listing(working)
        val stopped = working.copy(state = "idle", autoNudgeNotice = 4uL)
        assertEquals("Auto-nudge limit reached", listing(stopped).single().status)
        assertEquals(emptyList<SessionAlert>(), listing(stopped))
    }

    private val tracker = NotificationTransitions("work")
    private val working = session("working")
    private val permission = session("waiting", Prompt.AtWindow("permission prompt"), 1uL)
    private val granted = session(
        "waiting", Prompt.Permission(1uL, PendingPermission(5uL, "Bash", "ls", "", false, false)), 1uL,
    )
    private val input = session("waiting", Prompt.AtWindow("waiting for input"), 2uL)
    private val question = session("waiting", Prompt.Question(2uL, emptyList()), 2uL)
    private val reply = session("done", Prompt.Reply(3uL), 3uL)
    private val done = session("done")
    private val reported = session("done", Prompt.Message)

    @Test
    fun a_reply_keeps_the_bot_id_for_its_large_icon() {
        listing(working)
        assertEquals("bot", listing(reply.copy(botId = "bot")).single().botId)
    }

    @Test
    fun dismissing_a_reply_clears_its_notification_without_announcing_another_turn() {
        listing(working)
        listing(reply)
        val cleared = mutableListOf<SessionKey>()
        val alerts = tracker.take("host", listOf(reported), null, everything) { cleared.add(it) }
        assertEquals(emptyList<SessionAlert>(), alerts)
        assertEquals(listOf(SessionKey("work", "session")), cleared)
    }

    @Test
    fun the_first_listing_for_a_work_host_sets_the_baseline_for_notifications() {
        assertEquals(emptyList<SessionAlert>(), listing(permission))
        assertEquals(emptyList<SessionAlert>(), tracker.take("restarted", listOf(reply), null))
    }

    @Test
    fun notifications_follow_permission_question_reply_and_done_transitions() {
        listing(working)
        assertEquals("Waiting for permission", listing(permission).single().status)
        assertEquals("Choice needed", listing(question).single().status)
        listing(working)
        assertEquals("Waiting for permission", listing(granted).single().status)
        listing(working)
        assertEquals("Choice needed", listing(question).single().status)
        assertEquals("Turn finished · Waiting for your reply", listing(reply).single().status)
        assertEquals(emptyList<SessionAlert>(), listing(done))
        assertEquals(emptyList<SessionAlert>(), listing(session("awaiting")))
        assertEquals("Turn finished", listing(done).single().status)
    }

    @Test
    fun a_turn_waiting_for_a_reply_notifies_as_a_question_and_one_that_reported_as_a_turn_ending() {
        val asksOnly = NotificationKinds()
        listing(working, kinds = asksOnly)
        assertEquals("Turn finished · Waiting for your reply", listing(reply, kinds = asksOnly).single().status)
        listing(working, kinds = asksOnly)
        assertEquals(emptyList<SessionAlert>(), listing(reported, kinds = asksOnly))
        listing(working, kinds = asksOnly)
        assertEquals("Turn finished", listing(reported, kinds = NotificationKinds(asks = false, turn = true)).single().status)
    }

    @Test
    fun a_leader_s_turn_waiting_for_a_reply_notifies_as_a_question_and_not_as_a_worker() {
        val workersOnly = NotificationKinds(asks = false, workers = true)
        val leader = testSession(
            "leader", "done", Prompt.Reply(4uL), 4uL, name = "Task",
            parent = testSession("home", name = "Reviewer"), requestedBy = "Reviewer",
        )
        tracker.take("host", listOf(leader.copy(state = "working", prompt = Prompt.Message, wait = null)), null, everything)
        val alert = tracker.take("host", listOf(leader), null, everything).single()
        assertEquals("Turn finished · Waiting for your reply", alert.status)
        tracker.take("host", listOf(leader.copy(state = "working", prompt = Prompt.Message, wait = null)), null, workersOnly)
        assertEquals(emptyList<SessionAlert>(), tracker.take("host", listOf(leader), null, workersOnly))
    }

    @Test
    fun a_report_the_host_later_judges_to_wait_for_a_reply_notifies_once_as_a_question() {
        listing(working)
        assertEquals(1, listing(reported).size)
        assertEquals("Turn finished · Waiting for your reply", listing(reply).single().status)
        assertEquals(emptyList<SessionAlert>(), listing(reply))
    }

    @Test
    fun repeated_listings_and_a_change_in_how_the_same_answer_is_shown_stay_quiet() {
        listing(working)
        assertEquals(1, listing(input).size)
        assertEquals(emptyList<SessionAlert>(), listing(input))
        assertEquals(emptyList<SessionAlert>(), listing(question))
        assertEquals(emptyList<SessionAlert>(), listing(input))
    }

    @Test
    fun an_alert_already_posted_is_updated_quietly_when_its_question_arrives() {
        val read = Prompt.Question(2uL, listOf(
            PendingQuestion(
                "Plan", "Which way?", emptyList(), multiple = false, allowsOwn = true, secrets = emptyList(),
            ),
        ))
        val asking = question.copy(prompt = read)
        // A question that enriches the initial baseline does not alert.
        listing(input)
        assertEquals(emptyList<SessionAlert>(), listing(asking))
        listing(working)
        assertEquals(1, listing(input).size)
        val update = listing(asking).single()
        assertEquals(read, update.question)
        assertEquals("claude", update.agent)
        assertEquals(true, update.update)
        assertEquals(emptyList<SessionAlert>(), listing(asking))
    }

    @Test
    fun a_new_numbered_wait_can_notify_after_a_reconnect() {
        listing(reply)
        assertEquals(emptyList<SessionAlert>(), listing(reply))
        assertEquals(emptyList<SessionAlert>(), listing(done))
        val laterReply = session("done", Prompt.Reply(4uL), 4uL)
        assertEquals(1, listing(laterReply).size)
        assertEquals(emptyList<SessionAlert>(), listing(laterReply))
    }

    @Test
    fun a_selected_foreground_session_stays_quiet_without_deferring_an_alert() {
        listing(working)
        assertEquals(emptyList<SessionAlert>(), listing(permission, SessionKey("work", "session")))
        assertEquals(emptyList<SessionAlert>(), listing(permission))
        listing(working)
        assertEquals(1, listing(permission).size)
    }

    @Test
    fun notification_targets_keep_the_machine_and_session_together() {
        listing(working)
        val alert = listing(permission, SessionKey("other", "session")).single()
        assertEquals(SessionKey("work", "session"), alert.target)
    }

    @Test
    fun only_the_kinds_switched_on_notify_and_a_change_made_while_a_kind_was_off_stays_quiet_later() {
        val asksOnly = NotificationKinds()
        listing(working, kinds = asksOnly)
        assertEquals(emptyList<SessionAlert>(), listing(reported, kinds = asksOnly))
        assertEquals(emptyList<SessionAlert>(), listing(reported, kinds = everything))
        assertEquals(1, listing(permission, kinds = asksOnly).size)
        listing(working, kinds = asksOnly)
        assertEquals(emptyList<SessionAlert>(), listing(permission, kinds = NotificationKinds(asks = false)))
        listing(working)
        assertEquals(1, listing(reported, kinds = NotificationKinds(asks = false, turn = true)).size)
    }

    @Test
    fun a_worker_s_turn_or_failure_notifies_as_its_report_and_its_question_as_any_question() {
        val lead = session("working").copy(session = "lead", name = "Leader")
        fun worker(state: String, prompt: Prompt = Prompt.Unavailable, wait: ULong? = null) =
            session(state, prompt, wait).copy(parent = "lead", parentName = "Leader")
        val reports = NotificationKinds(asks = false, workers = true)
        val others = NotificationKinds(asks = true, turn = true, failed = true)
        tracker.take("host", listOf(lead, worker("working")), null, reports)
        assertEquals(
            "Turn finished · Reporting to Leader",
            tracker.take("host", listOf(lead, worker("done", Prompt.Reply(3uL), 3uL)), null, reports).single().status,
        )
        assertEquals(
            emptyList<SessionAlert>(),
            tracker.take("host", listOf(lead, worker("working")), null, others),
        )
        assertEquals(
            emptyList<SessionAlert>(),
            tracker.take("host", listOf(lead, worker("done", Prompt.Reply(4uL), 4uL)), null, others),
        )
        tracker.take("host", listOf(lead, worker("working")), null, reports)
        assertEquals(
            "Turn finished · Reporting to Leader",
            tracker.take("host", listOf(lead, worker("done", Prompt.Message)), null, reports).single().status,
        )
        assertEquals(
            "Failed · worker of Leader",
            tracker.take("host", listOf(lead, worker("failed")), null, reports).single().status,
        )
        assertEquals(
            "Waiting for permission",
            tracker.take("host", listOf(lead, worker("waiting", Prompt.AtWindow("permission prompt"), 5uL)), null, others)
                .single().status,
        )
    }

    @Test
    fun a_session_failing_notifies_once() {
        val failed = session("failed")
        val kinds = NotificationKinds(failed = true)
        listing(working, kinds = kinds)
        assertEquals("Failed", listing(failed, kinds = kinds).single().status)
        assertEquals(emptyList<SessionAlert>(), listing(failed, kinds = kinds))
    }

    @Test
    fun the_notification_kinds_start_with_questions_and_permission_requests_on_and_the_rest_off() {
        val kinds = NotificationKinds()
        assertEquals(
            listOf(true, false, false, false),
            NotificationLevel.entries.map(kinds::allows),
        )
        val chosen = kinds.with(NotificationLevel.Turn, true).with(NotificationLevel.Asks, false)
        assertEquals(NotificationKinds(asks = false, turn = true), chosen)
    }

    private val everything = NotificationKinds(asks = true, turn = true, failed = true, workers = true)

    private fun listing(entry: SessionEntry, viewing: SessionKey? = null, kinds: NotificationKinds = everything) =
        tracker.take("host", listOf(entry), viewing, kinds)

    private fun session(state: String, prompt: Prompt = Prompt.Unavailable, wait: ULong? = null) =
        testSession("session", state, prompt, wait, name = "Session")
}
