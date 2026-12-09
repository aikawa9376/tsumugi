package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/**
 * The prompts offered above the input field: those suggested for the turn that ended, the agent's
 * own first, while nothing is typed or being sent. Tapping one puts it in the field; it never
 * sends by itself.
 */
internal fun offeredSuggestions(suggestions: List<String>, draft: Draft): List<String> =
    if (draft.text.isNotBlank() || draft.sending) {
        emptyList()
    } else {
        suggestions.map(String::trim).filter(String::isNotEmpty).distinct()
    }

/** One row of suggested prompts that scrolls sideways. */
@Composable
internal fun SuggestionChips(suggestions: List<String>, onTap: (String) -> Unit) {
    if (suggestions.isEmpty()) return
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        for (suggestion in suggestions) {
            AssistChip(
                onClick = { onTap(suggestion) },
                label = {
                    Text(suggestion, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 280.dp))
                },
            )
        }
    }
}
