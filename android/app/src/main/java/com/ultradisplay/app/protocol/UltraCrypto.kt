package com.ultradisplay.app.protocol

import java.math.BigInteger
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64

/**
 * Pure-Kotlin RFC 7748 X25519 + RFC 8439 ChaCha20-Poly1305 AEAD matching `ultra-proto::crypto`.
 */
object UltraCrypto {
    private val P: BigInteger = BigInteger.ONE.shiftLeft(255).subtract(BigInteger.valueOf(19))
    private val A24: BigInteger = BigInteger.valueOf(121665)
    private val P_MINUS_2: BigInteger = P.subtract(BigInteger.valueOf(2))
    private val X25519_BASEPOINT: ByteArray = ByteArray(32).apply { this[0] = 9 }
    private val secureRandom = SecureRandom()

    data class PairingCode(
        val ip: String,
        val port: Int,
        val pin: String,
        val hostPubKeyB64: String
    ) {
        companion object {
            fun parse(uri: String): PairingCode? {
                val trimmed = uri.trim()
                val parts = trimmed.split(':', limit = 5)
                if (parts.size != 5 || parts[0] != "UD1") return null
                val ip = parts[1].trim()
                val port = parts[2].trim().toIntOrNull() ?: return null
                val pin = parts[3].trim()
                val pub = parts[4].trim()
                if (ip.isEmpty() || port !in 1..65535) return null
                if (pin.length != 6 || !pin.all { it.isDigit() }) return null
                val decoded = try {
                    Base64.getDecoder().decode(pub)
                } catch (_: IllegalArgumentException) {
                    return null
                }
                if (decoded.size != 32) return null
                return PairingCode(ip = ip, port = port, pin = pin, hostPubKeyB64 = pub)
            }
        }
    }

    class Keypair private constructor(
        private val secret: ByteArray,
        val publicBytes: ByteArray
    ) {
        fun publicB64(): String = Base64.getEncoder().encodeToString(publicBytes)

        fun diffieHellmanB64(peerPubB64: String): ByteArray? {
            val raw = try {
                Base64.getDecoder().decode(peerPubB64.trim())
            } catch (_: IllegalArgumentException) {
                return null
            }
            if (raw.size != 32) return null
            return x25519(secret, raw)
        }

        fun deriveCipher(peerPubB64: String, pin: String): SessionCipher? {
            val shared = diffieHellmanB64(peerPubB64) ?: return null
            return SessionCipher.fromSharedSecret(shared, pin)
        }

        fun deriveSession(
            peerPubB64: String,
            pin: String,
            clientPubB64: String,
            hostPubB64: String
        ): Pair<SessionCipher, String>? {
            val shared = diffieHellmanB64(peerPubB64) ?: return null
            val cipher = SessionCipher.fromSharedSecret(shared, pin)
            val proof = computePinProof(shared, pin, clientPubB64, hostPubB64)
            return cipher to proof
        }

        companion object {
            fun generate(): Keypair {
                val sk = ByteArray(32)
                secureRandom.nextBytes(sk)
                return fromBytes(sk)
            }

            fun fromBytes(secret32: ByteArray): Keypair {
                require(secret32.size == 32) { "X25519 secret key must be 32 bytes" }
                val sk = secret32.copyOf()
                val pk = x25519(sk, X25519_BASEPOINT)
                return Keypair(sk, pk)
            }
        }
    }

    class SessionCipher(private val key: ByteArray) {
        init {
            require(key.size == 32) { "ChaCha20-Poly1305 key must be 32 bytes" }
        }

        fun encryptTyped(msgType: Int, seq: Long, dirBit: Int, plaintext: ByteArray): ByteArray {
            val nonce = makeNonce(msgType, seq, dirBit)
            return chacha20Poly1305Encrypt(key, nonce, plaintext)
        }

