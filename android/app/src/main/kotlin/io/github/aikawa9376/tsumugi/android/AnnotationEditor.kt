package io.github.aikawa9376.tsumugi.android

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import io.github.aikawa9376.tsumugi.core.maxPromptImageBytes
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private enum class AnnotationTool { Pen, Rectangle, Arrow, Pin }

private class PinNote(val index: Int, text: String) {
    val field = TextFieldState(text)
}

private class AnnotationEditorState(initial: List<AnnotationShape>) {
    var history by mutableStateOf(AnnotationHistory(initial))
    var tool by mutableStateOf(AnnotationTool.Pen)
    var moving by mutableStateOf(false)
    var color by mutableStateOf(AnnotationColor.Red)
    var width by mutableStateOf(AnnotationWidth.Thin)
    var note by mutableStateOf<PinNote?>(null)

    fun marks(): List<AnnotationShape> {
        val shapes = history.shapes
        val editing = note ?: return shapes
        val pin = shapes[editing.index] as AnnotationShape.Pin
        return shapes.toMutableList().apply { this[editing.index] = pin.copy(note = editing.field.text.toString().trim()) }
    }

    fun finishNote() {
        if (note == null) return
        history = history.edit(marks())
        note = null
    }

    fun removePin() {
        val editing = note ?: return
        history = history.edit(history.shapes.filterIndexed { index, _ -> index != editing.index })
        note = null
    }

    fun selectPin(at: ImagePoint, geometry: AnnotationGeometry, minimumRadius: Float) {
        finishNote()
        val index = history.shapes.indexOfLast { it is AnnotationShape.Pin && geometry.hitsPin(at, it.at, minimumRadius) }
        if (index >= 0) {
            val pin = history.shapes[index] as AnnotationShape.Pin
            note = PinNote(index, pin.note)
        } else {
            history = history.edit(history.shapes + AnnotationShape.Pin(at, color, ""))
            note = PinNote(history.shapes.lastIndex, "")
        }
    }
}

@Composable
internal fun AnnotationEditor(image: DraftImage, onClose: () -> Unit, onSave: (DraftImage) -> Unit) {
    val sourceShapes = image.annotations?.shapes.orEmpty()
    val editor = remember(image) { AnnotationEditorState(sourceShapes) }
    val decoded by produceState<Result<Bitmap>?>(null, image) {
        value = withContext(Dispatchers.Default) {
            try {
                Result.success(image.decodeForAnnotation())
            } catch (error: IOException) {
                Result.failure(error)
            }
        }
    }
    val bitmap = decoded?.getOrNull()
    var saving by remember(image) { mutableStateOf(false) }
    var error by remember(image) { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val save by rememberUpdatedState(onSave)

    Dialog(
        onDismissRequest = onClose,
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        Surface(Modifier.fillMaxSize()) {
            Column(Modifier.safeDrawingPadding().imePadding()) {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    TextButton(onClick = onClose) { Text("Cancel") }
                    Spacer(Modifier.weight(1f))
                    Button(enabled = bitmap != null && !saving, onClick = {
                        if (bitmap == null || saving) return@Button
                        val marks = editor.marks()
                        if (marks == sourceShapes) {
                            onClose()
                            return@Button
                        }
                        saving = true
                        error = null
                        scope.launch {
                            try {
                                val flattened = withContext(Dispatchers.Default) {
                                    image.flattenAnnotations(bitmap, marks, maxPromptImageBytes().toInt())
                                }
                                save(flattened)
                            } catch (failure: IOException) {
                                error = failure.message ?: "Could not save the annotated image"
                            } finally {
                                saving = false
                            }
                        }
                    }) { Text(if (saving) "Saving…" else "Save") }
                }
                Box(
                    Modifier.weight(1f).fillMaxWidth().background(Color.Black),
                    contentAlignment = Alignment.Center,
                ) {
                    when {
                        bitmap != null -> AnnotationCanvas(bitmap, editor, enabled = !saving)
                        decoded == null -> CircularProgressIndicator()
                        else -> Text("This image could not be opened", color = Color.White)
                    }
                }
                error?.let {
                    Text(it, Modifier.padding(12.dp), color = MaterialTheme.colorScheme.error)
                }
                if (bitmap != null) {
                    val note = editor.note
                    if (note == null) {
                        AnnotationTools(editor, enabled = !saving)
                    } else {
                        PinNoteEditor(editor, note, enabled = !saving)
                    }
                }
            }
        }
    }
}

@Composable
private fun AnnotationTools(editor: AnnotationEditorState, enabled: Boolean) {
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        for (tool in AnnotationTool.entries) {
            FilterChip(
                selected = !editor.moving && editor.tool == tool,
                onClick = {
                    editor.tool = tool
                    editor.moving = false
                },
                enabled = enabled,
                label = { Text(tool.name) },
            )
        }
        FilterChip(
            selected = editor.moving,
            onClick = { editor.moving = !editor.moving },
            enabled = enabled,
            label = { Text("Move") },
        )
    }
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        for (color in AnnotationColor.entries) {
            FilterChip(
                selected = editor.color == color,
                onClick = { editor.color = color },
                enabled = enabled && !editor.moving,
                label = { Box(Modifier.size(16.dp).background(Color(color.argb), CircleShape)) },
                modifier = Modifier.semantics { contentDescription = color.name },
            )
        }
        for (width in AnnotationWidth.entries) {
            FilterChip(
                selected = editor.width == width,
                onClick = { editor.width = width },
                enabled = enabled && !editor.moving && editor.tool != AnnotationTool.Pin,
                label = { Text(width.name) },
            )
        }
    }
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        TextButton(onClick = { editor.history = editor.history.undo() }, enabled = enabled && editor.history.canUndo) {
            Text("Undo")
        }
        TextButton(onClick = { editor.history = editor.history.redo() }, enabled = enabled && editor.history.canRedo) {
            Text("Redo")
        }
        TextButton(
            onClick = { editor.history = editor.history.edit(emptyList()) },
            enabled = enabled && editor.history.shapes.isNotEmpty(),
        ) { Text("Clear all") }
    }
}

