package com.ultradisplay.app.protocol

import org.json.JSONArray
import org.json.JSONObject
import java.nio.ByteBuffer
import java.nio.ByteOrder

object UltraProtocol {
    const val MAGIC_VER: Short = 0x5541.toShort()
    const val HEADER_SIZE = 16
    const val VIDEO_SHARD_SUBHEADER_SIZE = 12
    const val MAX_SHARD_PAYLOAD = 1200
    const val DISCOVERY_PORT = 48789
    const val DEFAULT_PORT = 48790
    const val DISCOVERY_MAGIC = "ULTRADISPLAY_V1"

    const val MSG_VIDEO_SHARD: Byte = 0x01
    const val MSG_CURSOR_POS: Byte = 0x02
    const val MSG_CURSOR_SHAPE: Byte = 0x03
    const val MSG_PEN_INPUT: Byte = 0x04
    const val MSG_TOUCH_INPUT: Byte = 0x05
    const val MSG_FEEDBACK: Byte = 0x06
    const val MSG_HANDSHAKE: Byte = 0x07
    const val MSG_PING: Byte = 0x08
    const val MSG_PONG: Byte = 0x09
    const val MSG_RELATIVE_INPUT: Byte = 0x0A

    const val FLAG_IDR = 1 shl 0
    const val FLAG_CODEC_CONFIG = 1 shl 1
    const val FLAG_ENCRYPTED = 1 shl 2
    const val FLAG_PARITY_SHARD = 1 shl 3
    const val FLAG_PRIORITY = 1 shl 4
    const val FLAG_CODEC_HEVC = 1 shl 5

    const val PEN_FLAG_INRANGE = 1 shl 0
    const val PEN_FLAG_INCONTACT = 1 shl 1
    const val PEN_FLAG_DOWN = 1 shl 2
    const val PEN_FLAG_UP = 1 shl 3
    const val PEN_FLAG_ERASER = 1 shl 4
    const val PEN_FLAG_INVERTED = 1 shl 5
    const val PEN_FLAG_BARREL1 = 1 shl 6
    const val PEN_FLAG_BARREL2 = 1 shl 7
    const val PEN_FLAG_CANCEL = 1 shl 8

    const val TOUCH_STATE_DOWN = 0
    const val TOUCH_STATE_MOVE = 1
    const val TOUCH_STATE_UP = 2
    const val TOUCH_STATE_CANCEL = 3

    const val REL_KIND_MOUSE = 0
    const val REL_KIND_KEY_CHORD = 1
    /** Types one UTF-16 code unit (dxOrVk); surrogate pairs go as two packets in order. */
    const val REL_KIND_TEXT = 2

    const val MOUSE_LEFT_DOWN = 1 shl 0
    const val MOUSE_LEFT_UP = 1 shl 1
    const val MOUSE_RIGHT_DOWN = 1 shl 2
    const val MOUSE_RIGHT_UP = 1 shl 3
    const val MOUSE_MIDDLE_DOWN = 1 shl 4
    const val MOUSE_MIDDLE_UP = 1 shl 5

    const val MOD_CTRL = 1 shl 0
    const val MOD_SHIFT = 1 shl 1
    const val MOD_ALT = 1 shl 2
    const val MOD_WIN = 1 shl 3

    data class PacketHeader(
        val msgType: Byte,
        val flags: Int,
        val seq: Long,
        val timestampUs: Long
    )

    data class VideoShard(
        val header: PacketHeader,
        val shardIdx: Int,
        val dataShards: Int,
        val parityShards: Int,
        val totalFrameLen: Int,
        val payload: ByteArray,
        val payloadOffset: Int,
        val payloadLength: Int
    )

    data class CursorPos(
        val normX: Int,
        val normY: Int,
        val visible: Boolean,
        val shapeId: Int
    )

    data class CursorShape(
        val shapeId: Int,
        val width: Int,
        val height: Int,
        val hotspotX: Int,
        val hotspotY: Int,
        val rgba: ByteArray
    )

    data class FeedbackTelemetry(
        val lastFrameId: Long,
        val lastFrameSendUs: Long,
        val lastFrameRecvUs: Long,
        val lossPermille: Int,
        val fecRecovered: Int,
        val decodeUs: Int,
        val requestIdr: Boolean
    )

    data class PenInput(
        val penFlags: Int,
        val normX: Int,
        val normY: Int,
        val pressure: Int,
        val tiltX: Int,
        val tiltY: Int,
        val clientEventUs: Long
    )

    data class TouchContact(
        val contactId: Int,
        val state: Int,
        val normX: Int,
        val normY: Int
    )

    data class TouchInput(
        val contacts: List<TouchContact>
    )

