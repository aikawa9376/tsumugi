package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.PendingPermission
import io.github.aikawa9376.tsumugi.core.PermissionChoice
import io.github.aikawa9376.tsumugi.core.Prompt
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PermissionPanelTest {
    private fun request(offersSession: Boolean = false, dangerous: Boolean = false) =
        PendingPermission(7uL, "Bash", "rm -rf build", "", offersSession, dangerous)

    @Test
    fun a_permission_request_offers_to_allow_for_the_session_only_where_the_dialog_does_and_never_for_a_dangerous_one() {
        assertEquals(
            listOf(PermissionChoice.ALLOW, PermissionChoice.ALLOW_SESSION, PermissionChoice.DENY),
            answersOf(request(offersSession = true)),
        )
        assertEquals(listOf(PermissionChoice.ALLOW, PermissionChoice.DENY), answersOf(request()))
        assertEquals(
            listOf(PermissionChoice.ALLOW, PermissionChoice.DENY),
            answersOf(request(offersSession = true, dangerous = true)),
        )
    }

    @Test
    fun a_dangerous_request_is_sent_only_after_a_second_confirmation_of_any_allowing() {
        val dangerous = request(dangerous = true)
        assertTrue(needsConfirmation(dangerous, PermissionChoice.ALLOW))
        assertTrue(needsConfirmation(dangerous, PermissionChoice.ALLOW_SESSION))
        assertFalse(needsConfirmation(dangerous, PermissionChoice.DENY))
        assertFalse(needsConfirmation(request(), PermissionChoice.ALLOW))
    }

    @Test
    fun a_tool_of_an_mcp_server_is_named_by_its_server_and_its_name() {
        assertEquals("Bash", toolName("Bash"))
        assertEquals("playwright · browser_click", toolName("mcp__playwright__browser_click"))
        assertEquals("mcp__x", toolName("mcp__x"))
    }

    @Test
    fun a_session_with_a_permission_request_waits_on_the_user_and_takes_no_prompt() {
        val asks = testSession("p", "waiting", Prompt.Permission(4uL, request()), 4uL)
        assertTrue(needsUser(asks))
        assertEquals(SessionStatusInfo("Waiting for permission", StatusTone.Attention), sessionStatus(asks))
        assertEquals(null, asks.target(SessionKey("m", "p"), "g"))
    }
}
