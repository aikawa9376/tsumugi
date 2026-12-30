package io.github.aikawa9376.tsumugi.android

import android.content.Context
import android.graphics.BitmapFactory
import androidx.compose.runtime.mutableStateMapOf
import io.github.aikawa9376.tsumugi.core.BotAddress
import io.github.aikawa9376.tsumugi.core.BotPicture
import io.github.aikawa9376.tsumugi.core.BotProject
import io.github.aikawa9376.tsumugi.core.WorkWatch
import java.io.File
import java.util.Base64
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

private val digest = Regex("[0-9a-f]{64}")

internal data class SavedPictureRecord(
    val symbol: String,
    val light: Int,
    val dark: Int,
    val hash: String?,
    val paths: List<String> = emptyList(),
    val filled: Boolean = false,
)

internal fun BotPicture.toSavedRecord(): SavedPictureRecord = SavedPictureRecord(
    symbol = symbol,
    light = light.toInt(),
    dark = dark.toInt(),
    hash = hash,
    paths = paths,
    filled = filled,
)

internal fun SavedPictureRecord.toBotPicture(): BotPicture = BotPicture(
    symbol = symbol,
    light = light.toUInt(),
    dark = dark.toUInt(),
    hash = hash?.takeIf(digest::matches),
    paths = paths.filter { it.isNotBlank() },
    filled = filled,
)

/** One serial writer for the foreground watch and widget setup, across all machines. */
internal class PictureFiles(private val root: File, private val limit: Long = 16L * 1024 * 1024) {
    private val attempts = mutableMapOf<String, Pair<String, MutableSet<String>>>()

    private fun directory(machine: String) =
        root.resolve(Base64.getUrlEncoder().withoutPadding().encodeToString(machine.toByteArray()))

    fun file(machine: String, hash: String): File {
        require(digest.matches(hash))
        return directory(machine).resolve(hash)
    }

    fun sync(machine: String, generation: String, hashes: List<String>, read: (String) -> ByteArray?): Boolean {
        val keep = hashes.filterTo(mutableSetOf(), digest::matches)
        val dir = directory(machine)
        dir.listFiles()?.forEach { if (it.name !in keep) it.delete() }
        if (keep.isEmpty()) {
            attempts.remove(machine)
            dir.delete()
            return false
        }
        val tried = attempts[machine]?.takeIf { it.first == generation }?.second
            ?: mutableSetOf<String>().also { attempts[machine] = generation to it }
        tried.retainAll(keep)
        var written = false
        dir.mkdirs()
        val files = root.walk().filter { it.isFile }.sortedBy { it.lastModified() }.toMutableList()
        var size = files.sumOf { it.length() }
        for (hash in keep) {
            val target = file(machine, hash)
            if (!tried.add(hash) || target.exists()) continue
            val bytes = read(hash) ?: continue
            if (bytes.isEmpty() || bytes.size > limit) continue
            while (size + bytes.size > limit && files.isNotEmpty()) {
                val oldest = files.removeAt(0)
                val length = oldest.length()
                if (oldest.delete()) size -= length
            }
            if (size + bytes.size > limit) continue
            val temporary = dir.resolve("pending")
            temporary.writeBytes(bytes)
            if (temporary.renameTo(target)) {
                written = true
                files.add(target)
                size += bytes.size
            } else temporary.delete()
        }
        return written
    }
}

/** Notification-only watches carry Home Chat addresses, without a project list. */
internal class BotPictures(private val app: TsumugiApplication) {
    private val saved = app.getSharedPreferences("bot_pictures", Context.MODE_PRIVATE)
    private val files = PictureFiles(app.noBackupFilesDir.resolve("bot-pictures"))
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val writer = Dispatchers.IO.limitedParallelism(1)
    private val current = mutableMapOf<String, Pair<String, Map<String, BotPicture>>>()
    private val revisions = mutableStateMapOf<String, Int>()

    fun take(machine: String, generation: String, projects: List<BotProject>, watch: WorkWatch) {
        val pictures = buildMap {
            for (project in projects) for (bot in project.bots) {
                bot.picture?.let { put(bot.id, it) }
            }
        }
        val next = generation to pictures
        if (current[machine] == next) return
        current[machine] = next
        val records = JSONObject()
        val addresses = mutableMapOf<String, BotAddress>()
        for (project in projects) for (bot in project.bots) {
            val picture = bot.picture ?: continue
            val record = picture.toSavedRecord()
            records.put(bot.id, JSONObject().apply {
                put("symbol", record.symbol)
                put("light", record.light)
                put("dark", record.dark)
                put("hash", record.hash)
                if (record.paths.isNotEmpty()) {
                    put("paths", JSONArray().apply { record.paths.forEach(::put) })
                    put("filled", record.filled)
                }
            })
            picture.hash?.let { addresses[it] = BotAddress(project.id, bot.id) }
        }
        val encoded = records.toString()
        if (saved.getString(machine, null) != encoded) {
            saved.edit().putString(machine, encoded).apply()
            changed(machine)
        }
        scope.launch {
            val written = withContext(writer) {
                runCatching {
                    files.sync(machine, generation, addresses.keys.toList()) { hash ->
                        runCatching {
                            app.phone.readBotPicture(watch, generation, addresses.getValue(hash), hash)
                        }.getOrNull()?.takeIf { bytes ->
                            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
                            bounds.outWidth == 256 && bounds.outHeight == 256
                        }
                    }
                }.getOrDefault(false)
            }
            if (written) changed(machine)
        }
    }

    fun forget(machine: String) {
        current.remove(machine)
        saved.edit().remove(machine).apply()
        changed(machine)
        scope.launch(writer) { files.sync(machine, "", emptyList()) { null } }
    }

    private fun changed(machine: String) {
        revisions[machine] = revision(machine) + 1
        val store = BotWidgets.store(app)
        for (id in store.ids()) {
            if (store.cache(id)?.config?.machine == machine) BotWidgets.render(app, id)
        }
    }

    fun revision(machine: String) = revisions[machine] ?: 0

    fun picture(machine: String, bot: String): BotPicture? {
        current[machine]?.let { return it.second[bot] }
        val data = saved.getString(machine, null) ?: return null
        return runCatching {
            val row = JSONObject(data).getJSONObject(bot)
            val paths = row.optJSONArray("paths")?.let { array ->
                buildList(array.length()) {
                    for (index in 0 until array.length()) add(array.getString(index))
                }
            } ?: emptyList()
            SavedPictureRecord(
                symbol = row.getString("symbol"),
                light = row.getInt("light"),
                dark = row.getInt("dark"),
                hash = row.optString("hash").takeIf { it.isNotEmpty() },
                paths = paths,
                filled = row.optBoolean("filled", false),
            ).toBotPicture()
        }.getOrNull()
    }

    fun path(machine: String, picture: BotPicture): String? =
        picture.hash?.takeIf(digest::matches)?.let { files.file(machine, it).path }
}
