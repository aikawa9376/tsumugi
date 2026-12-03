package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Test

class SessionPanesTest {
    @Test
    fun a_phone_or_narrow_split_shows_the_list_until_a_session_is_opened() {
        for (width in listOf(360f, 600f, 839f)) {
            assertEquals(SessionPanes.List, sessionPanes(width, hasSession = false))
            assertEquals(SessionPanes.Detail, sessionPanes(width, hasSession = true))
        }
    }

    @Test
    fun a_wide_window_keeps_the_list_available_before_and_after_selecting_a_session() {
        for (width in listOf(840f, 960f, 1200f)) {
            assertEquals(SessionPanes.SideBySide, sessionPanes(width, hasSession = false))
            assertEquals(SessionPanes.SideBySide, sessionPanes(width, hasSession = true))
        }
    }
}
