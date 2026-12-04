package io.github.aikawa9376.tsumugi.android

import android.content.ActivityNotFoundException
import android.graphics.ImageDecoder
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.TakePicture
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.FileProvider
import java.io.File
import java.io.IOException

class PromptCameraProvider : FileProvider()

internal enum class ImageSource { Photos, Camera }

private data class PendingImage(val session: SessionKey, val captureName: String? = null)

private val PendingImageSaver = listSaver<PendingImage?, String>(
    save = { it?.let { entry -> listOf(entry.session.machine, entry.session.session, entry.captureName.orEmpty()) }.orEmpty() },
    restore = { PendingImage(SessionKey(it[0], it[1]), it[2].ifEmpty { null }) },
)

@Composable
internal fun rememberImagePicker(model: WorkModel): (SessionKey, ImageSource) -> Unit {
    val context = LocalContext.current
    val captures = context.cacheDir.resolve("prompt-camera")
    var pending by rememberSaveable(stateSaver = PendingImageSaver) { mutableStateOf<PendingImage?>(null) }
    val photos = rememberLauncherForActivityResult(PickVisualMedia()) { uri ->
        val request = pending
        pending = null
        if (uri != null && request != null) {
            model.importImage(request.session, ImageDecoder.createSource(context.contentResolver, uri))
        }
    }
    val camera = rememberLauncherForActivityResult(TakePicture()) { saved ->
        val request = pending
        pending = null
        if (request != null && request.captureName != null) {
            val file = captures.resolve(request.captureName)
            if (saved) model.importImage(request.session, ImageDecoder.createSource(file), temporary = file)
            else file.delete()
        }
    }

    return launch@{ session, source ->
        if (pending != null) return@launch
        var capture: File? = null
        var launched = false
        try {
            when (source) {
                ImageSource.Photos -> {
                    pending = PendingImage(session)
                    photos.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly))
                }
                ImageSource.Camera -> {
                    captures.mkdirs()
                    val file = File.createTempFile("capture-", ".jpg", captures)
                    capture = file
                    pending = PendingImage(session, file.name)
                    camera.launch(FileProvider.getUriForFile(context, "${context.packageName}.prompt-camera", file))
                }
            }
            launched = true
        } catch (_: ActivityNotFoundException) {
            model.imageFailed(session, if (source == ImageSource.Camera) "No camera app is available" else "The photo picker is unavailable")
        } catch (_: IOException) {
            model.imageFailed(session, "Could not create a file for the photo")
        } catch (_: SecurityException) {
            model.imageFailed(session, "Android could not open the image source")
        } finally {
            if (!launched) {
                pending = null
                capture?.delete()
            }
        }
    }
}
