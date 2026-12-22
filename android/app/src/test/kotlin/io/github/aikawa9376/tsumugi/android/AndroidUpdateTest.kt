package io.github.aikawa9376.tsumugi.android

import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AndroidUpdateTest {
    private val installed = ApkIdentity("tsumugi", 10, setOf("signer"))
    private val newer = installed.copy(versionCode = 11)

    @Test
    fun anUpdateMustBeNewerAndMatchTheAdvertisedVersionAppAndSigner() {
        assertTrue(newer.updates(installed, offeredVersion = 11))
        assertFalse(installed.updates(installed, offeredVersion = 10))
        assertFalse(newer.copy(versionCode = 9).updates(installed, offeredVersion = 9))
        assertFalse(newer.updates(installed, offeredVersion = 12))
        assertFalse(newer.copy(packageName = "other").updates(installed, offeredVersion = 11))
        assertFalse(newer.copy(signers = setOf("other")).updates(installed, offeredVersion = 11))
        assertFalse(newer.copy(signers = setOf("signer", "other")).updates(installed, offeredVersion = 11))
        assertFalse(newer.copy(signers = emptySet()).updates(installed.copy(signers = emptySet()), offeredVersion = 11))
    }

    @Test
    fun anUpdateHandsOverTheCompileProfilePackedInItAndOneWithoutAProfileStillInstalls() {
        fun apk(vararg entries: Pair<String, ByteArray>): File = File.createTempFile("update", ".apk").apply {
            deleteOnExit()
            ZipOutputStream(outputStream()).use { zip ->
                for ((name, bytes) in entries) {
                    zip.putNextEntry(ZipEntry(name))
                    zip.write(bytes)
                }
            }
        }
        val profile = byteArrayOf(1, 2, 3)
        val code = "classes.dex" to byteArrayOf(9)
        assertArrayEquals(profile, compileProfile(apk(code, "assets/update/base.dm" to profile)))
        assertNull(compileProfile(apk(code)))
    }
}
