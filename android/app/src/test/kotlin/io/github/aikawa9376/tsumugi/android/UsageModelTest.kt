package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.ProfileUsage
import io.github.aikawa9376.tsumugi.core.LimitTone
import io.github.aikawa9376.tsumugi.core.MachineUsageLimits
import io.github.aikawa9376.tsumugi.core.SessionAccount
import io.github.aikawa9376.tsumugi.core.UsageLimit
import io.github.aikawa9376.tsumugi.core.UsageProfileEntry
import io.github.aikawa9376.tsumugi.core.UsageState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class UsageModelTest {
    @Test
    fun an_estimate_is_only_shown_with_current_limits() {
        val line = "~23%/run · ~2 left (astra medium)"
        val row = ProfileUsage("work", "Work", "Claude", "claude", false, UsageState.LIMITS, emptyList(), line)
        assertEquals(line, row.runEstimate())
        assertEquals(null, row.copy(state = UsageState.UNAVAILABLE).runEstimate())
    }

    @Test
    fun a_usage_row_names_the_agent_only_where_the_profile_is_not_named_as_it() {
        val note = { name: String, default: Boolean ->
            usageAgentNote(ProfileUsage("p", name, "Claude Code", "claude", default, UsageState.LIMITS, emptyList(), null))
        }
        assertEquals("Claude Code", note("Work", false))
        assertEquals("Claude Code · default", note("Work", true))
        assertEquals("default", note("claude code", true))
        assertEquals(null, note("Claude Code", false))
    }

    private fun limit(used: UInt, resets: ULong? = null, reset: Boolean = false, tone: LimitTone = LimitTone.NORMAL) =
        UsageLimit("Week", used, resets, reset, tone)

    @Test
    fun a_machine_too_old_to_list_its_profiles_is_told_apart_from_one_with_none_and_from_one_not_yet_asked() {
        val say = { profiles: UsageProfiles -> (usageView(profiles, emptyList(), 0) as UsageView.Say).text }
        assertTrue(say(UsageProfiles.TooOld).startsWith("Update the work machine"))
        assertTrue(say(UsageProfiles.Listed(emptyList())).startsWith("No profile"))
        assertTrue(say(UsageProfiles.Asking).startsWith("Reading"))
        assertTrue(say(UsageProfiles.Failed("timed out")).endsWith("timed out"))
        assertEquals(3, setOf(UsageProfiles.TooOld, UsageProfiles.Listed(emptyList()), UsageProfiles.Asking).size)
    }

    private val claude = SessionAccount("claude", null)
    private fun entry(pollUsage: Boolean = true, loggedOut: Boolean = false, home: String? = null) =
        UsageProfileEntry("default", "Default", "Claude Code", "claude", home, true, pollUsage, loggedOut, MachineUsageLimits(true, true, true))
    private fun sheetEntry(account: SessionAccount? = claude, profiles: UsageProfiles = UsageProfiles.Asking) =
        sessionUsageEntry(testSession("s", profile = "Work"), account, profiles)

    @Test
    fun a_session_whose_agent_has_no_limits_has_no_usage_section() {
        assertEquals(null, sheetEntry(account = null))
        assertEquals(null, sheetEntry(account = null, profiles = UsageProfiles.Listed(listOf(entry()))))
    }

    @Test
    fun before_the_profiles_are_known_the_sheet_treats_the_login_as_signed_in_and_polled_so_held_limits_show_at_once() {
        for (profiles in listOf(UsageProfiles.Asking, UsageProfiles.TooOld, UsageProfiles.Failed("no answer"))) {
            val entry = sheetEntry(profiles = profiles)!!
            assertEquals(MachineUsageLimits(true, true, true), entry.usageLimits)
            assertEquals("Work", entry.name)
            assertEquals("claude", entry.agentKey)
            assertTrue(entry.pollUsage && !entry.loggedOut)
        }
    }

    @Test
    fun the_sheet_uses_the_named_profile_when_two_share_a_login() {
        val work = entry().copy(id = "work", name = "Work", usageLimits = MachineUsageLimits(true, true, false))
        assertEquals(work, sheetEntry(profiles = UsageProfiles.Listed(listOf(entry(), work))))
        assertEquals(MachineUsageLimits(true, true, true), sheetEntry(profiles = UsageProfiles.Listed(emptyList()))!!.usageLimits)
    }

    @Test
    fun the_sheet_takes_the_standing_of_the_listed_profile_that_has_the_session_s_login() {
        val listed = UsageProfiles.Listed(listOf(entry(pollUsage = false), entry(loggedOut = true, home = "/p/w")))
        assertEquals(false, sheetEntry(profiles = listed)!!.pollUsage)
        assertEquals(true, sheetEntry(SessionAccount("claude", "/p/w"), listed)!!.loggedOut)
        // No profile has this login, so none speaks for it.
        assertEquals(true, sheetEntry(SessionAccount("claude", "/p/x"), listed)!!.pollUsage)
    }

    @Test
    fun a_limit_is_toned_blue_under_ordinary_use_amber_when_high_and_red_near_the_limit() {
        assertEquals(StatusTone.Working, limitTone(LimitTone.NORMAL))
        assertEquals(StatusTone.Attention, limitTone(LimitTone.WARNING))
        assertEquals(StatusTone.Error, limitTone(LimitTone.CRITICAL))
    }

    @Test
    fun a_resource_shows_its_rounded_percentage_or_na_and_uses_desktop_warning_thresholds() {
        assertEquals("N/A", resourceValue(null))
        assertEquals("0%", resourceValue(0f))
        assertEquals("13%", resourceValue(12.5f))
        assertEquals(StatusTone.Working, resourceTone(90f))
        assertEquals(StatusTone.Attention, resourceTone(90.01f))
        assertEquals(StatusTone.Attention, resourceTone(95f))
        assertEquals(StatusTone.Error, resourceTone(95.01f))
    }

    @Test
    fun the_tones_of_a_bar_have_a_colour_of_their_own_in_the_light_and_the_dark_theme() {
        for (colors in listOf(lightStatusColors, darkStatusColors)) {
            val fills = LimitTone.entries.map { colors.of(limitTone(it)).content }
            assertEquals(fills.size, fills.toSet().size)
            for (tone in LimitTone.entries) assertNotEquals(colors.of(limitTone(tone)).content, colors.idle.container)
        }
    }

    @Test
    fun a_row_says_why_it_has_no_numbers_and_says_nothing_where_it_has_them() {
        assertEquals(null, usageWord(UsageState.HIDDEN))
        assertEquals("Not signed in", usageWord(UsageState.NOT_SIGNED_IN))
        assertEquals("Not polling", usageWord(UsageState.NOT_POLLED))
        assertEquals("Usage unavailable", usageWord(UsageState.UNAVAILABLE))
        assertEquals("Reading usage…", usageWord(UsageState.WAITING))
        assertEquals("", usageWord(UsageState.LIMITS))
    }

    @Test
    fun a_limit_says_what_is_used_and_when_it_resets_in_the_two_largest_units() {
        val now = 1_000_000L
        val after = { minutes: Long -> (now + minutes * 60_000).toULong() }
        assertEquals("40% used", limitNote(limit(40u), now))
        assertEquals("40% used · resets in under a minute", limitNote(limit(40u, (now + 5_000).toULong()), now))
        assertEquals("40% used · resets in 12 min", limitNote(limit(40u, after(12)), now))
        assertEquals("40% used · resets in 2 h", limitNote(limit(40u, after(120)), now))
        assertEquals("40% used · resets in 2 h 5 min", limitNote(limit(40u, after(125)), now))
        assertEquals("40% used · resets in 3 d 4 h", limitNote(limit(40u, after(3 * 24 * 60 + 4 * 60 + 30)), now))
        assertEquals("reset", limitNote(limit(0u, reset = true), now))
    }
}
