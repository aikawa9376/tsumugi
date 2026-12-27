package io.github.aikawa9376.tsumugi.android

import android.content.ActivityNotFoundException
import android.graphics.ImageDecoder
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.activity.result.contract.ActivityResultContracts.PickMultipleVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.TakePicture
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.FileProvider
import java.io.File
import java.io.IOException
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class PromptCameraProvider : FileProvider()

internal enum class ImageSource { Photos, Camera, Files }

/** What a picked image is written into: a session's message, or the issue being written under a key. */
internal sealed interface ImageTarget {
    data class Prompt(val session: SessionKey) : ImageTarget
    data class Issue(val key: String) : ImageTarget
}

/** Photos whose result never came back, once per process: an imported one is deleted as it is read. */
private val capturesCleaned = AtomicBoolean(false)

/** Remove every photo in `dir` but the one the camera has yet to return. */
internal fun removeLeftCaptures(dir: File, awaited: String?) {
    dir.listFiles().orEmpty().filter { it.name != awaited }.forEach { it.delete() }
}

private data class PendingImage(val target: ImageTarget, val captureName: String? = null)

private val PendingImageSaver = listSaver<PendingImage?, String>(
    save = {
        it?.let { entry ->
            when (val target = entry.target) {
                is ImageTarget.Prompt ->
                    listOf("prompt", entry.captureName.orEmpty(), target.session.machine, target.session.session)
                is ImageTarget.Issue -> listOf("issue", entry.captureName.orEmpty(), target.key)
            }
        }.orEmpty()
    },
    restore = {
        val target = if (it[0] == "prompt") ImageTarget.Prompt(SessionKey(it[2], it[3])) else ImageTarget.Issue(it[2])
        PendingImage(target, it[1].ifEmpty { null })
    },
)

@Composable
internal fun rememberImagePicker(model: WorkModel): (ImageTarget, ImageSource) -> Unit {
    val context = LocalContext.current
    // Not the cache: Android may clear it while the camera app is open and this one is ended.
    val captures = context.filesDir.resolve("prompt-camera")
    var pending by rememberSaveable(stateSaver = PendingImageSaver) { mutableStateOf<PendingImage?>(null) }
    // Read in composition, before the launchers are registered and a returning photo can clear it.
    val awaited = remember { pending?.captureName }
    LaunchedEffect(Unit) {
        if (capturesCleaned.compareAndSet(false, true)) {
            withContext(Dispatchers.IO) { removeLeftCaptures(captures, awaited) }
        }
    }
    val photos = rememberLauncherForActivityResult(PickMultipleVisualMedia(MaxPromptImages)) { uris ->
        val request = pending
        pending = null
        if (uris.isNotEmpty() && request != null) {
            model.importImages(request.target, uris.map { ImageDecoder.createSource(context.contentResolver, it) })
        }
    }
    val documents = rememberLauncherForActivityResult(OpenDocument()) { uri ->
        val request = pending
        pending = null
        if (uri != null && request != null) model.importDocument(request.target, context.contentResolver, uri)
    }
    val camera = rememberLauncherForActivityResult(TakePicture()) { saved ->
        val request = pending
        pending = null
        if (request != null && request.captureName != null) {
            val file = captures.resolve(request.captureName)
            if (saved) model.importImages(request.target, listOf(ImageDecoder.createSource(file)), temporary = file)
            else file.delete()
        }
    }

    return launch@{ target, source ->
        if (pending != null) return@launch
        var capture: File? = null
        var launched = false
        try {
            when (source) {
                ImageSource.Photos -> {
                    pending = PendingImage(target)
                    photos.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly))
                }
                ImageSource.Files -> {
                    pending = PendingImage(target)
                    documents.launch(arrayOf("*/*"))
                }
                ImageSource.Camera -> {
                    captures.mkdirs()
                    val file = File.createTempFile("capture-", ".jpg", captures)
                    capture = file
                    pending = PendingImage(target, file.name)
                    camera.launch(FileProvider.getUriForFile(context, "${context.packageName}.prompt-camera", file))
                }
            }
            launched = true
        } catch (_: ActivityNotFoundException) {
            model.imageFailed(
                target,
                when (source) {
                    ImageSource.Camera -> "No camera app is available"
                    ImageSource.Files -> "The file picker is unavailable"
                    ImageSource.Photos -> "The photo picker is unavailable"
                },
            )
        } catch (_: IOException) {
            model.imageFailed(target, "Could not create a file for the photo")
        } catch (_: SecurityException) {
            model.imageFailed(target, "Android could not open the image source")
        } finally {
            if (!launched) {
                pending = null
                capture?.delete()
            }
        }
    }
}
