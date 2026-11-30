package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DefaultNetworkTest {
    @Test
    fun changes_restart_once_and_late_loss_of_old_network_is_ignored() {
        val network = DefaultNetwork<String>()
        assertTrue(network.available("wifi"))
        assertFalse(network.available("wifi"))
        assertTrue(network.available("mobile"))
        assertFalse(network.lost("wifi"))
        assertTrue(network.lost("mobile"))
        assertFalse(network.lost("mobile"))
        assertTrue(network.available("wifi"))
    }
}
