package com.ultradisplay.app

import com.ultradisplay.app.protocol.UltraProtocol
import com.ultradisplay.app.transport.friendlyNetworkError
import com.ultradisplay.app.ui.QualityPreset
import com.ultradisplay.app.ui.parsePcAddress
import com.ultradisplay.app.ui.splitDetails
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ConnectUiLogicTest {
    @Test
    fun parsesAddressesWithAndWithoutPort() {
        assertEquals("192.168.1.20" to UltraProtocol.DEFAULT_PORT, parsePcAddress("192.168.1.20", "").first)
        assertEquals("192.168.1.20" to 48791, parsePcAddress(" 192.168.1.20:48791 ", "48790").first)
        assertEquals("my-pc.local" to 48790, parsePcAddress("my-pc.local", "48790").first)
    }

    @Test
    fun rejectsBadAddresses() {
        assertNotNull(parsePcAddress("", "48790").second)
        assertNotNull(parsePcAddress("192.168.1.300", "48790").second)
        assertNotNull(parsePcAddress("192.168.1", "48790").second)
        assertNotNull(parsePcAddress("192.168.1.20", "70000").second)
        assertNotNull(parsePcAddress("bad host", "48790").second)
    }

    @Test
    fun friendlyErrorsKeepTheRawDetail() {
        val msg = friendlyNetworkError(java.net.ConnectException("connect failed: ECONNREFUSED (Connection refused)"))
        val (headline, details) = splitDetails(msg)
        assertTrue(headline.contains("refused"))
        assertEquals("connect failed: ECONNREFUSED (Connection refused)", details)
        assertNull(splitDetails("plain message").second)
    }

    @Test
    fun presetsMatchTheirValues() {
        assertEquals(QualityPreset.SMOOTH, QualityPreset.matching(120, 40))
        assertNull(QualityPreset.matching(120, 45))
    }
}
