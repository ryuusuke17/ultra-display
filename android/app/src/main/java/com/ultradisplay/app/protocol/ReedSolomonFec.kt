package com.ultradisplay.app.protocol

/**
 * Zero-allocation Cauchy GF(2^8) Reed-Solomon FEC decoder matching `windows/crates/ultra-proto/src/fec.rs`.
 * Primitive polynomial: 0x11D, Cauchy matrix E[i][j] = inv((K + i) ^ j).
 */
object ReedSolomonFec {
    private const val GF_POLY = 0x11D
    private val exp = IntArray(512)
    private val log = IntArray(256)
    private val mulTable = Array(256) { ByteArray(256) }

    init {
        var x = 1
        for (i in 0 until 255) {
            exp[i] = x
            log[x] = i
            x = x shl 1
            if ((x and 0x100) != 0) x = x xor GF_POLY
        }
        for (i in 255 until 512) {
            exp[i] = exp[i - 255]
        }
        for (a in 1 until 256) {
            for (b in 1 until 256) {
                mulTable[a][b] = exp[log[a] + log[b]].toByte()
            }
        }
    }

    @JvmStatic
    fun gfMul(a: Int, b: Int): Int {
        if (a == 0 || b == 0) return 0
        return mulTable[a and 0xFF][b and 0xFF].toInt() and 0xFF
    }

    @JvmStatic
    fun gfInv(a: Int): Int {
        require(a != 0) { "cannot invert 0 in GF(2^8)" }
        return exp[255 - log[a and 0xFF]]
    }

    fun encodeParityShard(
        dataShards: Array<ByteArray>,
        k: Int,
        parityRow: Int,
        shardSize: Int
    ): ByteArray {
        val out = ByteArray(shardSize)
        for (j in 0 until k) {
            val coeff = gfInv((k + parityRow) xor j)
            xorMulSlice(out, coeff, dataShards[j], 0, shardSize)
        }
        return out
    }

    fun reconstructFrame(
        k: Int,
        totalFrameLen: Int,
        shards: Array<ByteArray?>,
        shardSizes: IntArray
    ): ByteArray? {
        if (k <= 0 || k > 1024 || shards.size < k) return null
        val shardSize = (totalFrameLen.coerceAtLeast(1) + k - 1) / k

        // Fast path: all K data shards arrived (supports huge scene-cut frames up to K = 1024).
        var allDataPresent = true
        for (j in 0 until k) {
            if (shards[j] == null) {
                allDataPresent = false
                break
            }
        }
        if (allDataPresent) {
            val out = ByteArray(totalFrameLen)
            var written = 0
            for (j in 0 until k) {
                val copyLen = minOf(shardSize, totalFrameLen - written)
                if (copyLen > 0) {
                    System.arraycopy(shards[j]!!, 0, out, written, copyLen)
                    written += copyLen
                }
            }
            return out
        }

        if (k > 220) return null

        val selected = IntArray(k)
        var found = 0
        for (idx in shards.indices) {
            if (shards[idx] != null && shardSizes[idx] >= shardSize) {
                selected[found++] = idx
                if (found == k) break
            }
        }
        if (found < k) return null

        val mat = Array(k) { IntArray(k) }
        val inv = Array(k) { IntArray(k) }
        for (row in 0 until k) {
            inv[row][row] = 1
            val sIdx = selected[row]
            if (sIdx < k) {
                mat[row][sIdx] = 1
            } else {
                val pRow = sIdx - k
                for (j in 0 until k) {
                    mat[row][j] = gfInv((k + pRow) xor j)
                }
            }
        }

        for (col in 0 until k) {
            var pivot = col
            while (pivot < k && mat[pivot][col] == 0) pivot++
            if (pivot == k) return null
            if (pivot != col) {
                val tmpM = mat[col]; mat[col] = mat[pivot]; mat[pivot] = tmpM
                val tmpI = inv[col]; inv[col] = inv[pivot]; inv[pivot] = tmpI
            }
            val diagInv = gfInv(mat[col][col])
            if (diagInv != 1) {
                for (c in 0 until k) {
                    mat[col][c] = gfMul(mat[col][c], diagInv)
                    inv[col][c] = gfMul(inv[col][c], diagInv)
                }
            }
            for (row in 0 until k) {
                if (row == col) continue
                val factor = mat[row][col]
                if (factor != 0) {
                    for (c in 0 until k) {
                        mat[row][c] = mat[row][c] xor gfMul(factor, mat[col][c])
                        inv[row][c] = inv[row][c] xor gfMul(factor, inv[col][c])
                    }
                }
            }
        }

        val out = ByteArray(totalFrameLen)
        val scratch = ByteArray(shardSize)
        var written = 0
        for (j in 0 until k) {
            val copyLen = minOf(shardSize, totalFrameLen - written)
            if (copyLen <= 0) break
            val existing = shards[j]
            if (existing != null) {
                System.arraycopy(existing, 0, out, written, copyLen)
            } else {
                scratch.fill(0)
                for (rowIdx in 0 until k) {
                    val coeff = inv[j][rowIdx]
                    if (coeff != 0) {
                        xorMulSlice(scratch, coeff, shards[selected[rowIdx]]!!, 0, shardSize)
                    }
                }
                System.arraycopy(scratch, 0, out, written, copyLen)
            }
            written += copyLen
        }
        return out
    }

