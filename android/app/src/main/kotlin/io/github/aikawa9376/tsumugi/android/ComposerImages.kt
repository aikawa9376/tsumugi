package io.github.aikawa9376.tsumugi.android

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.CircularProgressIndicator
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@Composable
internal fun AttachImageButton(
    enabled: Boolean,
    canTakeImage: Boolean,
    onPick: (ImageSource) -> Unit,
    modifier: Modifier = Modifier,
) {
    var expanded by remember { mutableStateOf(false) }
    Box(modifier) {
        IconButton(onClick = { expanded = true }, enabled = enabled) {
            WorkspaceIcon(R.drawable.ic_plus, Modifier.size(20.dp), description = "Attach media or file")
        }
        DropdownMenu(expanded = enabled && expanded, onDismissRequest = { expanded = false }) {
            AttachMenuItems(canTakeImage = canTakeImage, canChoose = true) {
                expanded = false
                onPick(it)
            }
        }
    }
}

/** The rows of a menu that attach something, the same wherever attaching is offered. */
@Composable
internal fun AttachMenuItems(canTakeImage: Boolean, canChoose: Boolean, onPick: (ImageSource) -> Unit) {
    @Composable
    fun item(label: String, icon: Int, enabled: Boolean, source: ImageSource) {
        DropdownMenuItem(
            text = { Text(label) },
            leadingIcon = { WorkspaceIcon(icon, Modifier.size(20.dp), description = null) },
            enabled = enabled,
            onClick = { onPick(source) },
        )
    }
    item("Choose photo or video", R.drawable.ic_photo, canTakeImage, ImageSource.Photos)
    item("Take photo", R.drawable.ic_camera, canTakeImage, ImageSource.Camera)
    item("Record video", R.drawable.ic_video, canTakeImage, ImageSource.Video)
    item("Choose file", R.drawable.ic_file, canChoose, ImageSource.Files)
}

/** The longer side, in pixels, a draft's thumbnail is decoded near: a 64dp box on a dense screen, with room to spare. */
internal const val THUMBNAIL_MAX_EDGE = 256

/** The power of two to shrink a picture by for its draft thumbnail; a small one is not shrunk at all. */
internal fun thumbnailSampleSize(width: Int, height: Int): Int = sampleSizeFor(width, height, THUMBNAIL_MAX_EDGE)

@Composable
internal fun ComposerImages(
    attachments: Attachments,
    sending: Boolean,
    compactHeight: Boolean,
    onRemove: (DraftAttachment) -> Unit,
    onReplace: (DraftImage, DraftImage) -> Unit,
) {
    if (attachments.images.isNotEmpty()) {
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            for ((index, image) in attachments.images.withIndex()) key(image) {
                var editing by remember(sending) { mutableStateOf(false) }
                val preview by produceState<ImageBitmap?>(null, image) {
                    value = withContext(Dispatchers.IO) {
                        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                        BitmapFactory.decodeByteArray(image.bytes, 0, image.bytes.size, bounds)
                        val options = BitmapFactory.Options().apply {
                            inSampleSize = thumbnailSampleSize(bounds.outWidth, bounds.outHeight)
                        }
                        BitmapFactory.decodeByteArray(image.bytes, 0, image.bytes.size, options)?.asImageBitmap()
                    }
                }
                Surface(shape = MaterialTheme.shapes.small, color = MaterialTheme.colorScheme.surfaceVariant) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Box(
                            Modifier.size(if (compactHeight) 48.dp else 64.dp).clickable(
                                enabled = !sending,
                                onClickLabel = "Annotate image ${index + 1}",
                                role = Role.Button,
                                onClick = { editing = true },
                            ),
                        ) {
                            preview?.let { Image(it, contentDescription = "Attachment ${index + 1}", modifier = Modifier.matchParentSize()) }
                        }
                        IconButton(onClick = { onRemove(image) }, enabled = !sending) {
                            WorkspaceIcon(R.drawable.ic_x, Modifier.size(18.dp), description = "Remove image ${index + 1}")
                        }
                    }
                }
                if (editing && !sending) {
                    AnnotationEditor(image, onClose = { editing = false }, onSave = { annotated ->
                        onReplace(image, annotated)
                        editing = false
                    })
                }
            }
        }
    }
    if (attachments.files.isNotEmpty()) {
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            for (file in attachments.files) key(file) {
                Surface(shape = MaterialTheme.shapes.small, color = MaterialTheme.colorScheme.surfaceVariant) {
                    Row(Modifier.padding(start = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        WorkspaceIcon(R.drawable.ic_file, Modifier.size(18.dp), description = null)
                        Text(
                            file.name,
                            Modifier.padding(horizontal = 6.dp).widthIn(max = 180.dp),
                            style = MaterialTheme.typography.bodyMedium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        IconButton(onClick = { onRemove(file) }, enabled = !sending) {
                            WorkspaceIcon(R.drawable.ic_x, Modifier.size(18.dp), description = "Remove ${file.name}")
                        }
                    }
                }
            }
        }
    }
    attachments.preparingNote?.let {
        Row(
            Modifier.padding(vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            CircularProgressIndicator(
                Modifier.size(14.dp), color = LocalStatusColors.current.working.content, strokeWidth = 2.dp,
            )
            Text(it, style = MaterialTheme.typography.bodySmall)
        }
    }
    attachments.problem?.let {
        Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
    }
}
