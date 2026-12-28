package io.github.aikawa9376.tsumugi.android

import android.content.Context
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Shader
import android.graphics.Typeface
import androidx.compose.foundation.Image
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.BotPicture
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

internal const val PICTURE_PX = 128

internal fun BotPicture.ink(darkTheme: Boolean): Int =
    (if (darkTheme) dark else light).toInt() or 0xff000000.toInt()

private fun BotPicture.render(path: String?, darkTheme: Boolean): Bitmap {
    val side = PICTURE_PX.toFloat()
    val radius = side / 5
    val image = Bitmap.createBitmap(PICTURE_PX, PICTURE_PX, Bitmap.Config.ARGB_8888)
    val canvas = Canvas(image)
    val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    paint.color = ink(darkTheme)
    paint.alpha = 36
    canvas.drawRoundRect(0f, 0f, side, side, radius, radius, paint)
    paint.alpha = 255
    val photo = path?.takeIf { File(it).isFile }?.let {
        BitmapFactory.decodeFile(it, BitmapFactory.Options().apply { inSampleSize = 2 })
    }
    if (photo != null) {
        paint.shader = BitmapShader(photo, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP).apply {
            setLocalMatrix(Matrix().apply { setScale(side / photo.width, side / photo.height) })
        }
        canvas.drawRoundRect(0f, 0f, side, side, radius, radius, paint)
        photo.recycle()
    } else {
        paint.textAlign = Paint.Align.CENTER
        paint.typeface = Typeface.create(Typeface.DEFAULT, 600, false)
        // Drawn at 20dp, where the desktop gives the symbol as much.
        paint.textSize = side * 3 / 4
        val width = paint.measureText(symbol)
        if (width > side * 0.9f) paint.textSize *= side * 0.9f / width
        canvas.drawText(symbol, side / 2, (side - paint.ascent() - paint.descent()) / 2, paint)
    }
    return image
}

internal fun Context.botIcon(machine: String, bot: String): Bitmap? {
    val pictures = (applicationContext as? TsumugiApplication)?.botPictures ?: return null
    val picture = pictures.picture(machine, bot) ?: return null
    val dark = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
    return picture.render(pictures.path(machine, picture), dark)
}

@Composable
internal fun BotPictureIcon(machine: String?, bot: String, supplied: BotPicture? = null) {
    val pictures = (LocalContext.current.applicationContext as? TsumugiApplication)?.botPictures
    val revision = machine?.let { pictures?.revision(it) }
    val picture = supplied ?: machine?.let { pictures?.picture(it, bot) } ?: return
    val dark = isSystemInDarkTheme()
    var image by remember(machine, picture, dark) {
        mutableStateOf(picture.render(null, dark).asImageBitmap())
    }
    val path = machine?.let { pictures?.path(it, picture) }
    if (path != null) {
        LaunchedEffect(path, picture, dark, revision) {
            image = withContext(Dispatchers.IO) { picture.render(path, dark).asImageBitmap() }
        }
    }
    Image(image, contentDescription = null, modifier = Modifier.size(20.dp))
}
