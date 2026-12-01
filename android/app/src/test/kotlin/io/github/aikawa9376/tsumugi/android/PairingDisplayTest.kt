package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PairingDisplayTest {
    @Test
    fun manually_entered_addresses_are_never_used_as_pairing_labels() {
        assertEquals("the work machine", pairingTarget(null))
        assertEquals("Office", pairingTarget("Office"))
    }

    @Test
    fun errors_do_not_repeat_a_potentially_private_typed_address() {
        assertEquals("Cannot reach the work machine through Tailcat", pairingFailure("tcSecret", "Cannot reach tcSecret"))
        assertEquals("Cannot reach office.local", pairingFailure("office.local", "Cannot reach office.local"))
    }

    @Test
    fun a_tailcat_input_is_masked_even_with_leading_whitespace() {
        assertTrue(isPrivateAddress("tcSecret"))
        assertTrue(isPrivateAddress("  tcSecret"))
        assertFalse(isPrivateAddress("office.local"))
    }
}