@Composable
private fun PinNoteEditor(editor: AnnotationEditorState, note: PinNote, enabled: Boolean) {
    val number = editor.history.shapes.pinNumbers()[note.index]
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        OutlinedTextField(
            state = note.field,
            inputTransformation = InputTransformation {
                val text = asCharSequence().toString()
                val singleLine = text.lineSequence().joinToString(" ")
                if (singleLine.codePointCount(0, singleLine.length) > 40) revertAllChanges()
                else if (text != singleLine) replace(0, length, singleLine)
            },
            modifier = Modifier.weight(1f),
            enabled = enabled,
            label = { Text("Pin $number note") },
            lineLimits = TextFieldLineLimits.SingleLine,
        )
        TextButton(onClick = editor::removePin, enabled = enabled) { Text("Delete pin") }
        TextButton(onClick = editor::finishNote, enabled = enabled) { Text("Done") }
    }
}

@Composable
private fun AnnotationCanvas(bitmap: Bitmap, editor: AnnotationEditorState, enabled: Boolean) {
    val renderer = remember { AnnotationRenderer() }
    val geometry = remember(bitmap) { AnnotationGeometry(bitmap.width.toFloat(), bitmap.height.toFloat()) }
    var viewport by remember(bitmap) { mutableStateOf<AnnotationViewport?>(null) }
    var pending by remember { mutableStateOf<AnnotationShape?>(null) }
    Canvas(
        Modifier.fillMaxSize().clipToBounds()
            .onSizeChanged {
                if (it.width > 0 && it.height > 0) {
                    val width = it.width.toFloat()
                    val height = it.height.toFloat()
                    viewport = viewport?.resize(width, height) ?: AnnotationViewport.fit(width, height, bitmap.width, bitmap.height)
                }
            }
            .pointerInput(bitmap, editor, enabled) {
                if (!enabled) return@pointerInput
                awaitEachGesture {
                    val down = awaitFirstDown()
                    val view = viewport ?: return@awaitEachGesture
                    val start = view.imagePoint(down.position.x, down.position.y)
                    var gesture = if (editor.moving) AnnotationGesture.Move else AnnotationGesture.Draw
                    val tool = editor.tool
                    val color = editor.color
                    val width = editor.width
                    var dragged = false
                    val points = mutableStateListOf<ImagePoint>()
                    start?.let { points.add(it) }
                    down.consume()
                    try {
                        do {
                            val event = awaitPointerEvent()
                            if (event.changes.any { it.isConsumed }) break
                            gesture = gesture.withPointers(event.changes.count { it.pressed || it.previousPressed })
                            if (gesture == AnnotationGesture.Move) {
                                pending = null
                                val centroid = event.calculateCentroid(useCurrent = false)
                                if (centroid.isSpecified) {
                                    val pan = event.calculatePan()
                                    viewport = viewport?.transform(centroid.x, centroid.y, pan.x, pan.y, event.calculateZoom())
                                }
                            } else if (start != null) {
                                val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                val position = change.position
                                val end = view.clampedImagePoint(position.x, position.y)
                                dragged = dragged || (position - down.position).getDistance() > viewConfiguration.touchSlop
                                pending = when (tool) {
                                    AnnotationTool.Pen -> {
                                        if (end != points.last()) points.add(end)
                                        AnnotationShape.Pen(points.toList(), color, width)
                                    }
                                    AnnotationTool.Rectangle -> if (start.x != end.x && start.y != end.y) {
                                        AnnotationShape.Rectangle(start, end, color, width)
                                    } else null
                                    AnnotationTool.Arrow -> if (start != end) AnnotationShape.Arrow(start, end, color, width) else null
                                    AnnotationTool.Pin -> null
                                }
                                if (!change.pressed) {
                                    if (tool == AnnotationTool.Pin && !dragged) {
                                        editor.selectPin(start, geometry, 18.dp.toPx() / view.scale)
                                    } else {
                                        pending?.let { shape ->
                                            editor.finishNote()
                                            editor.history = editor.history.edit(editor.history.shapes + shape)
                                        }
                                    }
                                }
                            }
                            event.changes.forEach { it.consume() }
                        } while (event.changes.any { it.pressed })
                    } finally {
                        pending = null
                    }
                }
            },
    ) {
        val view = viewport ?: return@Canvas
        val canvas = drawContext.canvas.nativeCanvas
        val saved = canvas.save()
        try {
            canvas.translate(view.left, view.top)
            canvas.scale(view.scale, view.scale)
            renderer.draw(canvas, bitmap, editor.marks(), pending)
        } finally {
            canvas.restoreToCount(saved)
        }
    }
}
