package io.github.aikawa9376.tsumugi.android

import android.graphics.drawable.AnimatedImageDrawable
import junit.framework.TestCase

class PicturePlaybackTest : TestCase() {
    fun testOpeningAGifKeepsBothFrames() {
        val header = "47494638396101000100800000000000ffffff"
        val frame = "21f904000a0000002c0000000001000100000202"
        val gif = (header + frame + "440100" + frame + "4c01003b")
            .chunked(2).map { it.toInt(16).toByte() }.toByteArray()
        assertTrue(decodeWhole(gif) is AnimatedImageDrawable)
    }
}
