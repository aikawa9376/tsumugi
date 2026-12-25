package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.Consumption
import org.junit.Assert.assertEquals
import org.junit.Test

class ConsumptionTest {
    @Test
    fun context_is_shown_as_received_even_without_totals() {
        for (text in listOf("98.5k tokens", "25% used · 500 / 2k tokens")) {
            val usage = Consumption(
                tokens = null, estimatedCost = null, withoutTokens = 0uL, unpriced = 0uL, context = text,
            )
            assertEquals(listOf("Context" to text), consumptionFacts(usage))
        }
    }
}