        fun decryptTyped(
            msgType: Int,
            seq: Long,
            dirBit: Int,
            ciphertextWithTag: ByteArray,
            offset: Int = 0,
            length: Int = ciphertextWithTag.size - offset
        ): ByteArray? {
            val nonce = makeNonce(msgType, seq, dirBit)
            return chacha20Poly1305Decrypt(key, nonce, ciphertextWithTag, offset, length)
        }

        companion object {
            fun fromSharedSecret(sharedSecret: ByteArray, pin: String): SessionCipher {
                val md = MessageDigest.getInstance("SHA-256")
                md.update("ULTRADISPLAY_V1_KEY".toByteArray(Charsets.UTF_8))
                md.update(sharedSecret)
                md.update(pin.toByteArray(Charsets.UTF_8))
                return SessionCipher(md.digest())
            }
        }
    }

    fun computePinProof(
        sharedSecret: ByteArray,
        pin: String,
        clientPubB64: String,
        hostPubB64: String
    ): String {
        val md = MessageDigest.getInstance("SHA-256")
        md.update("ULTRADISPLAY_V1_PIN_PROOF".toByteArray(Charsets.UTF_8))
        md.update(sharedSecret)
        md.update(pin.toByteArray(Charsets.UTF_8))
        md.update(clientPubB64.toByteArray(Charsets.UTF_8))
        md.update(hostPubB64.toByteArray(Charsets.UTF_8))
        return Base64.getEncoder().encodeToString(md.digest())
    }

    fun encryptPacketInPlace(cipher: SessionCipher, dirBit: Int, packet: ByteArray): ByteArray {
        require(packet.size >= UltraProtocol.HEADER_SIZE)
        val msgType = packet[2].toInt() and 0xFF
        val seq = ByteBuffer.wrap(packet, 4, 4).order(ByteOrder.LITTLE_ENDIAN).int.toLong() and 0xFFFFFFFFL
        val plain = packet.copyOfRange(UltraProtocol.HEADER_SIZE, packet.size)
        val sealed = cipher.encryptTyped(msgType, seq, dirBit, plain)
        val out = ByteArray(UltraProtocol.HEADER_SIZE + sealed.size)
        System.arraycopy(packet, 0, out, 0, UltraProtocol.HEADER_SIZE)
        out[3] = ((out[3].toInt() and 0xFF) or UltraProtocol.FLAG_ENCRYPTED).toByte()
        System.arraycopy(sealed, 0, out, UltraProtocol.HEADER_SIZE, sealed.size)
        return out
    }

    fun decryptPacketPayload(
        cipher: SessionCipher,
        dirBit: Int,
        hdr: UltraProtocol.PacketHeader,
        buf: ByteArray,
        offset: Int,
        len: Int
    ): ByteArray? {
        if ((hdr.flags and UltraProtocol.FLAG_ENCRYPTED) == 0) {
            return buf.copyOfRange(offset, offset + len)
        }
        return cipher.decryptTyped(hdr.msgType.toInt() and 0xFF, hdr.seq, dirBit, buf, offset, len)
    }

    fun makeNonce(msgType: Int, seq: Long, dirBit: Int): ByteArray {
        val n = ByteArray(12)
        n[0] = dirBit.toByte()
        n[1] = msgType.toByte()
        ByteBuffer.wrap(n, 4, 8).order(ByteOrder.LITTLE_ENDIAN).putLong(seq)
        return n
    }

