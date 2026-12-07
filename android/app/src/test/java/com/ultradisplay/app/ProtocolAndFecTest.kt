package com.ultradisplay.app

import com.ultradisplay.app.protocol.AssembledFrame
import com.ultradisplay.app.protocol.FrameReassembler
import com.ultradisplay.app.protocol.ReedSolomonFec
import com.ultradisplay.app.protocol.UltraCrypto
import com.ultradisplay.app.protocol.UltraProtocol
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

class ProtocolAndFecTest {
    @Test
    fun cauchyCrossLanguageVectorMatchesRustAndSpec() {
        val input = "UltraDisplay-FEC-Vector-0123456789ABCDEF".toByteArray(Charsets.US_ASCII)
        val k = 4
        val shardSize = 10
        val dataShards = Array(k) { j ->
            input.copyOfRange(j * shardSize, (j + 1) * shardSize)
        }
        val p0 = ReedSolomonFec.encodeParityShard(dataShards, k, 0, shardSize)
        val p1 = ReedSolomonFec.encodeParityShard(dataShards, k, 1, shardSize)

        val hexP0 = p0.joinToString("") { "%02x".format(it) }
        val hexP1 = p1.joinToString("") { "%02x".format(it) }
        assertEquals("02880be4ffeddac5c299", hexP0)
        assertEquals("85f1250f3ad9ec5a10fe", hexP1)

        // Drop data shards 0 and 2 and reconstruct using 1, 3, P0, P1
        val shards = arrayOf<ByteArray?>(null, dataShards[1], null, dataShards[3], p0, p1)
        val sizes = intArrayOf(0, 10, 0, 10, 10, 10)
        val recovered = ReedSolomonFec.reconstructFrame(k, input.size, shards, sizes)
        assertNotNull(recovered)
        assertArrayEquals(input, recovered)
    }

    @Test
    fun headerAndFeedbackRoundTrip() {
        val fb = UltraProtocol.FeedbackTelemetry(
            lastFrameId = 99L,
            lastFrameSendUs = 10_000L,
            lastFrameRecvUs = 14_500L,
            lossPermille = 12,
            fecRecovered = 3,
            decodeUs = 4200,
            requestIdr = true
        )
        val pkt = UltraProtocol.encodeFeedbackPacket(fb, 9L, 14_550L)
        val hdr = UltraProtocol.parseHeader(pkt, 0, pkt.size)
        assertNotNull(hdr)
        assertEquals(UltraProtocol.MSG_FEEDBACK, hdr!!.msgType)
        assertEquals(9L, hdr.seq)
        assertEquals(14_550L, hdr.timestampUs)
    }

    @Test
    fun cursorShapeRleMatchesCrossLanguageVector() {
        val rleHex = "02ffffffff010000000001000000ff"
        val rleBytes = rleHex.chunked(2).map { it.toInt(16).toByte() }.toByteArray()
        val pkt = ByteArray(UltraProtocol.HEADER_SIZE + 14 + rleBytes.size)
        val bb = ByteBuffer.wrap(pkt).order(ByteOrder.LITTLE_ENDIAN)
        bb.putShort(UltraProtocol.MAGIC_VER)
        bb.put(UltraProtocol.MSG_CURSOR_SHAPE)
        bb.put(UltraProtocol.FLAG_PRIORITY.toByte())
        bb.putInt(1)
        bb.putLong(500L)
        bb.putShort(0x1234.toShort())
        bb.putShort(2)
        bb.putShort(2)
        bb.putShort(1)
        bb.putShort(0)
        bb.put(1.toByte()) // encoding = RLE
        bb.put(0.toByte())
        bb.putShort(rleBytes.size.toShort())
        System.arraycopy(rleBytes, 0, pkt, UltraProtocol.HEADER_SIZE + 14, rleBytes.size)

        val shape = UltraProtocol.parseCursorShape(pkt, 0, pkt.size)
        assertNotNull(shape)
        assertEquals(0x1234, shape!!.shapeId)
        assertEquals(2, shape.width)
        assertEquals(2, shape.height)
        assertEquals(1, shape.hotspotX)
        assertEquals(0, shape.hotspotY)
        assertArrayEquals(
            byteArrayOf(
                0xFF.toByte(), 0xFF.toByte(), 0xFF.toByte(), 0xFF.toByte(),
                0xFF.toByte(), 0xFF.toByte(), 0xFF.toByte(), 0xFF.toByte(),
                0, 0, 0, 0,
                0, 0, 0, 0xFF.toByte()
            ),
            shape.rgba
        )
    }

    @Test
    fun frameReassemblerTracksLossPermilleAndTriggersIdrOnIncompleteEviction() {
        val reassembler = FrameReassembler()
        val dummy = ByteArray(10) { 0x5A }
        // Feed 1 of 2 shards for frames 1..9 so 8-slot ring eviction triggers unrecovered drop
        for (fid in 1L..9L) {
            val shard = UltraProtocol.VideoShard(
                header = UltraProtocol.PacketHeader(UltraProtocol.MSG_VIDEO_SHARD, 0, fid, fid * 1000L),
                shardIdx = 0,
                dataShards = 2,
                parityShards = 0,
                totalFrameLen = 20,
                payload = dummy,
                payloadOffset = 0,
                payloadLength = 10
            )
            reassembler.onShard(shard, fid * 1000L + 500L)
        }
        val stats = reassembler.consumeWindowStats()
        assertEquals(500, stats.lossPermille)
        assertTrue(stats.needsIdr)

        // Second consume resets cleanly
        val clean = reassembler.consumeWindowStats()
        assertEquals(0, clean.lossPermille)
        assertFalse(clean.needsIdr)
    }

