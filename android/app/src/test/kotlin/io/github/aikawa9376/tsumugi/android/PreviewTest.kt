package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Test

class PreviewTest {
    @Test fun activePortOffersStop() {
        assertEquals("Stop 3000", previewLabel(3000u, 3000u))
        assertEquals("Open 3000", previewLabel(3000u, null))
    }
}