    fun x25519(kInput: ByteArray, uInput: ByteArray): ByteArray {
        val kBytes = kInput.copyOf(32)
        kBytes[0] = (kBytes[0].toInt() and 248).toByte()
        kBytes[31] = ((kBytes[31].toInt() and 127) or 64).toByte()

        val uBytes = uInput.copyOf(32)
        uBytes[31] = (uBytes[31].toInt() and 0x7F).toByte()
        val x1 = decodeLittleEndian(uBytes).mod(P)

        var x2 = BigInteger.ONE
        var z2 = BigInteger.ZERO
        var x3 = x1
        var z3 = BigInteger.ONE
        var swap = 0

        for (t in 254 downTo 0) {
            val kt = ((kBytes[t ushr 3].toInt() and 0xFF) ushr (t and 7)) and 1
            swap = swap xor kt
            if (swap != 0) {
                val tx = x2; x2 = x3; x3 = tx
                val tz = z2; z2 = z3; z3 = tz
            }
            swap = kt

            val a = x2.add(z2).mod(P)
            val aa = a.multiply(a).mod(P)
            val b = x2.subtract(z2).mod(P)
            val bb = b.multiply(b).mod(P)
            val e = aa.subtract(bb).mod(P)
            val c = x3.add(z3).mod(P)
            val d = x3.subtract(z3).mod(P)
            val da = d.multiply(a).mod(P)
            val cb = c.multiply(b).mod(P)
            val sum = da.add(cb).mod(P)
            val diff = da.subtract(cb).mod(P)

            x3 = sum.multiply(sum).mod(P)
            z3 = x1.multiply(diff.multiply(diff).mod(P)).mod(P)
            x2 = aa.multiply(bb).mod(P)
            z2 = e.multiply(aa.add(A24.multiply(e).mod(P)).mod(P)).mod(P)
        }
        if (swap != 0) {
            x2 = x3
            z2 = z3
        }
        val outInt = x2.multiply(z2.modPow(P_MINUS_2, P)).mod(P)
        return encodeLittleEndian(outInt)
    }

    private fun decodeLittleEndian(le: ByteArray): BigInteger {
        val be = ByteArray(le.size)
        for (i in le.indices) {
            be[le.size - 1 - i] = le[i]
        }
        return BigInteger(1, be)
    }

    private fun encodeLittleEndian(v: BigInteger): ByteArray {
        val be = v.toByteArray()
        val out = ByteArray(32)
        val srcStart = if (be.size > 32) be.size - 32 else 0
        val count = be.size - srcStart
        for (i in 0 until count) {
            out[i] = be[be.size - 1 - i]
        }
        return out
    }

    private fun chacha20Poly1305Encrypt(
        key: ByteArray,
        nonce: ByteArray,
        plaintext: ByteArray
    ): ByteArray {
        val otk = chacha20Block(key, 0, nonce)
        val ct = chacha20Xor(key, 1, nonce, plaintext, 0, plaintext.size)
        val tag = poly1305MacEmptyAad(otk, ct, 0, ct.size)
        val out = ByteArray(ct.size + 16)
        System.arraycopy(ct, 0, out, 0, ct.size)
        System.arraycopy(tag, 0, out, ct.size, 16)
        return out
    }

    private fun chacha20Poly1305Decrypt(
        key: ByteArray,
        nonce: ByteArray,
        buf: ByteArray,
        offset: Int,
        len: Int
    ): ByteArray? {
        if (len < 16) return null
        val ctLen = len - 16
        val otk = chacha20Block(key, 0, nonce)
        val expectedTag = poly1305MacEmptyAad(otk, buf, offset, ctLen)
        val tagOff = offset + ctLen
        var diff = 0
        for (i in 0 until 16) {
            diff = diff or (expectedTag[i].toInt() xor buf[tagOff + i].toInt())
        }
        if (diff != 0) return null
        return chacha20Xor(key, 1, nonce, buf, offset, ctLen)
    }

    private fun chacha20Xor(
        key: ByteArray,
        startCounter: Int,
        nonce: ByteArray,
        input: ByteArray,
        offset: Int,
        len: Int
    ): ByteArray {
        val out = ByteArray(len)
        var counter = startCounter
        var pos = 0
        while (pos < len) {
            val block = chacha20Block(key, counter++, nonce)
            val take = minOf(64, len - pos)
            for (i in 0 until take) {
                out[pos + i] = (input[offset + pos + i].toInt() xor block[i].toInt()).toByte()
            }
            pos += take
        }
        return out
    }