    data class RelativeInput(
        val kind: Int,
        val buttonsOrMods: Int,
        val dxOrVk: Int,
        val dy: Int = 0,
        val wheelY: Int = 0,
        val wheelX: Int = 0
    )

    data class ControlHandshake(
        val role: String,
        val mode: String,
        val width: Int,
        val height: Int,
        val fps: Int,
        val codecs: List<String>,
        val maxBitrateKbps: Int,
        val deviceName: String,
        val pubKeyB64: String = "",
        val pinProof: String = "",
        val rawLan: Boolean = false,
        val monitorIndex: Int = 0,
        val extendPosition: String = "right",
        val error: String = ""
    ) {
        fun toJsonBytes(): ByteArray {
            val obj = JSONObject()
            obj.put("role", role)
            obj.put("mode", mode)
            obj.put("width", width)
            obj.put("height", height)
            obj.put("fps", fps)
            obj.put("codecs", JSONArray(codecs))
            obj.put("max_bitrate_kbps", maxBitrateKbps)
            obj.put("device_name", deviceName)
            obj.put("pub_key_b64", pubKeyB64)
            obj.put("pin_proof", pinProof)
            obj.put("raw_lan", rawLan)
            obj.put("monitor_index", monitorIndex)
            obj.put("extend_position", extendPosition)
            obj.put("error", error)
            return obj.toString().toByteArray(Charsets.UTF_8)
        }

        companion object {
            fun fromJsonBytes(bytes: ByteArray, offset: Int, len: Int): ControlHandshake {
                val obj = JSONObject(String(bytes, offset, len, Charsets.UTF_8))
                val codecsArr = obj.optJSONArray("codecs")
                val codecs = buildList {
                    if (codecsArr != null) {
                        for (i in 0 until codecsArr.length()) add(codecsArr.getString(i))
                    }
                }
                return ControlHandshake(
                    role = obj.optString("role", "host"),
                    mode = obj.optString("mode", "mirror"),
                    width = obj.optInt("width", 1920),
                    height = obj.optInt("height", 1080),
                    fps = obj.optInt("fps", 60),
                    codecs = codecs,
                    maxBitrateKbps = obj.optInt("max_bitrate_kbps", 40_000),
                    deviceName = obj.optString("device_name", "PC"),
                    pubKeyB64 = obj.optString("pub_key_b64", ""),
                    pinProof = obj.optString("pin_proof", ""),
                    rawLan = obj.optBoolean("raw_lan", false),
                    monitorIndex = obj.optInt("monitor_index", 0),
                    extendPosition = obj.optString("extend_position", "right"),
                    error = obj.optString("error", "")
                )
            }
        }
    }

    data class DiscoveredMonitor(
        val index: Int,
        val name: String,
        val width: Int,
        val height: Int,
        val hz: Int,
        val primary: Boolean
    )

    data class DiscoveryBeacon(
        val hostName: String,
        val udpPort: Int,
        val tcpPort: Int,
        val monitors: List<DiscoveredMonitor>,
        val vddInstalled: Boolean,
        val vddBlocked: Boolean = false,
        val arch: String,
        val encrypted: Boolean,
        val hostPubKeyB64: String = ""
    ) {
        companion object {
            fun parse(bytes: ByteArray, length: Int): DiscoveryBeacon? {
                return try {
                    val obj = JSONObject(String(bytes, 0, length, Charsets.UTF_8))
                    if (obj.optString("magic") != DISCOVERY_MAGIC) return null
                    val arr = obj.optJSONArray("monitors")
                    val mons = buildList {
                        if (arr != null) {
                            for (i in 0 until arr.length()) {
                                val m = arr.getJSONObject(i)
                                add(
                                    DiscoveredMonitor(
                                        index = m.optInt("index", i),
                                        name = m.optString("name", "Display ${i + 1}"),
                                        width = m.optInt("width", 1920),
                                        height = m.optInt("height", 1080),
                                        hz = m.optInt("hz", 60),
                                        primary = m.optBoolean("primary", i == 0)
                                    )
                                )
                            }
                        }
                    }
                    DiscoveryBeacon(
                        hostName = obj.optString("host_name", "UltraDisplay-PC"),
                        udpPort = obj.optInt("udp_port", DEFAULT_PORT),
                        tcpPort = obj.optInt("tcp_port", DEFAULT_PORT),
                        monitors = mons,
                        vddInstalled = obj.optBoolean("vdd_installed", false),
                        vddBlocked = obj.optBoolean("vdd_blocked", false),
                        arch = obj.optString("arch", "x64"),
                        encrypted = obj.optBoolean("encrypted", true),
                        hostPubKeyB64 = obj.optString("host_pubkey_b64", "")
                    )
                } catch (_: Throwable) {
                    null
                }
            }
        }
    }

