package com.ultradisplay.app

import com.ultradisplay.app.transport.hostDisconnectMessage
import com.ultradisplay.app.transport.isExtendErrorCode
import com.ultradisplay.app.transport.isHostDisconnectCode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HostDisconnectTest {
    @Test
    fun recognisesThePcsGoodbye() {
        assertTrue(isHostDisconnectCode("HOST_DISCONNECTED"))
        assertTrue(isHostDisconnectCode("HOST_DISCONNECTED: LAPTOP-SF79CF1B"))
        assertTrue(isHostDisconnectCode(" host_disconnected:x"))
        assertFalse(isHostDisconnectCode(null))
        assertFalse(isHostDisconnectCode(""))
        assertFalse(isHostDisconnectCode("EXTEND_NO_DRIVER"))
        // It is not an Extend failure, so it never shows the "Switch to Mirror" card.
        assertFalse(isExtendErrorCode("HOST_DISCONNECTED: LAPTOP"))
    }

    @Test
    fun statusNamesThePcWhenKnown() {
        assertEquals("LAPTOP-SF79CF1B ended the connection.", hostDisconnectMessage("HOST_DISCONNECTED: LAPTOP-SF79CF1B"))
        assertEquals("The PC ended the connection.", hostDisconnectMessage("HOST_DISCONNECTED"))
        assertEquals("The PC ended the connection.", hostDisconnectMessage("HOST_DISCONNECTED:  "))
    }
}