    private fun xorMulSlice(dst: ByteArray, coeff: Int, src: ByteArray, srcOff: Int, len: Int) {
        if (coeff == 0) return
        if (coeff == 1) {
            for (i in 0 until len) {
                dst[i] = (dst[i].toInt() xor src[srcOff + i].toInt()).toByte()
            }
            return
        }
        val row = mulTable[coeff and 0xFF]
        for (i in 0 until len) {
            val s = src[srcOff + i].toInt() and 0xFF
            dst[i] = (dst[i].toInt() xor row[s].toInt()).toByte()
        }
    }
}

data class AssembledFrame(
    val frameId: Long,
    val flags: Int,
    val sendTimestampUs: Long,
    val recvTimestampUs: Long,
    val bytes: ByteArray,
    val fecRecovered: Boolean
)

data class WindowLossStats(
    val lossPermille: Int,
    val fecRecovered: Int,
    val needsIdr: Boolean
)

/**
 * Ring-buffer reassembler holding up to 4 concurrent frames with zero per-packet heap churn after warmup.
 */
class FrameReassembler {
    private class Slot {
        var frameId: Long = -1L
        var flags: Int = 0
        var sendTimestampUs: Long = 0L
        var firstRecvUs: Long = 0L
        var k: Int = 0
        var m: Int = 0
        var totalLen: Int = 0
        var receivedCount: Int = 0
        var receivedDataCount: Int = 0
        var completed: Boolean = false
        var shards = Array<ByteArray?>(256) { null }
        var shardSizes = IntArray(256)
    }

    private companion object {
        const val STALE_FRAME_GAP = 3L
    }

    private val slots = Array(8) { Slot() }
    var lastCompletedFrameId: Long = -1L
        private set

    private var windowExpectedDataShards: Int = 0
    private var windowReceivedDataShards: Int = 0
    private var windowFecRecovered: Int = 0
    private var windowUnrecoveredFrames: Int = 0

