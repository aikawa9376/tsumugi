package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Test

class PromptImagesTest {
    @Test
    fun images_fit_within_2048_pixels_on_the_longer_edge_without_enlargement() {
        assertEquals(2048 to 1536, fitPromptImage(8000, 6000))
        assertEquals(1536 to 2048, fitPromptImage(6000, 8000))
        assertEquals(640 to 480, fitPromptImage(640, 480))
        assertEquals(1 to 2048, fitPromptImage(1, 10000))
    }
}
