package com.ultradisplay.app

import com.ultradisplay.app.ui.StreamResolution
import org.junit.Assert.assertEquals
import org.junit.Test

class StreamResolutionTest {
    @Test
    fun sizesKeepTheTabletShape() {
        assertEquals(2560 to 1600, StreamResolution.FULL.sizeFor(2560, 1600))
        assertEquals(1920 to 1200, StreamResolution.HIGH.sizeFor(2560, 1600))
        assertEquals(1600 to 1000, StreamResolution.MEDIUM.sizeFor(2560, 1600))
        assertEquals(1280 to 800, StreamResolution.LOW.sizeFor(2560, 1600))
    }

    @Test
    fun portraitScreensGiveLandscapeSizes() {
        assertEquals(1600 to 1000, StreamResolution.MEDIUM.sizeFor(1600, 2560))
    }

    @Test
    fun neverBelowMinimumOrAboveNative() {
        // 50% of 1920 is 960, below the 1280 floor.
        assertEquals(1280 to 720, StreamResolution.LOW.sizeFor(1920, 1080))
        // A small screen keeps its own size.
        assertEquals(1024 to 600, StreamResolution.LOW.sizeFor(1024, 600))
    }

    @Test
    fun sidesAreEven() {
        val (w, h) = StreamResolution.HIGH.sizeFor(2388, 1668)
        assertEquals(0, w % 2)
        assertEquals(0, h % 2)
    }

    @Test
    fun unknownNameFallsBackToFull() {
        assertEquals(StreamResolution.FULL, StreamResolution.fromName(null))
        assertEquals(StreamResolution.FULL, StreamResolution.fromName("bogus"))
        assertEquals(StreamResolution.LOW, StreamResolution.fromName("LOW"))
    }
}
