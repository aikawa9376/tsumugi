package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.PreviewPort
import org.junit.Assert.assertEquals
import org.junit.Test

class PreviewTest {
    @Test fun activePortOffersStop() {
        assertEquals("Stop 3000", previewLabel(3000u, 3000u))
        assertEquals("Open 3000", previewLabel(3000u, null))
    }

    @Test fun aSheetRowNamesThePortAndOffersToOpenOrStopIt() {
        assertEquals("3000 · node", portLabel(PreviewPort(3000u, "node")))
        assertEquals("Open", previewAction(3000u, 4000u))
        assertEquals("Stop", previewAction(3000u, 3000u))
    }
}