    fun parseHeader(buf: ByteArray, offset: Int, len: Int): PacketHeader? {
        if (len < HEADER_SIZE) return null
        val bb = ByteBuffer.wrap(buf, offset, HEADER_SIZE).order(ByteOrder.LITTLE_ENDIAN)
        if (bb.short != MAGIC_VER) return null
        val msgType = bb.get()
        val flags = bb.get().toInt() and 0xFF
        val seq = bb.int.toLong() and 0xFFFFFFFFL
        val ts = bb.long
        return PacketHeader(msgType, flags, seq, ts)
    }

    fun parseVideoShard(buf: ByteArray, offset: Int, len: Int): VideoShard? {
        val hdr = parseHeader(buf, offset, len) ?: return null
        if (hdr.msgType != MSG_VIDEO_SHARD || len < HEADER_SIZE + VIDEO_SHARD_SUBHEADER_SIZE) return null
        val bb = ByteBuffer.wrap(buf, offset + HEADER_SIZE, VIDEO_SHARD_SUBHEADER_SIZE)
            .order(ByteOrder.LITTLE_ENDIAN)
        val shardIdx = bb.short.toInt() and 0xFFFF
        val dataShards = bb.short.toInt() and 0xFFFF
        val parityShards = bb.short.toInt() and 0xFFFF
        bb.short // reserved
        val totalFrameLen = bb.int
        val payloadOff = offset + HEADER_SIZE + VIDEO_SHARD_SUBHEADER_SIZE
        val payloadLen = len - (HEADER_SIZE + VIDEO_SHARD_SUBHEADER_SIZE)
        return VideoShard(
            header = hdr,
            shardIdx = shardIdx,
            dataShards = dataShards,
            parityShards = parityShards,
            totalFrameLen = totalFrameLen,
            payload = buf,
            payloadOffset = payloadOff,
            payloadLength = payloadLen
        )
    }

    fun parseCursorPos(buf: ByteArray, offset: Int, len: Int): CursorPos? {
        if (len < HEADER_SIZE + 8) return null
        return parseCursorPosPayload(buf, offset + HEADER_SIZE, len - HEADER_SIZE)
    }

    fun parseCursorPosPayload(buf: ByteArray, offset: Int, len: Int): CursorPos? {
        if (len < 8) return null
        val bb = ByteBuffer.wrap(buf, offset, 8).order(ByteOrder.LITTLE_ENDIAN)
        return CursorPos(
            normX = bb.short.toInt() and 0xFFFF,
            normY = bb.short.toInt() and 0xFFFF,
            visible = bb.get().toInt() != 0,
            shapeId = run { bb.get(); bb.short.toInt() and 0xFFFF }
        )
    }

    fun rleDecodeRgba32(src: ByteArray, offset: Int, len: Int, expectedPixels: Int): ByteArray? {
        if (len % 5 != 0 || expectedPixels <= 0 || expectedPixels > 256 * 256) return null
        val out = ByteArray(expectedPixels * 4)
        var outPx = 0
        var pos = offset
        val end = offset + len
        while (pos + 5 <= end) {
            val count = src[pos].toInt() and 0xFF
            if (count == 0 || outPx + count > expectedPixels) return null
            val r = src[pos + 1]
            val g = src[pos + 2]
            val b = src[pos + 3]
            val a = src[pos + 4]
            for (c in 0 until count) {
                val dst = (outPx + c) * 4
                out[dst] = r
                out[dst + 1] = g
                out[dst + 2] = b
                out[dst + 3] = a
            }
            outPx += count
            pos += 5
        }
        return if (outPx == expectedPixels) out else null
    }

    fun parseCursorShape(buf: ByteArray, offset: Int, len: Int): CursorShape? {
        if (len < HEADER_SIZE + 14) return null
        return parseCursorShapePayload(buf, offset + HEADER_SIZE, len - HEADER_SIZE)
    }

    fun parseCursorShapePayload(buf: ByteArray, offset: Int, len: Int): CursorShape? {
        if (len < 14) return null
        val bb = ByteBuffer.wrap(buf, offset, 14).order(ByteOrder.LITTLE_ENDIAN)
        val shapeId = bb.short.toInt() and 0xFFFF
        val width = bb.short.toInt() and 0xFFFF
        val height = bb.short.toInt() and 0xFFFF
        val hotspotX = bb.short.toInt() and 0xFFFF
        val hotspotY = bb.short.toInt() and 0xFFFF
        val encoding = bb.get().toInt() and 0xFF
        bb.get() // pad
        val dataLen = bb.short.toInt() and 0xFFFF
        if (width == 0 || height == 0 || len < 14 + dataLen) return null
        val dataOff = offset + 14
        val expectedPixels = width * height
        val rgba = when (encoding) {
            0 -> {
                if (dataLen != expectedPixels * 4) return null
                buf.copyOfRange(dataOff, dataOff + dataLen)
            }
            1 -> rleDecodeRgba32(buf, dataOff, dataLen, expectedPixels) ?: return null
            else -> return null
        }
        return CursorShape(shapeId, width, height, hotspotX, hotspotY, rgba)
    }

