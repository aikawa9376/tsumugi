package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.BotAction
import io.github.aikawa9376.tsumugi.core.BotAddress
import io.github.aikawa9376.tsumugi.core.BotTidyState
import io.github.aikawa9376.tsumugi.core.BotChoices
import io.github.aikawa9376.tsumugi.core.BotEditOutcome
import io.github.aikawa9376.tsumugi.core.BotEntry
import io.github.aikawa9376.tsumugi.core.BotFields
import io.github.aikawa9376.tsumugi.core.BotPicture
import io.github.aikawa9376.tsumugi.core.BotProject
import io.github.aikawa9376.tsumugi.core.BotSchedule
import io.github.aikawa9376.tsumugi.core.BotScheduleDraft
import io.github.aikawa9376.tsumugi.core.BotScheduleRun
import io.github.aikawa9376.tsumugi.core.BotTrigger
import io.github.aikawa9376.tsumugi.core.EditorChoice
import io.github.aikawa9376.tsumugi.core.EditorProfile
import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.BotSlackView
import io.github.aikawa9376.tsumugi.core.SlackOutcome
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BotEditingTest {
    @Test
    fun pictureControlsFollowTheAddressAndStayHiddenOnOlderHosts() {
        val picture = BotPicture("★", 1u, 2u, null)
        assertFalse(picture.canDraw)
        assertTrue(picture.copy(canDraw = true).canDraw)
        val old = BotEntry("a", "Ops", null, bot())
        val projects = listOf(BotProject("p", "P", listOf(old, old.copy(id = "b", picture = picture))))
        assertEquals(null, editorPicture(projects, BotAddress("p", "a")))
        assertEquals(null, editorPicture(projects, BotAddress("other", "b")))
        assertEquals(picture, editorPicture(projects, BotAddress("p", "b")))
    }

    @Test
    fun slackRecheckStaysVisibleUntilRead() {
        val view = BotSlackView(null, null, false, "", false, false, emptyList(), emptyList(), null, false, "")
        val checking = SlackUiState(view).onChange(SlackOutcome(null, null, "Checking", true))
        assertTrue(checking.visible)
        assertEquals(null, checking.settings)
        assertEquals("Checking", checking.uncertain)
        assertEquals(SlackUiState(view), checking.copy(readError = "offline").onReadSuccess(view))
        assertFalse(checking.onReadSuccess(null).visible)
    }

    @Test
    fun savedProfileFollowsTheAddressedBot() {
        fun projects(profile: String) = listOf(BotProject("p", "P", listOf(BotEntry("a", "Ops", null, bot(profile)))))
        val address = BotAddress("p", "a")
        assertEquals("first", botSavedProfile(projects("first"), address))
        assertEquals("second", botSavedProfile(projects("second"), address))
        assertEquals(null, botSavedProfile(projects("second"), BotAddress("p", "b")))
    }

    @Test
    fun eachPendingEditKeepsTheSheetOpen() {
        assertFalse(botEditorBusy(false, false, false, false))
        for (i in 0..3) assertTrue(botEditorBusy(i == 0, i == 1, i == 2, i == 3))
    }

    @Test
    fun slackTokenFieldsForgetBothValuesWhenSetupEnds() {
        val tokens = SlackTokens()
        tokens.app.edit { append("xapp-private") }
        tokens.bot.edit { append("xoxb-private") }
        assertFalse(tokens.toString().contains("private"))
        tokens.clear()
        assertTrue(tokens.app.text.isEmpty())
        assertTrue(tokens.bot.text.isEmpty())
    }

    private val idle = BotTidyState(false, false, true, null, null)

    @Test
    fun tidyActionsFollowTheChatAndDisableTogetherWhileRunning() {
        val alone = tidyActions(idle, hasChat = false).single()
        assertEquals(BotAction.TidyNow, alone.action)
        assertEquals("Tidy now", alone.label)
        assertTrue(alone.enabled)
        val both = tidyActions(idle, hasChat = true)
        assertEquals(listOf(alone, TidyAction(BotAction.TidyAndEnd, "Tidy & end", true)), both)
        val running = tidyActions(idle.copy(running = true), hasChat = true)
        assertEquals(listOf("Tidying…", "Tidy & end"), running.map { it.label })
        assertTrue(running.none { it.enabled })
    }

    @Test
    fun theLastTidyAppearsOnlyWithAResult() {
        assertEquals(null, lastTidyText(idle, 120_000))
        val last = idle.copy(lastEndedMs = 60_000uL, lastSummary = "The last tidy changed nothing.")
        assertEquals("1 min ago · The last tidy changed nothing.", lastTidyText(last, 120_000))
    }

    @Test
    fun tidyAndEndNeedsARunningHomeChatOfThisBot() {
        val address = BotAddress("home", "a")
        val chat = testSession("chat", state = "idle").copy(homeChat = address)
        assertTrue(hasRunningChat(listOf(chat), address))
        assertFalse(hasRunningChat(listOf(chat), BotAddress("home", "b")))
        assertFalse(hasRunningChat(listOf(chat.copy(state = "sleeping")), address))
        assertFalse(hasRunningChat(listOf(chat.copy(state = "exited")), address))
        assertFalse(hasRunningChat(listOf(testSession("task", bot = "a")), address))
    }

    @Test
    fun modelChoicesFollowTheProfileAndKeepAnUnlistedModel() {
        val claude = EditorChoice("sonnet", "Sonnet", "", emptyList())
        val codex = EditorChoice("codex-model", "Codex Model", "", emptyList())
        val profiles = listOf(
            EditorProfile("claude", "Claude", listOf(claude), emptyList()),
            EditorProfile("codex", "Codex", listOf(codex), emptyList()),
        )

        assertEquals(listOf(claude), editorModels(profiles, "claude", null))
        assertEquals(listOf(codex), editorModels(profiles, "claude", "codex"))
        assertEquals(emptyList<EditorChoice>(), editorModels(profiles, "claude", "offline"))
        assertEquals("retained", editorChoiceLabel("retained", emptyList(), "Default"))
        assertEquals("Default", editorChoiceLabel(null, listOf(claude), "Default"))
    }

    @Test
    fun onlyAKnownFailureCanBeRetriedAndOnlyAWaitingChatCanBeForced() {
        assertTrue(BotSwitch().maySend(force = false))
        assertFalse(BotSwitch(sending = true).maySend(force = false))
        assertTrue(BotSwitch(outcome = BotEditOutcome.Failed("failed")).maySend(force = false))
        assertFalse(BotSwitch(outcome = BotEditOutcome.Unknown("lost"), exists = true).maySend(force = false))
        assertFalse(BotSwitch(outcome = BotEditOutcome.Unknown("lost"), exists = false).maySend(force = false))
        assertFalse(BotSwitch(outcome = BotEditOutcome.Reserved).maySend(force = false))
        assertFalse(BotSwitch(outcome = BotEditOutcome.Done).maySend(force = false))
        assertFalse(BotSwitch().maySend(force = true))
        assertTrue(BotSwitch(outcome = BotEditOutcome.Waits("your reply")).maySend(force = true))
    }

    private fun bot(profile: String? = null, model: String? = null, effort: String? = null) =
        BotFields("Ops", "", null, profile, model, effort)

    @Test
    fun anEffortChangeCountsAsALaunchChangeAndAClearIsSentAsNone() {
        assertFalse(botLaunchChanged(bot("claude", "opus", "high"), bot("claude", "opus", "high")))
        assertTrue(botLaunchChanged(bot("claude", "opus", "high"), bot("claude", "opus", "low")))
        assertTrue(botLaunchChanged(bot("claude", "opus", null), bot("claude", "opus", "low")))
        assertTrue(botLaunchChanged(bot("claude", "opus", "high"), bot("claude", "opus", null)))
        assertTrue(botLaunchChanged(bot("claude", "opus"), bot("codex", "opus")))
        assertTrue(botLaunchChanged(bot("claude", "opus"), bot("claude", "sonnet")))
        // The baseline keeps the effort the host has while the draft names none, so the host clears it.
        val was = bot("claude", "opus", "high")
        val cleared = was.copy(effort = null)
        assertEquals("high", was.effort)
        assertEquals(null, cleared.effort)
    }

    @Test
    fun readingAllProjectsIsOfferedOnlyWhereTheWorkMachineTakesItAndShowsWhatIsKept() {
        val choices = BotChoices(
            editable = true,
            connectorLogin = true,
            effortEditable = true,
            defaultProfile = "claude",
            profiles = emptyList(),
            roles = emptyList(),
        )
        val offered = choices.copy(crossProjectRead = true)
        val projects = listOf(
            BotProject(
                "home",
                "Home",
                listOf(
                    BotEntry("a", "Concierge", null, bot(), crossProjectRead = true),
                    BotEntry("b", "Writer", null, bot()),
                ),
            ),
        )
        assertEquals(true, crossProjectRead(offered, projects, BotAddress("home", "a")))
        assertEquals(false, crossProjectRead(offered, projects, BotAddress("home", "b")))
        assertEquals(null, crossProjectRead(offered, projects, BotAddress("home", "gone")))
        assertEquals(null, crossProjectRead(choices, projects, BotAddress("home", "a")))
        assertEquals(null, crossProjectRead(null, projects, BotAddress("home", "a")))
    }

    @Test
    fun eventsAreOfferedOnlyWhereTheWorkMachineStartsABotOnThemAndAChangeKeepsTheRest() {
        val older = BotChoices(
            editable = true,
            connectorLogin = true,
            effortEditable = true,
            defaultProfile = "claude",
            profiles = emptyList(),
            roles = emptyList(),
        )
        val offered = older.copy(
            triggerModes = listOf(EditorChoice("investigate", "Investigate only", "", emptyList())),
            triggerRests = listOf(EditorChoice("30", "30 minutes", "", emptyList())),
        )
        val trigger = BotTrigger("github_check_failed", "Failed check", false, "investigate", "30")
        val projects = listOf(
            BotProject("home", "Home", listOf(BotEntry("a", "Ops", null, bot(), triggers = listOf(trigger)))),
        )
        val address = BotAddress("home", "a")
        assertEquals(listOf(trigger), botTriggers(offered, projects, address))
        assertEquals(emptyList<BotTrigger>(), botTriggers(older, projects, address))
        assertEquals(emptyList<BotTrigger>(), botTriggers(null, projects, address))
        assertEquals(emptyList<BotTrigger>(), botTriggers(offered, projects, BotAddress("home", "gone")))
        val asked = trigger.asked(enabled = true)
        assertEquals("github_check_failed", asked.source)
        assertTrue(asked.enabled)
        assertEquals("investigate", asked.mode)
        assertEquals("30", asked.rest)
        assertEquals("draft_fix", trigger.asked(mode = "draft_fix").mode)
    }

    @Test
    fun aBotsEffortFollowsItsModelAndProfileAndOnlyForAHostThatTakesEfforts() {
        val opus = EditorChoice("opus", "Opus", "", listOf("low", "high"))
        val sonnet = EditorChoice("sonnet", "Sonnet", "", emptyList())
        val profiles = listOf(
            EditorProfile("claude", "Claude", listOf(opus, sonnet), listOf("medium")),
            EditorProfile("plain", "Plain", emptyList(), emptyList()),
        )
        assertEquals("high", editorEffortAfterChange(true, "high", profiles, "claude", null, "opus"))
        assertEquals(null, editorEffortAfterChange(true, "high", profiles, "claude", null, "sonnet"))
        assertEquals(null, editorEffortAfterChange(true, "high", profiles, "claude", "plain", "opus"))
        assertEquals("high", editorEffortAfterChange(false, "high", profiles, "claude", "plain", "opus"))
    }

    private val schedule = BotSchedule("s", "Triage", "daily 09:00 · UTC · Home Chat", true, 7_260_000uL, null, null)

    @Test
    fun schedulesAreOfferedOnlyWhereTheWorkMachineTakesThemAndFollowTheBot() {
        val older = BotChoices(
            editable = true,
            connectorLogin = true,
            effortEditable = true,
            defaultProfile = "claude",
            profiles = emptyList(),
            roles = emptyList(),
        )
        val offered = older.copy(
            scheduleModes = listOf(EditorChoice("chat", "Home Chat", "", emptyList())),
            scheduleTriggers = listOf(EditorChoice("daily", "Daily", "", emptyList())),
        )
        val projects = listOf(
            BotProject(
                "home",
                "Home",
                listOf(
                    BotEntry("a", "Ops", null, bot(), schedules = listOf(schedule)),
                    BotEntry("b", "Writer", null, bot()),
                ),
            ),
        )
        assertEquals(listOf(schedule), botSchedules(offered, projects, BotAddress("home", "a")))
        assertEquals(emptyList<BotSchedule>(), botSchedules(offered, projects, BotAddress("home", "b")))
        assertEquals(null, botSchedules(offered, projects, BotAddress("home", "gone")))
        assertEquals(null, botSchedules(older, projects, BotAddress("home", "a")))
        assertEquals(null, botSchedules(null, projects, BotAddress("home", "a")))
    }

    @Test
    fun aScheduleSaysWhenItRunsNextAndHowItsLastTimeEnded() {
        assertEquals("Next in 2 h", nextRunText(schedule, 60_000))
        assertEquals("Next in under a minute", nextRunText(schedule, 9_000_000))
        assertEquals(null, nextRunText(schedule.copy(enabled = false, nextMs = null), 0))
        val run = BotScheduleRun(60_000uL, "skipped missed", MobileStatusTone.ATTENTION, "Asleep")
        assertEquals("Last 1 min ago · skipped missed · Asleep", lastRunText(run, 120_000))
        assertEquals("Last 1 min ago · skipped missed", lastRunText(run.copy(note = null), 120_000))
    }

    @Test
    fun aScheduleNeedsANameAPromptAndADayWhenWeekly() {
        val draft = BotScheduleDraft("s", "Triage", "Look", "chat", "daily", "09:00", "", "", "30")
        assertTrue(draft.ready())
        assertFalse(draft.copy(name = " ").ready())
        assertFalse(draft.copy(prompt = "").ready())
        assertFalse(draft.copy(trigger = "every", every = " ").ready())
        assertTrue(draft.copy(trigger = "every", every = "2h", at = "").ready())
        assertFalse(draft.copy(trigger = "weekly").ready())
        assertTrue(draft.copy(trigger = "weekly", days = "mon").ready())
        assertEquals("mon", toggledDay("", "mon"))
        assertEquals("mon,thu", toggledDay("thu", "mon"))
        assertEquals("thu", toggledDay("mon,thu", "mon"))
        assertEquals("", toggledDay("mon", "mon"))
    }

    @Test
    fun onlyASaveThatWasNotConfirmedInvitesSendingItAgain() {
        val create = BotAction.CreateSchedule(BotScheduleDraft("s", "Triage", "Look", "chat", "daily", "09:00", "", "", "30"))
        val run = BotAction.RunSchedule("s")
        assertEquals(null, scheduleProblem(create, BotEditOutcome.Done))
        assertEquals("Write the time", scheduleProblem(create, BotEditOutcome.Failed("Write the time")))
        assertTrue(scheduleProblem(create, BotEditOutcome.Unknown("Lost."))!!.contains("does not make a second one"))
        assertTrue(scheduleProblem(run, BotEditOutcome.Unknown("Lost."))!!.contains("Check the schedule"))
    }

    @Test
    fun a_bot_has_on_the_servers_its_entry_names() {
        val projects = listOf(
            BotProject("home", "Home", listOf(BotEntry("a", "Ops", null, bot(), mcpServers = listOf("s1")))),
        )
        assertEquals(setOf("s1"), botMcpServers(projects, BotAddress("home", "a")))
        assertEquals(emptySet<String>(), botMcpServers(projects, BotAddress("home", "b")))
    }
}
