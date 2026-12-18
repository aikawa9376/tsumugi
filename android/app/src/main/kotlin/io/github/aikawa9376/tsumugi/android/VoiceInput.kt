package io.github.aikawa9376.tsumugi.android

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.speech.RecognizerIntent
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.size
import androidx.compose.material3.IconButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import java.util.Locale

internal fun appendDictation(draft: String, results: List<String?>?): String {
    val transcript = results?.firstNotNullOfOrNull { it?.trim()?.takeIf(String::isNotEmpty) }
        ?: return draft
    val separator = if (draft.isEmpty() || draft.last().isWhitespace()) "" else " "
    return draft + separator + transcript
}

/** Dictation, once the device offers a recognizer: whether it can start now and how to start it. */
internal class VoiceInput(val enabled: Boolean, val start: () -> Unit)

@Composable
internal fun rememberVoiceInput(
    currentDraft: () -> String,
    enabled: Boolean,
    onDraft: (String) -> Unit,
): VoiceInput? {
    val context = LocalContext.current
    val action = RecognizerIntent.ACTION_RECOGNIZE_SPEECH
    var available by remember(context) {
        mutableStateOf(Intent(action).resolveActivity(context.packageManager) != null)
    }
    if (!available) return null

    var listening by rememberSaveable { mutableStateOf(false) }
    val contract = remember { ActivityResultContracts.StartActivityForResult() }
    val launcher = rememberLauncherForActivityResult(contract) { result ->
        listening = false
        if (result.resultCode == Activity.RESULT_OK) {
            val draft = currentDraft()
            val text = appendDictation(draft, result.data?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS))
            if (text != draft) onDraft(text)
        } else if (result.resultCode == RecognizerIntent.RESULT_NETWORK_ERROR) {
            Toast.makeText(context, "Speech recognizer could not connect", Toast.LENGTH_SHORT).show()
        }
    }
    return VoiceInput(enabled = enabled && !listening) {
        val intent = Intent(action)
            .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            .putExtra(RecognizerIntent.EXTRA_LANGUAGE, Locale.getDefault().toLanguageTag())
            .putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
        listening = try {
            launcher.launch(intent)
            true
        } catch (_: ActivityNotFoundException) {
            false
        } catch (_: SecurityException) {
            false
        }
        if (!listening) {
            available = false
            Toast.makeText(context, "Voice input is unavailable", Toast.LENGTH_SHORT).show()
        }
    }
}

/** The microphone button that starts [voice]. */
@Composable
internal fun VoiceInputButton(voice: VoiceInput) {
    IconButton(enabled = voice.enabled, onClick = voice.start) {
        WorkspaceIcon(R.drawable.ic_microphone, Modifier.size(24.dp), description = "Dictate")
    }
}
