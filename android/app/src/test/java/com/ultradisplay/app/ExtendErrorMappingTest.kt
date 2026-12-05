package com.ultradisplay.app

import com.ultradisplay.app.transport.extendErrorMessage
import com.ultradisplay.app.transport.isExtendErrorCode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ExtendErrorMappingTest {

    @Test
    fun mapsKnownExtendCodes() {
        assertEquals(
            "This PC (ARM64 + Secure Boot) blocks the virtual display driver. Use Mirror, or a second monitor/dummy plug.",
            extendErrorMessage("EXTEND_DRIVER_BLOCKED")
        )
        assertEquals("Virtual Display Driver is not installed on the PC.", extendErrorMessage("EXTEND_NO_DRIVER"))
        assertEquals("The virtual monitor did not attach on the PC.", extendErrorMessage("EXTEND_NOT_ATTACHED"))
        assertEquals("Windows refused to extend the desktop.", extendErrorMessage("EXTEND_TOPOLOGY_FAILED"))
        assertEquals(
            "Extend mode requires Virtual Display Driver or dummy plug on PC",
            extendErrorMessage("EXTEND_NO_VDD")
        )
    }

    @Test
    fun matchesCodeWithAppendedDetail() {
        assertEquals(
            extendErrorMessage("EXTEND_DRIVER_BLOCKED"),
            extendErrorMessage("EXTEND_DRIVER_BLOCKED: pnputil 0x800B0109")
        )
        assertEquals(
            extendErrorMessage("EXTEND_TOPOLOGY_FAILED"),
            extendErrorMessage("EXTEND_TOPOLOGY_FAILED:SetDisplayConfig=87")
        )
    }

    @Test
    fun unknownExtendCodeStillGetsMessage() {
        val msg = extendErrorMessage("EXTEND_SOMETHING_NEW: detail")
        assertNotNull(msg)
        assertTrue(msg!!.contains("EXTEND_SOMETHING_NEW"))
    }

    @Test
    fun nonExtendCodesAreNotMapped() {
        assertNull(extendErrorMessage("INVALID_PIN"))
        assertNull(extendErrorMessage("NEED_PIN_PROOF"))
        assertNull(extendErrorMessage(""))
    }

    @Test
    fun extendCodeDetectionDrivesRecoveryCard() {
        listOf(
            "EXTEND_DRIVER_BLOCKED",
            "EXTEND_NO_DRIVER: detail",
            "EXTEND_NOT_ATTACHED",
            "EXTEND_TOPOLOGY_FAILED",
            "EXTEND_NO_VDD"
        ).forEach { assertTrue(it, isExtendErrorCode(it)) }
        assertFalse(isExtendErrorCode(null))
        assertFalse(isExtendErrorCode("INVALID_PIN"))
        // Transport errors carry no host code, even if the text mentions Extend.
        assertFalse(isExtendErrorCode("No response from PC"))
    }
}