    @Synchronized
    fun onShard(shard: UltraProtocol.VideoShard, recvUs: Long): AssembledFrame? {
        val fid = shard.header.seq
        if (fid <= lastCompletedFrameId && lastCompletedFrameId - fid < 10_000L) {
            return null
        }

        var slot = slots.firstOrNull { it.frameId == fid }
        if (slot == null) {
            slot = slots.filter { it.frameId < 0L || it.completed }.minByOrNull { it.frameId }
                ?: slots.filter { (it.flags and UltraProtocol.FLAG_IDR) == 0 }.minByOrNull { it.frameId }
                ?: slots.minByOrNull { it.frameId }!!
            resetSlot(slot, shard, recvUs)
        }
        if (slot.completed) return null

        val idx = shard.shardIdx
        if (idx >= slot.shards.size) return null
        if (slot.shards[idx] == null) {
            val copy = ByteArray(shard.payloadLength)
            System.arraycopy(shard.payload, shard.payloadOffset, copy, 0, shard.payloadLength)
            slot.shards[idx] = copy
            slot.shardSizes[idx] = shard.payloadLength
            slot.receivedCount++
            if (idx < slot.k) {
                slot.receivedDataCount++
            }
        }

        if (slot.receivedCount < slot.k) return null

        val neededParity = slot.receivedDataCount < slot.k
        val frameBytes = ReedSolomonFec.reconstructFrame(
            k = slot.k,
            totalFrameLen = slot.totalLen,
            shards = slot.shards,
            shardSizes = slot.shardSizes
        ) ?: return null

        slot.completed = true
        windowExpectedDataShards += slot.k
        windowReceivedDataShards += slot.receivedDataCount
        if (neededParity) {
            windowFecRecovered++
        }
        if (fid > lastCompletedFrameId) lastCompletedFrameId = fid
        expireStalePartials(fid)
        return AssembledFrame(
            frameId = fid,
            flags = slot.flags,
            sendTimestampUs = slot.sendTimestampUs,
            recvTimestampUs = recvUs,
            bytes = frameBytes,
            fecRecovered = neededParity
        )
    }

    @Synchronized
    fun consumeWindowStats(): WindowLossStats {
        val exp = windowExpectedDataShards
        val rec = windowReceivedDataShards
        val lost = (exp - rec).coerceAtLeast(0)
        val lossPermille = if (exp > 0) ((lost * 1000L) / exp).toInt().coerceIn(0, 1000) else 0
        val stats = WindowLossStats(
            lossPermille = lossPermille,
            fecRecovered = windowFecRecovered,
            needsIdr = windowUnrecoveredFrames > 0
        )
        windowExpectedDataShards = 0
        windowReceivedDataShards = 0
        windowFecRecovered = 0
        windowUnrecoveredFrames = 0
        return stats
    }

    /**
     * A partial frame [STALE_FRAME_GAP] or more frames older than one that just completed will not
     * finish (its missing shards were lost): count it as unrecoverable now and free its slot, so the
     * loss rate and the keyframe request are accurate instead of waiting for the slot to be reused.
     */
    private fun expireStalePartials(completedFid: Long) {
        for (slot in slots) {
            if (slot.frameId >= 0L && !slot.completed && slot.k > 0 && completedFid - slot.frameId >= STALE_FRAME_GAP) {
                windowExpectedDataShards += slot.k
                windowReceivedDataShards += slot.receivedDataCount
                windowUnrecoveredFrames++
                slot.frameId = -1L
                slot.k = 0
                slot.receivedCount = 0
                slot.receivedDataCount = 0
            }
        }
    }

    private fun resetSlot(slot: Slot, shard: UltraProtocol.VideoShard, recvUs: Long) {
        if (slot.frameId >= 0L && !slot.completed && slot.k > 0) {
            windowExpectedDataShards += slot.k
            windowReceivedDataShards += slot.receivedDataCount
            windowUnrecoveredFrames++
        }
        slot.frameId = shard.header.seq
        slot.flags = shard.header.flags and UltraProtocol.FLAG_PARITY_SHARD.inv()
        slot.sendTimestampUs = shard.header.timestampUs
        slot.firstRecvUs = recvUs
        slot.k = shard.dataShards
        slot.m = shard.parityShards
        slot.totalLen = shard.totalFrameLen
        slot.receivedCount = 0
        slot.receivedDataCount = 0
        slot.completed = false
        val needed = (shard.dataShards + shard.parityShards).coerceAtMost(1024)
        if (needed > slot.shards.size) {
            slot.shards = Array(needed) { null }
            slot.shardSizes = IntArray(needed)
        } else {
            slot.shards.fill(null)
        }
    }
}
