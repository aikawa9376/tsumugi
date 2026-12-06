package io.github.aikawa9376.tsumugi.android

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@Composable
internal fun AttachImageButton(enabled: Boolean, onPick: (ImageSource) -> Unit, modifier: Modifier = Modifier) {
    var expanded by remember { mutableStateOf(false) }
    Box(modifier) {
        IconButton(onClick = { expanded = true }, enabled = enabled) {
            WorkspaceIcon(R.drawable.ic_paperclip, Modifier.size(22.dp), description = "Attach image")
        }
        DropdownMenu(expanded = enabled && expanded, onDismissRequest = { expanded = false }) {
            DropdownMenuItem(text = { Text("Choose photo") }, onClick = {
                expanded = false
                onPick(ImageSource.Photos)
            })
            DropdownMenuItem(text = { Text("Take photo") }, onClick = {
                expanded = false
                onPick(ImageSource.Camera)
            })
        }
    }
}

@Composable
internal fun ComposerImages(
    attachments: Attachments,
    sending: Boolean,
    compactHeight: Boolean,
    onRemove: (DraftImage) -> Unit,
) {
    if (attachments.images.isNotEmpty()) {
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            for ((index, image) in attachments.images.withIndex()) key(image) {
                val preview by produceState<ImageBitmap?>(null, image) {
                    value = withContext(Dispatchers.IO) {
                        val options = BitmapFactory.Options().apply { inSampleSize = 8 }
                        BitmapFactory.decodeByteArray(image.bytes, 0, image.bytes.size, options)?.asImageBitmap()
                    }
                }
                Surface(shape = MaterialTheme.shapes.small, color = MaterialTheme.colorScheme.surfaceVariant) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.size(if (compactHeight) 48.dp else 64.dp)) {
                            preview?.let { Image(it, contentDescription = "Attachment ${index + 1}", modifier = Modifier.matchParentSize()) }
                        }
                        IconButton(onClick = { onRemove(image) }, enabled = !sending) {
                            WorkspaceIcon(R.drawable.ic_x, Modifier.size(18.dp), description = "Remove image ${index + 1}")
                        }
                    }
                }
            }
        }
    }
    if (attachments.preparing) Text("Preparing image…", style = MaterialTheme.typography.bodySmall)
    attachments.problem?.let {
        Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
    }
}