    private fun chacha20Block(key: ByteArray, counter: Int, nonce: ByteArray): ByteArray {
        val state = IntArray(16)
        state[0] = 0x61707865
        state[1] = 0x3320646e
        state[2] = 0x79622d32
        state[3] = 0x6b206574
        for (i in 0 until 8) {
            state[4 + i] = leInt(key, i * 4)
        }
        state[12] = counter
        state[13] = leInt(nonce, 0)
        state[14] = leInt(nonce, 4)
        state[15] = leInt(nonce, 8)

        val w = state.copyOf()
        for (r in 0 until 10) {
            qr(w, 0, 4, 8, 12); qr(w, 1, 5, 9, 13); qr(w, 2, 6, 10, 14); qr(w, 3, 7, 11, 15)
            qr(w, 0, 5, 10, 15); qr(w, 1, 6, 11, 12); qr(w, 2, 7, 8, 13); qr(w, 3, 4, 9, 14)
        }
        val out = ByteArray(64)
        val bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN)
        for (i in 0 until 16) {
            bb.putInt(w[i] + state[i])
        }
        return out
    }

    private fun qr(x: IntArray, a: Int, b: Int, c: Int, d: Int) {
        x[a] += x[b]; x[d] = (x[d] xor x[a]).rotateLeft(16)
        x[c] += x[d]; x[b] = (x[b] xor x[c]).rotateLeft(12)
        x[a] += x[b]; x[d] = (x[d] xor x[a]).rotateLeft(8)
        x[c] += x[d]; x[b] = (x[b] xor x[c]).rotateLeft(7)
    }

    private fun leInt(b: ByteArray, off: Int): Int {
        return (b[off].toInt() and 0xFF) or
            ((b[off + 1].toInt() and 0xFF) shl 8) or
            ((b[off + 2].toInt() and 0xFF) shl 16) or
            ((b[off + 3].toInt() and 0xFF) shl 24)
    }

    private fun leU32(b: ByteArray, off: Int): Long = leInt(b, off).toLong() and 0xFFFFFFFFL

    private fun poly1305MacEmptyAad(
        otk: ByteArray,
        ct: ByteArray,
        ctOffset: Int,
        ctLen: Int
    ): ByteArray {
        val r0 = leU32(otk, 0) and 0x3FFFFFFL
        val r1 = ((leU32(otk, 3) ushr 2) and 0x3FFFF03L)
        val r2 = ((leU32(otk, 6) ushr 4) and 0x3FFC0FFL)
        val r3 = ((leU32(otk, 9) ushr 6) and 0x3F03FFFL)
        val r4 = ((leU32(otk, 12) ushr 8) and 0x00FFFFFL)

        val s1 = r1 * 5L
        val s2 = r2 * 5L
        val s3 = r3 * 5L
        val s4 = r4 * 5L

        var h0 = 0L
        var h1 = 0L
        var h2 = 0L
        var h3 = 0L
        var h4 = 0L

        val tmp = ByteArray(16)

        fun processBlock(block: ByteArray, bOff: Int, hibit: Long) {
            val t0 = leU32(block, bOff)
            val t1 = leU32(block, bOff + 3)
            val t2 = leU32(block, bOff + 6)
            val t3 = leU32(block, bOff + 9)
            val t4 = leU32(block, bOff + 12)

            h0 += t0 and 0x3FFFFFFL
            h1 += (t1 ushr 2) and 0x3FFFFFFL
            h2 += (t2 ushr 4) and 0x3FFFFFFL
            h3 += (t3 ushr 6) and 0x3FFFFFFL
            h4 += ((t4 ushr 8) and 0xFFFFFFL) or hibit

            val d0 = h0 * r0 + h1 * s4 + h2 * s3 + h3 * s2 + h4 * s1
            val d1 = h0 * r1 + h1 * r0 + h2 * s4 + h3 * s3 + h4 * s2
            val d2 = h0 * r2 + h1 * r1 + h2 * r0 + h3 * s4 + h4 * s3
            val d3 = h0 * r3 + h1 * r2 + h2 * r1 + h3 * r0 + h4 * s4
            val d4 = h0 * r4 + h1 * r3 + h2 * r2 + h3 * r1 + h4 * r0

            var c = d0 ushr 26; h0 = d0 and 0x3FFFFFFL; val n1 = d1 + c
            c = n1 ushr 26; h1 = n1 and 0x3FFFFFFL; val n2 = d2 + c
            c = n2 ushr 26; h2 = n2 and 0x3FFFFFFL; val n3 = d3 + c
            c = n3 ushr 26; h3 = n3 and 0x3FFFFFFL; val n4 = d4 + c
            c = n4 ushr 26; h4 = n4 and 0x3FFFFFFL; h0 += c * 5L
            c = h0 ushr 26; h0 = h0 and 0x3FFFFFFL; h1 += c
        }

        // Ciphertext full 16-byte blocks
        var pos = 0
        while (pos + 16 <= ctLen) {
            processBlock(ct, ctOffset + pos, 1L shl 24)
            pos += 16
        }
        // Final ciphertext block + zero-padding to 16 bytes (per RFC 8439 ChaCha20-Poly1305)
        if (pos < ctLen) {
            tmp.fill(0)
            System.arraycopy(ct, ctOffset + pos, tmp, 0, ctLen - pos)
            processBlock(tmp, 0, 1L shl 24)
        }

        // Length block: LE u64(aadLen = 0) || LE u64(ctLen)
        tmp.fill(0)
        ByteBuffer.wrap(tmp, 8, 8).order(ByteOrder.LITTLE_ENDIAN).putLong(ctLen.toLong())
        processBlock(tmp, 0, 1L shl 24)

        // Finalize: carry then conditional subtract p = 2^130 - 5
        var c = h1 ushr 26; h1 = h1 and 0x3FFFFFFL; h2 += c
        c = h2 ushr 26; h2 = h2 and 0x3FFFFFFL; h3 += c
        c = h3 ushr 26; h3 = h3 and 0x3FFFFFFL; h4 += c
        c = h4 ushr 26; h4 = h4 and 0x3FFFFFFL; h0 += c * 5L
        c = h0 ushr 26; h0 = h0 and 0x3FFFFFFL; h1 += c

        var g0 = h0 + 5L; c = g0 ushr 26; g0 = g0 and 0x3FFFFFFL
        var g1 = h1 + c; c = g1 ushr 26; g1 = g1 and 0x3FFFFFFL
        var g2 = h2 + c; c = g2 ushr 26; g2 = g2 and 0x3FFFFFFL
        var g3 = h3 + c; c = g3 ushr 26; g3 = g3 and 0x3FFFFFFL
        val g4 = h4 + c - (1L shl 26)

        val mask = (g4 ushr 63) - 1L
        h0 = (h0 and mask.inv()) or (g0 and mask)
        h1 = (h1 and mask.inv()) or (g1 and mask)
        h2 = (h2 and mask.inv()) or (g2 and mask)
        h3 = (h3 and mask.inv()) or (g3 and mask)
        h4 = (h4 and mask.inv()) or (g4 and mask)

        val f0 = ((h0 or (h1 shl 26)) and 0xFFFFFFFFL) + leU32(otk, 16)
        val f1 = (((h1 ushr 6) or (h2 shl 20)) and 0xFFFFFFFFL) + leU32(otk, 20) + (f0 ushr 32)
        val f2 = (((h2 ushr 12) or (h3 shl 14)) and 0xFFFFFFFFL) + leU32(otk, 24) + (f1 ushr 32)
        val f3 = (((h3 ushr 18) or (h4 shl 8)) and 0xFFFFFFFFL) + leU32(otk, 28) + (f2 ushr 32)

        val tag = ByteArray(16)
        val bb = ByteBuffer.wrap(tag).order(ByteOrder.LITTLE_ENDIAN)
        bb.putInt(f0.toInt())
        bb.putInt(f1.toInt())
        bb.putInt(f2.toInt())
        bb.putInt(f3.toInt())
        return tag
    }
}
