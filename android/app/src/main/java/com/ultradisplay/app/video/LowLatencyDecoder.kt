package com.ultradisplay.app.video

import android.media.MediaCodec
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Process
import android.util.Log
import android.view.Surface
import com.ultradisplay.app.protocol.AssembledFrame
import com.ultradisplay.app.protocol.UltraProtocol

class LowLatencyDecoder(
    private val surface: Surface,
    private val width: Int,
    private val height: Int,
    private val isHevc: Boolean,
    private val onDecodeSampleUs: (Int) -> Unit,
    private val onRequestIdr: () -> Unit = {}
) {
    private val feedLock = Any()
    private var codec: MediaCodec? = null
    private var handlerThread: HandlerThread? = null
    private val inputIndices = ArrayDeque<Int>(16)
    private val pendingFrames = ArrayDeque<AssembledFrame>(64)
    private val submitTimesUs = LongArray(64)
    private var ptsCounter = 0L
    private var lastSubmittedFrameId = -1L
    private var awaitingIdr = true
    private var lastIdrRequestMs = 0L
    private var renderedFirstFrame = false

    fun start() {
        val mime = if (isHevc) MediaFormat.MIMETYPE_VIDEO_HEVC else MediaFormat.MIMETYPE_VIDEO_AVC
        val ht = HandlerThread("ultra-mediacodec", Process.THREAD_PRIORITY_URGENT_DISPLAY).apply {
            start()
        }
        handlerThread = ht
        val handler = Handler(ht.looper)

        val callback = object : MediaCodec.Callback() {
            override fun onInputBufferAvailable(mc: MediaCodec, index: Int) {
                synchronized(feedLock) {
                    if (codec !== mc) return
                    inputIndices.addLast(index)
                    drainPendingLocked(mc)
                }
            }

            override fun onOutputBufferAvailable(
                mc: MediaCodec,
                index: Int,
                info: MediaCodec.BufferInfo
            ) {
                if (!renderedFirstFrame) {
                    renderedFirstFrame = true
                    Log.i("UltraDisplay", "Decoder emitted first video frame (${width}x$height hevc=$isHevc)")
                }
                val nowUs = System.nanoTime() / 1000L
                val slot = (info.presentationTimeUs.toInt() and 63)
                val submittedUs = submitTimesUs[slot]
                if (submittedUs > 0L) {
                    onDecodeSampleUs(((nowUs - submittedUs).coerceIn(0L, 100_000L)).toInt())
                }
                mc.releaseOutputBuffer(index, true)
            }

            override fun onError(mc: MediaCodec, e: MediaCodec.CodecException) {
                Log.e("UltraDisplay", "MediaCodec error (recoverable=${e.isRecoverable}): ${e.diagnosticInfo}", e)
            }

            override fun onOutputFormatChanged(mc: MediaCodec, format: MediaFormat) {
                Log.i("UltraDisplay", "Decoder output format changed: $format")
            }
        }

        val decoder = configureDecoderTiered(mime, callback, handler)
        decoder.start()
        codec = decoder
    }

    private fun configureDecoderTiered(
        mime: String,
        callback: MediaCodec.Callback,
        handler: Handler
    ): MediaCodec {
        val maxInputBytes = (width * height).coerceAtLeast(1_048_576)

        // Tier 1: Hardware decoder with official Android low-latency key (and vendor keys only pre-R)
        runCatching {
            val hw = createHardwareOrDefaultDecoder(mime)
            val fmt = MediaFormat.createVideoFormat(mime, width, height).apply {
                setInteger(MediaFormat.KEY_PRIORITY, 0)
                setInteger(MediaFormat.KEY_OPERATING_RATE, 120)
                setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, maxInputBytes)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                } else {
                    applyVendorLowLatencyKeys(hw.name, this)
                }
            }
            hw.setCallback(callback, handler)
            hw.configure(fmt, surface, null, 0)
            Log.i("UltraDisplay", "Configured Tier-1 low-latency decoder: ${hw.name} ${width}x$height")
            return hw
        }.onFailure { err ->
            Log.w("UltraDisplay", "Tier-1 decoder config failed: ${err.message}")
        }

        // Tier 2: Hardware decoder with standard KEY_LOW_LATENCY only
        runCatching {
            val hw = createHardwareOrDefaultDecoder(mime)
            val fmt = MediaFormat.createVideoFormat(mime, width, height).apply {
                setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, maxInputBytes)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                }
            }
            hw.setCallback(callback, handler)
            hw.configure(fmt, surface, null, 0)
            Log.i("UltraDisplay", "Configured Tier-2 decoder: ${hw.name} ${width}x$height")
            return hw
        }.onFailure { err ->
            Log.w("UltraDisplay", "Tier-2 decoder config failed: ${err.message}")
        }

        // Tier 3: Plain platform default decoder fallback
        val fallback = MediaCodec.createDecoderByType(mime)
        val plainFmt = MediaFormat.createVideoFormat(mime, width, height)
        fallback.setCallback(callback, handler)
        fallback.configure(plainFmt, surface, null, 0)
        Log.i("UltraDisplay", "Configured Tier-3 fallback decoder: ${fallback.name} ${width}x$height")
        return fallback
    }

    fun submitFrame(frame: AssembledFrame) {
        synchronized(feedLock) {
            val mc = codec ?: return
            val isIdr = (frame.flags and UltraProtocol.FLAG_IDR) != 0
            if (lastSubmittedFrameId >= 0L && frame.frameId > lastSubmittedFrameId + 1L && !isIdr) {
                // A frame was lost (Wi-Fi): later frames reference it, so decoding them would smear
                // the picture until the next keyframe. Wait for a fresh keyframe instead.
                Log.w(
                    "UltraDisplay",
                    "Frame gap detected before decoder: prev=$lastSubmittedFrameId next=${frame.frameId}; requesting keyframe"
                )
                if (!awaitingIdr) {
                    awaitingIdr = true
                    lastIdrRequestMs = 0L
                }
            }
            lastSubmittedFrameId = frame.frameId

            if (awaitingIdr) {
                if (!isIdr) {
                    val nowMs = System.currentTimeMillis()
                    if (nowMs - lastIdrRequestMs >= 300L) {
                        lastIdrRequestMs = nowMs
                        onRequestIdr()
                    }
                    return
                }
                awaitingIdr = false
            }

            if (pendingFrames.size >= 64) {
                if (isIdr) {
                    // Fresh keyframe supersedes all stale buffered frames cleanly.
                    pendingFrames.clear()
                } else {
                    Log.w(
                        "UltraDisplay",
                        "Decoder input queue saturated (${pendingFrames.size}); dropping stale delta frames and requesting IDR"
                    )
                    pendingFrames.clear()
                    awaitingIdr = true
                    lastIdrRequestMs = System.currentTimeMillis()
                    onRequestIdr()
                    return
                }
            }

            pendingFrames.addLast(frame)
            drainPendingLocked(mc)
        }
    }

    private fun drainPendingLocked(mc: MediaCodec) {
        while (inputIndices.isNotEmpty() && pendingFrames.isNotEmpty()) {
            val index = inputIndices.removeFirst()
            val frame = pendingFrames.removeFirst()
            try {
                feedInputBufferLocked(mc, index, frame)
            } catch (t: Throwable) {
                Log.w("UltraDisplay", "feedInputBuffer failed: ${t.message}")
            }
        }
    }

    private fun feedInputBufferLocked(mc: MediaCodec, index: Int, frame: AssembledFrame) {
        val buf = mc.getInputBuffer(index) ?: return
        buf.clear()
        if (frame.bytes.size <= buf.capacity()) {
            buf.put(frame.bytes)
            val pts = ptsCounter++
            submitTimesUs[(pts.toInt() and 63)] = System.nanoTime() / 1000L
            val isIdr = (frame.flags and UltraProtocol.FLAG_IDR) != 0
            val isConfig = (frame.flags and UltraProtocol.FLAG_CODEC_CONFIG) != 0
            val flags = when {
                isIdr -> MediaCodec.BUFFER_FLAG_KEY_FRAME
                isConfig -> MediaCodec.BUFFER_FLAG_CODEC_CONFIG
                else -> 0
            }
            mc.queueInputBuffer(index, 0, frame.bytes.size, pts, flags)
        } else {
            Log.w("UltraDisplay", "Dropping oversized frame ${frame.bytes.size} > buf ${buf.capacity()}")
            mc.queueInputBuffer(index, 0, 0, 0L, 0)
        }
    }

    fun stop() {
        val mc = synchronized(feedLock) {
            val existing = codec
            codec = null
            inputIndices.clear()
            pendingFrames.clear()
            existing
        }
        try {
            mc?.stop()
        } catch (_: Throwable) {
        }
        try {
            mc?.release()
        } catch (_: Throwable) {
        }
        handlerThread?.quitSafely()
        handlerThread = null
    }

    private fun createHardwareOrDefaultDecoder(mime: String): MediaCodec {
        val list = MediaCodecList(MediaCodecList.REGULAR_CODECS)
        val hwCandidates = list.codecInfos.filter { info ->
            !info.isEncoder &&
                info.supportedTypes.any { it.equals(mime, ignoreCase = true) } &&
                run {
                    val lower = info.name.lowercase()
                    !lower.startsWith("omx.google.") &&
                        !lower.startsWith("c2.android.") &&
                        !lower.endsWith(".secure")
                }
        }.sortedBy { if (it.name.lowercase().startsWith("c2.")) 0 else 1 }

        if (hwCandidates.isNotEmpty()) {
            val names = hwCandidates.joinToString { it.name }
            Log.i("UltraDisplay", "Hardware decoders for $mime: [$names]")
            return MediaCodec.createByCodecName(hwCandidates.first().name)
        }
        return MediaCodec.createDecoderByType(mime)
    }

    private fun applyVendorLowLatencyKeys(codecName: String, format: MediaFormat) {
        val lower = codecName.lowercase()
        when {
            lower.contains("qti") || lower.contains("qcom") -> {
                format.setInteger("vendor.qti-ext-dec-low-latency.enable", 1)
                format.setInteger("vendor.qti-ext-dec-picture-order.enable", 1)
            }
            lower.contains("mtk") -> {
                format.setInteger("vendor.mtk.vdec.lowlatency.enable", 1)
            }
            lower.contains("exynos") -> {
                format.setInteger("vendor.rtc-ext-dec-low-latency.enable", 1)
            }
        }
    }
}
