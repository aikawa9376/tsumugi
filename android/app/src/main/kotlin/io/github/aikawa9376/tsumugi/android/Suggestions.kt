package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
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
            // A filled pill in the accent's dark tone with a thin accent edge.
            val colors = MaterialTheme.colorScheme
            Surface(
                onClick = { onTap(suggestion) },
                shape = CircleShape,
                color = colors.primaryContainer.copy(alpha = 0.55f),
                contentColor = colors.onSurface,
                border = BorderStroke(1.dp, colors.primary.copy(alpha = 0.35f)),
            ) {
                Text(
                    suggestion,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.labelLarge,
                    modifier = Modifier.widthIn(max = 280.dp).padding(horizontal = 14.dp, vertical = 8.dp),
                )
            }
        }
    }
}