    fun encodeHandshakePacket(hs: ControlHandshake, seq: Long, tsUs: Long): ByteArray {
        val json = hs.toJsonBytes()
        val out = ByteArray(HEADER_SIZE + json.size)
        val bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN)
        bb.putShort(MAGIC_VER)
        bb.put(MSG_HANDSHAKE)
        bb.put(FLAG_PRIORITY.toByte())
        bb.putInt(seq.toInt())
        bb.putLong(tsUs)
        System.arraycopy(json, 0, out, HEADER_SIZE, json.size)
        return out
    }

    fun encodeFeedbackPacket(fb: FeedbackTelemetry, seq: Long, tsUs: Long): ByteArray {
        val out = ByteArray(HEADER_SIZE + 28)
        val bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN)
        bb.putShort(MAGIC_VER)
        bb.put(MSG_FEEDBACK)
        bb.put(FLAG_PRIORITY.toByte())
        bb.putInt(seq.toInt())
        bb.putLong(tsUs)
        bb.putInt(fb.lastFrameId.toInt())
        bb.putLong(fb.lastFrameSendUs)
        bb.putLong(fb.lastFrameRecvUs)
        bb.putShort(fb.lossPermille.toShort())
        bb.putShort(fb.fecRecovered.toShort())
        bb.putShort(fb.decodeUs.toShort())
        bb.put(if (fb.requestIdr) 1.toByte() else 0.toByte())
        bb.put(0.toByte())
        return out
    }

    fun encodePingPacket(seq: Long, tsUs: Long): ByteArray {
        val out = ByteArray(HEADER_SIZE)
        val bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN)
        bb.putShort(MAGIC_VER)
        bb.put(MSG_PING)
        bb.put(FLAG_PRIORITY.toByte())
        bb.putInt(seq.toInt())
        bb.putLong(tsUs)
        return out
    }

    fun encodePenInputPacket(pen: PenInput, seq: Long, tsUs: Long): ByteArray {
        val out = ByteArray(HEADER_SIZE + 16)
        val bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN)
        bb.putShort(MAGIC_VER)
        bb.put(MSG_PEN_INPUT)
        bb.put(FLAG_PRIORITY.toByte())
        bb.putInt(seq.toInt())
        bb.putLong(tsUs)
        bb.putShort(pen.penFlags.toShort())
        bb.putShort(pen.normX.coerceIn(0, 65535).toShort())
        bb.putShort(pen.normY.coerceIn(0, 65535).toShort())
        bb.putShort(pen.pressure.coerceIn(0, 1024).toShort())
        bb.put(pen.tiltX.coerceIn(-90, 90).toByte())
        bb.put(pen.tiltY.coerceIn(-90, 90).toByte())
        bb.putShort(0)
        bb.putInt(pen.clientEventUs.toInt())
        return out
    }

    fun encodeTouchInputPacket(touch: TouchInput, seq: Long, tsUs: Long): ByteArray {
        val count = minOf(touch.contacts.size, 10)
        val out = ByteArray(HEADER_SIZE + 2 + count * 8)
        val bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN)
        bb.putShort(MAGIC_VER)
        bb.put(MSG_TOUCH_INPUT)
        bb.put(FLAG_PRIORITY.toByte())
        bb.putInt(seq.toInt())
        bb.putLong(tsUs)
        bb.put(count.toByte())
        bb.put(0.toByte())
        for (i in 0 until count) {
            val c = touch.contacts[i]
            bb.putShort(c.contactId.toShort())
            bb.put(c.state.toByte())
            bb.put(0.toByte())
            bb.putShort(c.normX.coerceIn(0, 65535).toShort())
            bb.putShort(c.normY.coerceIn(0, 65535).toShort())
        }
        return out
    }

    fun encodeRelativeInputPacket(rel: RelativeInput, seq: Long, tsUs: Long): ByteArray {
        val out = ByteArray(HEADER_SIZE + 12)
        val bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN)
        bb.putShort(MAGIC_VER)
        bb.put(MSG_RELATIVE_INPUT)
        bb.put(FLAG_PRIORITY.toByte())
        bb.putInt(seq.toInt())
        bb.putLong(tsUs)
        bb.put(rel.kind.toByte())
        bb.put(rel.buttonsOrMods.toByte())
        bb.putShort(rel.dxOrVk.toShort())
        bb.putShort(rel.dy.toShort())
        bb.putShort(rel.wheelY.toShort())
        bb.putShort(rel.wheelX.toShort())
        bb.putShort(0)
        return out
    }
}