    @Test
    fun penTouchAndRelativePacketsEncodeExactLittleEndianLayout() {
        val penPkt = UltraProtocol.encodePenInputPacket(
            UltraProtocol.PenInput(
                penFlags = UltraProtocol.PEN_FLAG_INRANGE or UltraProtocol.PEN_FLAG_INCONTACT or UltraProtocol.PEN_FLAG_DOWN,
                normX = 32768,
                normY = 16384,
                pressure = 768,
                tiltX = -35,
                tiltY = 22,
                clientEventUs = 123_456L
            ),
            seq = 7L,
            tsUs = 888_888L
        )
        assertEquals(32, penPkt.size)
        val penHdr = UltraProtocol.parseHeader(penPkt, 0, penPkt.size)!!
        assertEquals(UltraProtocol.MSG_PEN_INPUT, penHdr.msgType)
        val pbb = ByteBuffer.wrap(penPkt, UltraProtocol.HEADER_SIZE, 16).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(7, pbb.short.toInt())
        assertEquals(32768, pbb.short.toInt() and 0xFFFF)
        assertEquals(16384, pbb.short.toInt() and 0xFFFF)
        assertEquals(768, pbb.short.toInt() and 0xFFFF)
        assertEquals(-35, pbb.get().toInt())
        assertEquals(22, pbb.get().toInt())

        val touchPkt = UltraProtocol.encodeTouchInputPacket(
            UltraProtocol.TouchInput(
                listOf(
                    UltraProtocol.TouchContact(1, UltraProtocol.TOUCH_STATE_DOWN, 100, 200),
                    UltraProtocol.TouchContact(2, UltraProtocol.TOUCH_STATE_MOVE, 300, 400)
                )
            ),
            seq = 8L,
            tsUs = 777L
        )
        assertEquals(34, touchPkt.size)
        assertEquals(UltraProtocol.MSG_TOUCH_INPUT, UltraProtocol.parseHeader(touchPkt, 0, touchPkt.size)!!.msgType)

        val relPkt = UltraProtocol.encodeRelativeInputPacket(
            UltraProtocol.RelativeInput(
                kind = UltraProtocol.REL_KIND_KEY_CHORD,
                buttonsOrMods = UltraProtocol.MOD_CTRL,
                dxOrVk = 0x5A
            ),
            seq = 9L,
            tsUs = 999L
        )
        assertEquals(28, relPkt.size)
        assertEquals(UltraProtocol.MSG_RELATIVE_INPUT, UltraProtocol.parseHeader(relPkt, 0, relPkt.size)!!.msgType)

        // Text kind: one UTF-16 unit as raw u16 in dxOrVk (bytes 18..19), matching Rust KIND_TEXT = 2.
        val textPkt = UltraProtocol.encodeRelativeInputPacket(
            UltraProtocol.RelativeInput(kind = UltraProtocol.REL_KIND_TEXT, buttonsOrMods = 0, dxOrVk = 0xD83D),
            seq = 10L,
            tsUs = 1_000L
        )
        assertEquals(28, textPkt.size)
        assertEquals(2, textPkt[16].toInt())
        assertEquals(0x3D, textPkt[18].toInt() and 0xFF)
        assertEquals(0xD8, textPkt[19].toInt() and 0xFF)
    }

