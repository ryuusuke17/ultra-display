package com.ultradisplay.app

import android.view.KeyEvent
import com.ultradisplay.app.input.RemoteKeyMapping
import com.ultradisplay.app.input.RemoteKeyMapping.Out
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class RemoteKeyboardTest {
    @Test
    fun textBecomesUnicodeUnitsWithEnterAndTab() {
        assertEquals(
            listOf(Out.Text('H'.code), Out.Text('é'.code), Out.Key(RemoteKeyMapping.VK_TAB), Out.Key(RemoteKeyMapping.VK_ENTER)),
            RemoteKeyMapping.textToOut("Hé\t\n")
        )
        // CRLF is one Enter.
        assertEquals(listOf(Out.Key(RemoteKeyMapping.VK_ENTER)), RemoteKeyMapping.textToOut("\r\n"))
    }

    @Test
    fun emojiIsSentAsSurrogatePairInOrder() {
        assertEquals(listOf(Out.Text(0xD83D), Out.Text(0xDE00)), RemoteKeyMapping.textToOut("😀"))
    }

    @Test
    fun keyCodesMapToWindowsKeys() {
        assertEquals(RemoteKeyMapping.VK_BACK, RemoteKeyMapping.vkForKeyCode(KeyEvent.KEYCODE_DEL))
        assertEquals(RemoteKeyMapping.VK_DELETE, RemoteKeyMapping.vkForKeyCode(KeyEvent.KEYCODE_FORWARD_DEL))
        assertEquals(RemoteKeyMapping.VK_ENTER, RemoteKeyMapping.vkForKeyCode(KeyEvent.KEYCODE_ENTER))
        assertEquals(RemoteKeyMapping.VK_LEFT, RemoteKeyMapping.vkForKeyCode(KeyEvent.KEYCODE_DPAD_LEFT))
        assertNull(RemoteKeyMapping.vkForKeyCode(KeyEvent.KEYCODE_A))
    }

    @Test
    fun composingWordOnlyRetypesTheChangedEnd() {
        assertEquals(0 to "lo", RemoteKeyMapping.composeDelta("hel", "hello"))
        assertEquals(1 to "", RemoteKeyMapping.composeDelta("hel", "he"))
        assertEquals(2 to "he", RemoteKeyMapping.composeDelta("teh", "the"))
        assertEquals(0 to "a", RemoteKeyMapping.composeDelta("", "a"))
    }
}
