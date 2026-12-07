package com.ultradisplay.app.input

import android.annotation.SuppressLint
import android.content.Context
import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager

/** Pure mapping from the tablet keyboard to what the PC gets; unit-tested. */
object RemoteKeyMapping {
    const val VK_BACK = 0x08
    const val VK_TAB = 0x09
    const val VK_ENTER = 0x0D
    const val VK_ESC = 0x1B
    const val VK_SPACE = 0x20
    const val VK_PAGE_UP = 0x21
    const val VK_PAGE_DOWN = 0x22
    const val VK_END = 0x23
    const val VK_HOME = 0x24
    const val VK_LEFT = 0x25
    const val VK_UP = 0x26
    const val VK_RIGHT = 0x27
    const val VK_DOWN = 0x28
    const val VK_DELETE = 0x2E

    /** Android key codes that become a Windows key press rather than typed text. */
    fun vkForKeyCode(keyCode: Int): Int? = when (keyCode) {
        KeyEvent.KEYCODE_DEL -> VK_BACK
        KeyEvent.KEYCODE_FORWARD_DEL -> VK_DELETE
        KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> VK_ENTER
        KeyEvent.KEYCODE_TAB -> VK_TAB
        KeyEvent.KEYCODE_ESCAPE -> VK_ESC
        KeyEvent.KEYCODE_DPAD_LEFT -> VK_LEFT
        KeyEvent.KEYCODE_DPAD_RIGHT -> VK_RIGHT
        KeyEvent.KEYCODE_DPAD_UP -> VK_UP
        KeyEvent.KEYCODE_DPAD_DOWN -> VK_DOWN
        KeyEvent.KEYCODE_MOVE_HOME -> VK_HOME
        KeyEvent.KEYCODE_MOVE_END -> VK_END
        KeyEvent.KEYCODE_PAGE_UP -> VK_PAGE_UP
        KeyEvent.KEYCODE_PAGE_DOWN -> VK_PAGE_DOWN
        else -> null
    }

    /** What one piece of text turns into on the PC. */
    sealed interface Out {
        /** One UTF-16 code unit typed as text. */
        data class Text(val unit: Int) : Out
        /** One Windows virtual key pressed and released. */
        data class Key(val vk: Int) : Out
    }

    /** Text to send: line breaks become Enter, tabs become Tab, the rest is typed as-is (surrogates in order). */
    fun textToOut(text: CharSequence): List<Out> {
        val out = ArrayList<Out>(text.length)
        var i = 0
        while (i < text.length) {
            when (val c = text[i]) {
                '\r' -> {
                    out += Out.Key(VK_ENTER)
                    if (i + 1 < text.length && text[i + 1] == '\n') i++
                }
                '\n' -> out += Out.Key(VK_ENTER)
                '\t' -> out += Out.Key(VK_TAB)
                else -> out += Out.Text(c.code)
            }
            i++
        }
        return out
    }

    /**
     * Turns a change of the keyboard's "composing" word (the underlined word some keyboards
     * build letter by letter) into edits on the PC: Backspaces for what was removed, then the
     * new text. Only the part after the common start is retyped.
     */
    fun composeDelta(old: CharSequence, new: CharSequence): Pair<Int, String> {
        var common = 0
        val max = minOf(old.length, new.length)
        while (common < max && old[common] == new[common]) common++
        // Don't split a surrogate pair.
        if (common > 0 && common < max && Character.isHighSurrogate(old[common - 1])) common--
        return (old.length - common) to new.substring(common)
    }
}

/**
 * Invisible view that owns the tablet's on-screen keyboard while it types into the PC.
 * Everything the keyboard sends goes straight to the PC; nothing is kept here.
 */
@SuppressLint("ViewConstructor")
class RemoteKeyboardView(
    context: Context,
    /** One UTF-16 code unit to type on the PC. */
    private val sendText: (unit: Int) -> Unit,
    /** One Windows virtual key to press on the PC. */
    private val sendKey: (vk: Int) -> Unit,
) : View(context) {
    private val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }

    override fun onCheckIsTextEditor(): Boolean = true

    fun show() {
        requestFocus()
        imm.restartInput(this)
        imm.showSoftInput(this, 0)
    }

    fun hide() {
        imm.hideSoftInputFromWindow(windowToken, 0)
        clearFocus()
    }

    private fun send(out: List<RemoteKeyMapping.Out>) {
        for (o in out) when (o) {
            is RemoteKeyMapping.Out.Text -> sendText(o.unit)
            is RemoteKeyMapping.Out.Key -> sendKey(o.vk)
        }
    }

    private fun backspaces(n: Int) = repeat(n) { sendKey(RemoteKeyMapping.VK_BACK) }

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection {
        // Visible-password + no suggestions: most keyboards then send each key at once,
        // without autocorrect or a word that's only "committed" later.
        outAttrs.inputType = InputType.TYPE_CLASS_TEXT or
            InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or
            InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        outAttrs.imeOptions = EditorInfo.IME_ACTION_NONE or
            EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            EditorInfo.IME_FLAG_NO_FULLSCREEN or
            EditorInfo.IME_FLAG_NO_ENTER_ACTION
        outAttrs.initialSelStart = 0
        outAttrs.initialSelEnd = 0
        return object : BaseInputConnection(this, false) {
            /** What the PC currently shows of the keyboard's composing word. */
            private var composing: String = ""

            override fun setComposingText(text: CharSequence, newCursorPosition: Int): Boolean {
                val (del, add) = RemoteKeyMapping.composeDelta(composing, text)
                backspaces(del)
                send(RemoteKeyMapping.textToOut(add))
                composing = text.toString()
                return true
            }

            override fun finishComposingText(): Boolean {
                composing = ""
                return true
            }

            override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
                val (del, add) = RemoteKeyMapping.composeDelta(composing, text)
                backspaces(del)
                send(RemoteKeyMapping.textToOut(add))
                composing = ""
                return true
            }

            override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
                backspaces(beforeLength.coerceIn(0, 64))
                repeat(afterLength.coerceIn(0, 64)) { sendKey(RemoteKeyMapping.VK_DELETE) }
                return true
            }

            override fun sendKeyEvent(event: KeyEvent): Boolean {
                if (event.action != KeyEvent.ACTION_DOWN) return true
                val vk = RemoteKeyMapping.vkForKeyCode(event.keyCode)
                if (vk != null) {
                    sendKey(vk)
                } else {
                    val ch = event.unicodeChar
                    if (ch != 0) send(RemoteKeyMapping.textToOut(String(Character.toChars(ch))))
                }
                return true
            }

            override fun performEditorAction(actionCode: Int): Boolean {
                sendKey(RemoteKeyMapping.VK_ENTER)
                return true
            }

            // Nothing is kept on this side, so the keyboard never sees old text to "fix".
            override fun getTextBeforeCursor(n: Int, flags: Int): CharSequence = ""
            override fun getTextAfterCursor(n: Int, flags: Int): CharSequence = ""
        }
    }
}