    @Test
    fun x25519AndChaCha20Poly1305MatchRustCrossLanguageVector() {
        val hostSk = ByteArray(32) { (0x10 + it).toByte() }
        val clientSk = ByteArray(32) { (0x40 + it).toByte() }
        val host = UltraCrypto.Keypair.fromBytes(hostSk)
        val client = UltraCrypto.Keypair.fromBytes(clientSk)

        assertEquals("2J47rXlDfb7Z+ENBgwT0YP8Fx/6B/kqVd6gEy5Nn/2Y=", host.publicB64())
        assertEquals("eaYx7t4b+cmPEgMs3q3Q56B5OY/HhriMyEbsia+FpRo=", client.publicB64())

        val (hostCipher, hostProof) = host.deriveSession(
            peerPubB64 = client.publicB64(),
            pin = "482910",
            clientPubB64 = client.publicB64(),
            hostPubB64 = host.publicB64()
        )!!
        val (clientCipher, clientProof) = client.deriveSession(
            peerPubB64 = host.publicB64(),
            pin = "482910",
            clientPubB64 = client.publicB64(),
            hostPubB64 = host.publicB64()
        )!!

        assertEquals("q8Fyj2lRRnfV0qgGK+oc+Vn33IQ9u/7l6E8zWd2pyMY=", hostProof)
        assertEquals(hostProof, clientProof)

        val ct = hostCipher.encryptTyped(0x01, 7L, 0, "UltraDisplay-AEAD-Vector".toByteArray(Charsets.UTF_8))
        val ctHex = ct.joinToString("") { "%02x".format(it) }
        assertEquals(
            "e1f2929932520c1766a43f29f98ff634b6f1ede52177bff2b4ada73240f914f37c2399ff1850e0b8",
            ctHex
        )

        val pt = clientCipher.decryptTyped(0x01, 7L, 0, ct)
        assertNotNull(pt)
        assertEquals("UltraDisplay-AEAD-Vector", String(pt!!, Charsets.UTF_8))

        val tampered = ct.copyOf().apply { this[lastIndex] = (this[lastIndex].toInt() xor 0xFF).toByte() }
        assertNull(clientCipher.decryptTyped(0x01, 7L, 0, tampered))

        val penPkt = UltraProtocol.encodePenInputPacket(
            UltraProtocol.PenInput(
                penFlags = UltraProtocol.PEN_FLAG_INRANGE,
                normX = 1111,
                normY = 2222,
                pressure = 512,
                tiltX = 10,
                tiltY = -10,
                clientEventUs = 555L
            ),
            seq = 12L,
            tsUs = 9000L
        )
        val encryptedPen = UltraCrypto.encryptPacketInPlace(clientCipher, 1, penPkt)
        val hdr = UltraProtocol.parseHeader(encryptedPen, 0, encryptedPen.size)!!
        assertTrue((hdr.flags and UltraProtocol.FLAG_ENCRYPTED) != 0)
        val decryptedPayload = UltraCrypto.decryptPacketPayload(
            hostCipher,
            1,
            hdr,
            encryptedPen,
            UltraProtocol.HEADER_SIZE,
            encryptedPen.size - UltraProtocol.HEADER_SIZE
        )!!
        assertEquals(16, decryptedPayload.size)
    }

    @Test
    fun pairingCodeUriParsesCleanly() {
        val uri = "UD1:192.168.42.10:47990:482910:2J47rXlDfb7Z+ENBgwT0YP8Fx/6B/kqVd6gEy5Nn/2Y="
        val parsed = UltraCrypto.PairingCode.parse(uri)
        assertNotNull(parsed)
        assertEquals("192.168.42.10", parsed!!.ip)
        assertEquals(47990, parsed.port)
        assertEquals("482910", parsed.pin)
        assertEquals("2J47rXlDfb7Z+ENBgwT0YP8Fx/6B/kqVd6gEy5Nn/2Y=", parsed.hostPubKeyB64)

        assertNull(UltraCrypto.PairingCode.parse("UD1:192.168.1.1:47990:123:short"))
        assertNull(UltraCrypto.PairingCode.parse("bad-uri"))
    }

    @Test
    fun reconstructsLarge240KbWifiIdrFrameWith200Shards() {
        val k = 200
        val m = 20
        val shardSize = 1200
        val totalLen = k * shardSize
        val original = ByteArray(totalLen) { ((it * 31 + 7) and 0xFF).toByte() }
        val dataShards = Array(k) { j ->
            original.copyOfRange(j * shardSize, (j + 1) * shardSize)
        }
        val shards = Array<ByteArray?>(k + m) { null }
        val sizes = IntArray(k + m)
        for (j in 0 until k) {
            if (j < 10) continue // simulate 10 dropped data shards in Wi-Fi burst
            shards[j] = dataShards[j]
            sizes[j] = shardSize
        }
        for (i in 0 until m) {
            shards[k + i] = ReedSolomonFec.encodeParityShard(dataShards, k, i, shardSize)
            sizes[k + i] = shardSize
        }
        val recovered = ReedSolomonFec.reconstructFrame(k, totalLen, shards, sizes)
        assertNotNull(recovered)
        assertTrue(original.contentEquals(recovered!!))
    }

    @Test
    fun reassemblesHuge500KbSceneCutFrameOverUdpWithoutFecLimit() {
        val k = 360
        val totalLen = 500_000
        val shardSize = (totalLen + k - 1) / k
        val original = ByteArray(totalLen) { ((it * 17 + 3) and 0xFF).toByte() }
        val reassembler = FrameReassembler()
        var assembled: AssembledFrame? = null
        for (j in 0 until k) {
            val start = j * shardSize
            val end = minOf(start + shardSize, totalLen)
            val payload = ByteArray(shardSize)
            if (start < totalLen) {
                System.arraycopy(original, start, payload, 0, end - start)
            }
            val shard = UltraProtocol.VideoShard(
                header = UltraProtocol.PacketHeader(UltraProtocol.MSG_VIDEO_SHARD, UltraProtocol.FLAG_IDR, 42L, 123456L),
                shardIdx = j,
                dataShards = k,
                parityShards = 0,
                totalFrameLen = totalLen,
                payload = payload,
                payloadOffset = 0,
                payloadLength = shardSize
            )
            assembled = reassembler.onShard(shard, 123500L)
        }
        assertNotNull(assembled)
        assertTrue(original.contentEquals(assembled!!.bytes))
    }
}
