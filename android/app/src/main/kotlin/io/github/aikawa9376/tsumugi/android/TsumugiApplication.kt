package io.github.aikawa9376.tsumugi.android

import android.app.Application
import android.net.wifi.WifiManager
import com.sun.jna.Library
import com.sun.jna.Native
import io.github.aikawa9376.tsumugi.core.Multicast
import io.github.aikawa9376.tsumugi.core.Phone
import io.github.aikawa9376.tsumugi.core.Tailcat
import io.github.aikawa9376.tsumugi.core.WorkWatch

interface TailcatLibrary : Library {
    fun TailcatStart(address: String): Int
    fun TailcatStop(port: Int)
}

class TsumugiApplication : Application() {
    internal val botPictures by lazy { BotPictures(this) }

    /** The service owns these watches. Notification actions look them up on the main thread. */
    internal val notificationWatches = mutableMapOf<String, WorkWatch>()

    internal val phone by lazy {
        // Large, and needed only for a route through Tailcat: not at launch.
        val nativeTailcat by lazy { Native.load("tailcat", TailcatLibrary::class.java) }
        val tailcat = object : Tailcat {
            override fun start(address: String): UShort = nativeTailcat.TailcatStart(address).toUShort()
            override fun stop(port: UShort) = nativeTailcat.TailcatStop(port.toInt())
        }
        Phone(filesDir.resolve("tsumugi").path, tailcat)
    }

    internal val multicast: Multicast by lazy {
        object : Multicast {
            private val lock = getSystemService(WifiManager::class.java)
                ?.createMulticastLock("tsumugi.discovery")
                ?.apply { setReferenceCounted(true) }

            override fun listening(enabled: Boolean) {
                if (enabled) lock?.acquire() else lock?.release()
            }
        }
    }

    /** Set by the resumed session pane and read on the service's main thread. */
    internal var visibleSession: SessionKey? = null
}
