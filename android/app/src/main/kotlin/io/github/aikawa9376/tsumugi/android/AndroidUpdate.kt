package io.github.aikawa9376.tsumugi.android

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.content.ContextCompat
import java.io.Closeable
import java.io.File

internal data class ApkIdentity(
    val packageName: String,
    val versionCode: Long,
    val signers: Set<String>,
) {
    fun updates(installed: ApkIdentity, offeredVersion: Long): Boolean =
        packageName == installed.packageName &&
            versionCode == offeredVersion &&
            versionCode > installed.versionCode &&
            signers.isNotEmpty() &&
            signers == installed.signers
}

private fun PackageInfo.identity(): ApkIdentity = ApkIdentity(
    packageName,
    longVersionCode,
    signingInfo?.apkContentsSigners.orEmpty().map { it.toCharsString() }.toSet(),
)

@Suppress("DEPRECATION")
internal fun installedVersion(context: Context): Long =
    context.packageManager.getPackageInfo(context.packageName, 0).longVersionCode

@Suppress("DEPRECATION")
internal fun verifyUpdate(context: Context, apk: File, versionCode: Long) {
    val packages = context.packageManager
    val flags = PackageManager.GET_SIGNING_CERTIFICATES
    val installed = packages.getPackageInfo(context.packageName, flags).identity()
    val update = packages.getPackageArchiveInfo(apk.path, flags)?.identity()
    check(update?.updates(installed, versionCode) == true) {
        "The downloaded APK does not match this app, its signer, or the offered version"
    }
}

internal class UpdateInstaller(
    private val context: Context,
    onStatus: (Intent) -> Unit,
) : Closeable {
    private val installer = context.packageManager.packageInstaller
    private val action = "${context.packageName}.INSTALL_UPDATE"
    @Volatile private var pendingSession: Int? = null
    @Volatile private var closed = false
    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val id = intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1)
            if (intent.action != action || id != pendingSession) return
            if (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE) !=
                PackageInstaller.STATUS_PENDING_USER_ACTION
            ) {
                pendingSession = null
            }
            onStatus(intent)
        }
    }

    init {
        ContextCompat.registerReceiver(
            context, receiver, IntentFilter(action), ContextCompat.RECEIVER_NOT_EXPORTED,
        )
    }

    fun commit(apk: File) {
        check(!closed)
        val size = apk.length()
        check(size > 0) { "The downloaded APK is no longer in the cache" }
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
            setAppPackageName(context.packageName)
            setSize(size)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_REQUIRED)
            }
        }
        val id = installer.createSession(params)
        pendingSession = id
        try {
            check(!closed)
            installer.openSession(id).use { session ->
                session.openWrite("base.apk", 0, size).use { output ->
                    apk.inputStream().use { it.copyTo(output) }
                    session.fsync(output)
                }
                val result = PendingIntent.getBroadcast(
                    context, id, Intent(action).setPackage(context.packageName),
                    PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                )
                session.commit(result.intentSender)
            }
        } catch (error: Exception) {
            abandon()
            throw error
        }
    }

    fun abandon() {
        val id = pendingSession ?: return
        pendingSession = null
        runCatching { installer.abandonSession(id) }
    }

    override fun close() {
        closed = true
        abandon()
        context.unregisterReceiver(receiver)
    }
}
