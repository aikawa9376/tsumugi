package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.Consumption

internal fun consumptionFacts(usage: Consumption): List<Pair<String, String>> =
    buildList {
        usage.context?.let { add("Context" to it) }
        usage.tokens?.let { tokens ->
            val label = if (usage.withoutTokens > 0uL) "Tokens used (partial)" else "Tokens used"
            val breakdown = buildList {
                add("${tokens.input} in")
                add("${tokens.output} out")
                tokens.cacheRead?.let { add("$it cache read") }
                tokens.cacheWrite?.let { add("$it cache write") }
            }
            add(label to breakdown.joinToString(" · "))
        }
        usage.estimatedCost?.let { cost ->
            val partial = usage.withoutTokens > 0uL || usage.unpriced > 0uL
            val label = if (partial) "Estimated cost (partial)" else "Estimated cost"
            add(label to "$cost · inferred pricing")
        }
        val coverage = buildList {
            if (usage.withoutTokens > 0uL) add("${sessions(usage.withoutTokens)} with no token records")
            if (usage.unpriced > 0uL) add("${sessions(usage.unpriced)} without pricing")
        }
        if (coverage.isNotEmpty()) add("Coverage" to coverage.joinToString(" · "))
    }

@Composable
internal fun ConsumptionFacts(usage: Consumption) {
    val facts = consumptionFacts(usage)
    if (facts.isEmpty()) return
    SelectionContainer {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((label, value) in facts) {
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(value, style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
    }
}

private fun sessions(count: ULong): String = if (count == 1uL) "1 session" else "$count sessions"
