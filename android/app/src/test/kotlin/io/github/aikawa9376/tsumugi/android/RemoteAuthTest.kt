package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Test

class RemoteAuthTest {
    @Test fun configurationStartsWithDiscovery() {
        val config = discoveryConfig()
        assertEquals("", config.issuer)
        assertEquals("", config.clientId)
        assertEquals("", config.scopes)
    }
}
