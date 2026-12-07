package com.ultradisplay.app.transport

import android.content.Context
import android.net.wifi.WifiManager
import android.os.Build
import android.os.PowerManager
import android.util.Log
import com.ultradisplay.app.protocol.AssembledFrame
import com.ultradisplay.app.protocol.FrameReassembler
import com.ultradisplay.app.protocol.UltraCrypto
import com.ultradisplay.app.protocol.UltraProtocol
import java.io.DataInputStream
import java.io.DataOutputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong

data class StreamMetrics(
    val fps: Int = 0,
    val bitrateMbps: Float = 0f,
    val rttMs: Float = 0f,
    val decodeMs: Float = 0f,
    val lossPct: Float = 0f,
    val fecRecoveredCount: Long = 0L,
    val linkLabel: String = "Connecting",
    val encrypted: Boolean = false,
    val displayMode: String = "Mirror"
)

/**
 * Sent by the PC (as `ControlHandshake.error`) when someone presses Disconnect on the PC.
 * The host may append the PC's name after a colon: `HOST_DISCONNECTED: LAPTOP-123`.
 */
const val HOST_DISCONNECTED_CODE = "HOST_DISCONNECTED"

/** True when [code] (raw `ControlHandshake.error`) means the PC ended the session on purpose. */
fun isHostDisconnectCode(code: String?): Boolean =
    code != null && code.substringBefore(':').trim().equals(HOST_DISCONNECTED_CODE, ignoreCase = true)

/** Status line for Home after the PC ended the session; uses the PC name the host sent, if any. */
fun hostDisconnectMessage(code: String): String {
    val name = code.substringAfter(':', "").trim()
    return if (name.isNotEmpty()) "$name ended the connection." else "The PC ended the connection."
}

/** Host handshake error codes for Extend Mode all start with this prefix. */
const val EXTEND_ERROR_PREFIX = "EXTEND_"

/** True when [code] (raw `ControlHandshake.error`) is an Extend Mode failure from the host. */
fun isExtendErrorCode(code: String?): Boolean =
    code != null && code.trim().startsWith(EXTEND_ERROR_PREFIX, ignoreCase = true)

/**
 * Maps a host Extend Mode error code to a user-facing message. The host may append a
 * detail after a colon (e.g. `EXTEND_DRIVER_BLOCKED: 0x800B0109`), so only the part
 * before the first ':' is matched. Returns null for non-Extend codes; unknown `EXTEND_*`
 * codes get a generic Extend message.
 */
fun extendErrorMessage(code: String): String? {
    if (!isExtendErrorCode(code)) return null
    return when (code.substringBefore(':').trim().uppercase()) {
        "EXTEND_DRIVER_BLOCKED" ->
            "This PC (ARM64 + Secure Boot) blocks the virtual display driver. Use Mirror, or a second monitor/dummy plug."
        "EXTEND_NO_DRIVER" -> "Virtual Display Driver is not installed on the PC."
        "EXTEND_NOT_ATTACHED" -> "The virtual monitor did not attach on the PC."
        "EXTEND_TOPOLOGY_FAILED" -> "Windows refused to extend the desktop."
        "EXTEND_NO_VDD" -> "Extend mode requires Virtual Display Driver or dummy plug on PC"
        else -> "Extend mode failed on the PC (${code.trim()})."
    }
}

class StreamClient(
    private val context: Context,
    private val hostIp: String,
    private val port: Int,
    private val useAdbTcp: Boolean,
    private val width: Int,
    private val height: Int,
    private val targetFps: Int,
    private val preferHevc: Boolean,
    private val maxBitrateKbps: Int,
    private val monitorIndex: Int,
    private val displayMode: String = "mirror",
    private val extendPosition: String = "right",
    private val pairingPin: String = "",
    private val hostPubKeyB64: String = "",
    private val rawLan: Boolean = true,
    private val onHandshakeAck: (UltraProtocol.ControlHandshake) -> Unit,
    private val onFrame: (AssembledFrame) -> Unit,
    private val onCursor: (UltraProtocol.CursorPos) -> Unit,
    private val onCursorShape: (UltraProtocol.CursorShape) -> Unit,
    private val onMetrics: (StreamMetrics) -> Unit,
    /** (user-facing message, raw host error code or null for local/transport errors) */
    private val onError: (message: String, code: String?) -> Unit
) {
    private val running = AtomicBoolean(false)
    private var rxThread: Thread? = null
    private var txThread: Thread? = null
    private var wifiLock: WifiManager.WifiLock? = null
    private var wakeLock: PowerManager.WakeLock? = null

    private val lastDecodeUs = AtomicInteger(0)
    private val fecRecoveredTotal = AtomicLong(0)
    private val requestIdrFlag = AtomicBoolean(false)
    private val latestRttUs = AtomicLong(0)

    private var udpSocket: DatagramSocket? = null
    private var udpTargetAddr: InetAddress? = null
    private var tcpOut: DataOutputStream? = null
    private val txLock = Any()
    private val inputSeq = AtomicLong(10_000L)
    private val feedbackSeq = AtomicLong(2L)
    private val inputExecutor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "ultra-input-tx").apply { priority = Thread.MAX_PRIORITY }
    }

    private val clientKeypair = UltraCrypto.Keypair.generate()

    @Volatile
    private var sessionCipher: UltraCrypto.SessionCipher? = null

    @Volatile
    private var pendingCipher: UltraCrypto.SessionCipher? = null

    @Volatile
    private var retriedWithHostKey = false

    @Volatile
    private var lastChallengedHostPubKey: String? = null

    @Volatile
    private var handshakeCompleted = false

    @Volatile
    private var loggedFirstFrame = false

    @Volatile
    private var negotiatedMode: String = if (displayMode.equals("extend", true)) "Extend" else "Mirror"

    fun updateDecodeUs(us: Int) {
        lastDecodeUs.set(us)
    }

    fun requestIdr() {
        requestIdrFlag.set(true)
    }

    fun sendPenInput(pen: UltraProtocol.PenInput) {
        val tsUs = System.nanoTime() / 1000L
        val seq = inputSeq.incrementAndGet()
        sendPriorityPacket(UltraProtocol.encodePenInputPacket(pen, seq, tsUs))
    }

    fun sendTouchInput(touch: UltraProtocol.TouchInput) {
        val tsUs = System.nanoTime() / 1000L
        val seq = inputSeq.incrementAndGet()
        sendPriorityPacket(UltraProtocol.encodeTouchInputPacket(touch, seq, tsUs))
    }

    fun sendRelativeInput(rel: UltraProtocol.RelativeInput) {
        val tsUs = System.nanoTime() / 1000L
        val seq = inputSeq.incrementAndGet()
        sendPriorityPacket(UltraProtocol.encodeRelativeInputPacket(rel, seq, tsUs))
    }

    private fun sealIfEncrypted(pkt: ByteArray): ByteArray {
        val cipher = sessionCipher ?: return pkt
        return UltraCrypto.encryptPacketInPlace(cipher, 1, pkt)
    }

    private fun sendRawControlOrData(rawPkt: ByteArray) {
        if (useAdbTcp) {
            tcpOut?.let { sendTcpPacket(it, rawPkt) }
        } else {
            val sock = udpSocket
            val addr = udpTargetAddr
            if (sock != null && addr != null) {
                synchronized(txLock) {
                    sock.send(DatagramPacket(rawPkt, rawPkt.size, addr, port))
                }
            }
        }
    }

    private fun sendPriorityPacket(pkt: ByteArray) {
        if (!running.get() || !handshakeCompleted) return
        val wire = sealIfEncrypted(pkt)
        inputExecutor.execute {
            try {
                sendRawControlOrData(wire)
            } catch (_: Throwable) {
            }
        }
    }

    fun start() {
        if (!running.compareAndSet(false, true)) return
        acquireLocks()
        Log.i(
            "UltraDisplay",
            "Starting StreamClient host=$hostIp port=$port adb=$useAdbTcp ${width}x$height@${targetFps}fps raw=$rawLan mode=$displayMode"
        )

        rxThread = Thread({
            try {
                if (useAdbTcp) runTcpAdb() else runUdp()
            } catch (t: Throwable) {
                if (running.get()) {
                    Log.e("UltraDisplay", "Stream error: ${t.message}", t)
                    onError(friendlyNetworkError(t), null)
                }
            } finally {
                releaseLocks()
            }
        }, "ultra-net-rx").apply { start() }
    }

    fun stop() {
        running.set(false)
        try {
            udpSocket?.close()
        } catch (_: Throwable) {
        }
        try {
            tcpOut?.close()
        } catch (_: Throwable) {
        }
        rxThread?.interrupt()
        txThread?.interrupt()
        inputExecutor.shutdownNow()
        releaseLocks()
    }

    private fun acquireLocks() {
        try {
            val wm = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
            if (wm != null && !useAdbTcp) {
                val mode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    WifiManager.WIFI_MODE_FULL_LOW_LATENCY
                } else {
                    @Suppress("DEPRECATION")
                    WifiManager.WIFI_MODE_FULL_HIGH_PERF
                }
                wifiLock = wm.createWifiLock(mode, "UltraDisplay:LowLatencyWifi").apply {
                    setReferenceCounted(false)
                    acquire()
                }
            }
            val pm = context.applicationContext.getSystemService(Context.POWER_SERVICE) as? PowerManager
            wakeLock = pm?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "UltraDisplay:Stream")?.apply {
                setReferenceCounted(false)
                acquire(4 * 60 * 60 * 1000L)
            }
        } catch (_: Throwable) {
        }
    }

    private fun releaseLocks() {
        try {
            if (wifiLock?.isHeld == true) wifiLock?.release()
        } catch (_: Throwable) {
        }
        try {
            if (wakeLock?.isHeld == true) wakeLock?.release()
        } catch (_: Throwable) {
        }
        wifiLock = null
        wakeLock = null
    }

    private fun buildHandshake(overrideHostPubKey: String = hostPubKeyB64): ByteArray {
        val codecs = if (preferHevc) listOf("hevc", "h264") else listOf("h264")
        val hs = UltraProtocol.ControlHandshake(
            role = "client",
            mode = displayMode,
            width = width,
            height = height,
            fps = targetFps,
            codecs = codecs,
            maxBitrateKbps = maxBitrateKbps,
            deviceName = "${Build.MANUFACTURER} ${Build.MODEL}",
            pubKeyB64 = "",
            pinProof = "",
            rawLan = true,
            monitorIndex = monitorIndex,
            extendPosition = extendPosition,
            error = ""
        )
        return UltraProtocol.encodeHandshakePacket(hs, 1L, System.nanoTime() / 1000L)
    }

    private fun handleHandshakeAck(ack: UltraProtocol.ControlHandshake) {
        val canChallengeRetry =
            (ack.error == "NEED_PIN_PROOF" || ack.error == "INVALID_PIN") &&
                !retriedWithHostKey &&
                ack.pubKeyB64.isNotBlank() &&
                ack.pubKeyB64 != hostPubKeyB64 &&
                ack.pubKeyB64 != lastChallengedHostPubKey &&
                pairingPin.length == 6

        if (canChallengeRetry) {
            Log.i("UltraDisplay", "Received ${ack.error} challenge with host key; sending PIN proof")
            retriedWithHostKey = true
            lastChallengedHostPubKey = ack.pubKeyB64
            val retryPkt = buildHandshake(ack.pubKeyB64)
            sendRawControlOrData(retryPkt)
            return
        }

        if (isHostDisconnectCode(ack.error)) {
            if (!running.getAndSet(false)) return
            Log.i("UltraDisplay", "PC ended the session: ${ack.error}")
            onError(hostDisconnectMessage(ack.error), ack.error)
            return
        }

        if (ack.error.isNotBlank()) {
            val msg = when (ack.error) {
                // Sessions are zero-PIN; a PIN request means the PC runs an older Ultra Display.
                "INVALID_PIN", "NEED_PIN_PROOF" ->
                    "This PC asked for a pairing PIN. Update Ultra Display on the PC to the latest version, then try again."
                else -> extendErrorMessage(ack.error) ?: ack.error
            }
            Log.w("UltraDisplay", "Handshake rejected: ${ack.error}")
            running.set(false)
            onError(msg, ack.error)
            return
        }

        if (!ack.rawLan) {
            val finalized = pendingCipher ?: if (ack.pubKeyB64.isNotBlank()) {
                clientKeypair.deriveCipher(ack.pubKeyB64, pairingPin)
            } else {
                null
            }
            sessionCipher = finalized
        } else {
            sessionCipher = null
        }

        handshakeCompleted = true
        negotiatedMode = if (ack.mode.equals("extend", ignoreCase = true)) "Extend" else "Mirror"
        Log.i(
            "UltraDisplay",
            "Handshake ACK ok: ${ack.width}x${ack.height}@${ack.fps} codecs=${ack.codecs} raw=${ack.rawLan} mode=$negotiatedMode"
        )
        onHandshakeAck(ack)
    }

    private fun processInboundPacket(
        buf: ByteArray,
        offset: Int,
        len: Int,
        recvUs: Long,
        reassembler: FrameReassembler,
        onAssembled: (AssembledFrame) -> Unit
    ) {
        val hdr = UltraProtocol.parseHeader(buf, offset, len) ?: return
        when (hdr.msgType) {
            UltraProtocol.MSG_VIDEO_SHARD -> {
                val shard = UltraProtocol.parseVideoShard(buf, offset, len) ?: return
                val assembled = reassembler.onShard(shard, recvUs) ?: return
                val isEncrypted = (assembled.flags and UltraProtocol.FLAG_ENCRYPTED) != 0
                val plainBytes = if (isEncrypted) {
                    val c = sessionCipher ?: return
                    c.decryptTyped(
                        UltraProtocol.MSG_VIDEO_SHARD.toInt() and 0xFF,
                        assembled.frameId,
                        0,
                        assembled.bytes
                    ) ?: return
                } else {
                    if (sessionCipher != null) return
                    assembled.bytes
                }
                if (!loggedFirstFrame) {
                    loggedFirstFrame = true
                    Log.i(
                        "UltraDisplay",
                        "First video frame assembled id=${assembled.frameId} bytes=${plainBytes.size} encrypted=$isEncrypted"
                    )
                }
                if (assembled.fecRecovered) {
                    fecRecoveredTotal.incrementAndGet()
                }
                onAssembled(assembled.copy(bytes = plainBytes))
            }
            UltraProtocol.MSG_CURSOR_POS -> {
                val payloadLen = len - UltraProtocol.HEADER_SIZE
                if (payloadLen <= 0) return
                val isEncrypted = (hdr.flags and UltraProtocol.FLAG_ENCRYPTED) != 0
                val decoded = if (isEncrypted) {
                    val c = sessionCipher ?: return
                    val plain = UltraCrypto.decryptPacketPayload(
                        c,
                        0,
                        hdr,
                        buf,
                        offset + UltraProtocol.HEADER_SIZE,
                        payloadLen
                    ) ?: return
                    UltraProtocol.parseCursorPosPayload(plain, 0, plain.size)
                } else {
                    if (sessionCipher != null) return
                    UltraProtocol.parseCursorPosPayload(buf, offset + UltraProtocol.HEADER_SIZE, payloadLen)
                }
                decoded?.let(onCursor)
            }
            UltraProtocol.MSG_CURSOR_SHAPE -> {
                val payloadLen = len - UltraProtocol.HEADER_SIZE
                if (payloadLen <= 0) return
                val isEncrypted = (hdr.flags and UltraProtocol.FLAG_ENCRYPTED) != 0
                val decoded = if (isEncrypted) {
                    val c = sessionCipher ?: return
                    val plain = UltraCrypto.decryptPacketPayload(
                        c,
                        0,
                        hdr,
                        buf,
                        offset + UltraProtocol.HEADER_SIZE,
                        payloadLen
                    ) ?: return
                    UltraProtocol.parseCursorShapePayload(plain, 0, plain.size)
                } else {
                    if (sessionCipher != null) return
                    UltraProtocol.parseCursorShapePayload(buf, offset + UltraProtocol.HEADER_SIZE, payloadLen)
                }
                decoded?.let(onCursorShape)
            }
            UltraProtocol.MSG_HANDSHAKE -> {
                val ack = UltraProtocol.ControlHandshake.fromJsonBytes(
                    buf,
                    offset + UltraProtocol.HEADER_SIZE,
                    len - UltraProtocol.HEADER_SIZE
                )
                handleHandshakeAck(ack)
            }
            UltraProtocol.MSG_PONG -> {
                val rtt = (recvUs - hdr.timestampUs).coerceAtLeast(0L)
                latestRttUs.set(rtt)
            }
        }
    }

    private fun runUdp() {
        val addr = InetAddress.getByName(hostIp)
        udpTargetAddr = addr
        val sock = DatagramSocket().apply {
            receiveBufferSize = 2 * 1024 * 1024
            trafficClass = 0xB8 // DSCP EF
            soTimeout = 1000
        }
        udpSocket = sock

        sendRawControlOrData(buildHandshake())
        Log.i("UltraDisplay", "Sent UDP handshake to $hostIp:$port")

        val reassembler = FrameReassembler()
        var lastFrameId = 0L
        var lastFrameSendUs = 0L
        var lastFrameRecvUs = 0L
        var bytesInWindow = 0L
        var framesInWindow = 0
        var lastLossPermille = 0
        var metricTimer = System.currentTimeMillis()

        txThread = Thread({
            var pingTick = 0
            var handshakeWaitTicks = 0
            while (running.get()) {
                try {
                    if (!handshakeCompleted) {
                        Thread.sleep(600)
                        if (handshakeCompleted || !running.get()) continue
                        handshakeWaitTicks++
                        if (handshakeWaitTicks >= 25) {
                            Log.w("UltraDisplay", "UDP handshake timed out waiting for PC")
                            running.set(false)
                            onError("The PC didn't answer. Make sure Ultra Display is open on the PC, both devices are on the same network, and Windows Firewall allows Ultra Display (port $port).", null)
                            break
                        }
                        sendRawControlOrData(buildHandshake(lastChallengedHostPubKey ?: hostPubKeyB64))
                        continue
                    }

                    Thread.sleep(50)
                    val nowUs = System.nanoTime() / 1000L
                    val winStats = reassembler.consumeWindowStats()
                    lastLossPermille = winStats.lossPermille
                    val needIdr = requestIdrFlag.getAndSet(false) || winStats.needsIdr
                    val fb = UltraProtocol.FeedbackTelemetry(
                        lastFrameId = lastFrameId,
                        lastFrameSendUs = lastFrameSendUs,
                        lastFrameRecvUs = lastFrameRecvUs,
                        lossPermille = winStats.lossPermille,
                        fecRecovered = winStats.fecRecovered,
                        decodeUs = lastDecodeUs.get(),
                        requestIdr = needIdr
                    )
                    val fbPkt = sealIfEncrypted(
                        UltraProtocol.encodeFeedbackPacket(fb, feedbackSeq.getAndIncrement(), nowUs)
                    )
                    sendRawControlOrData(fbPkt)
                    pingTick++
                    if (pingTick % 5 == 0) {
                        val pingPkt = UltraProtocol.encodePingPacket(feedbackSeq.getAndIncrement(), nowUs)
                        sendRawControlOrData(pingPkt)
                    }
                } catch (_: Throwable) {
                }
            }
        }, "ultra-udp-tx").apply { start() }

        val buf = ByteArray(2048)
        val dp = DatagramPacket(buf, buf.size)
        val udpLinkLabel = udpLinkLabel(hostIp)
        var lastRxMs = System.currentTimeMillis()
        while (running.get()) {
            try {
                // CRITICAL: DatagramSocket.receive() shrinks dp.length to the previous packet's
                // size (e.g. a 16-byte PONG), truncating every subsequent video shard unless reset!
                dp.setLength(buf.size)
                sock.receive(dp)
                lastRxMs = System.currentTimeMillis()
                val recvUs = System.nanoTime() / 1000L
                bytesInWindow += dp.length
                processInboundPacket(dp.data, dp.offset, dp.length, recvUs, reassembler) { assembled ->
                    lastFrameId = assembled.frameId
                    lastFrameSendUs = assembled.sendTimestampUs
                    lastFrameRecvUs = assembled.recvTimestampUs
                    framesInWindow++
                    onFrame(assembled)
                }

                val nowMs = System.currentTimeMillis()
                if (nowMs - metricTimer >= 1000L) {
                    val elapsedSec = ((nowMs - metricTimer).coerceAtLeast(1)) / 1000f
                    onMetrics(
                        StreamMetrics(
                            fps = (framesInWindow / elapsedSec).toInt(),
                            bitrateMbps = (bytesInWindow * 8f) / (elapsedSec * 1_000_000f),
                            rttMs = latestRttUs.get() / 1000f,
                            decodeMs = lastDecodeUs.get() / 1000f,
                            lossPct = lastLossPermille / 10f,
                            fecRecoveredCount = fecRecoveredTotal.get(),
                            linkLabel = udpLinkLabel,
                            encrypted = sessionCipher != null,
                            displayMode = negotiatedMode
                        )
                    )
                    bytesInWindow = 0L
                    framesInWindow = 0
                    metricTimer = nowMs
                }
            } catch (_: java.net.SocketTimeoutException) {
            }
            // The PC answers pings every 250 ms even when the screen is still, so silence means
            // the link is gone (PC app closed, Wi-Fi dropped). Say so instead of freezing.
            if (handshakeCompleted && running.get() && System.currentTimeMillis() - lastRxMs > LINK_LOST_MS) {
                Log.w("UltraDisplay", "No packets from $hostIp:$port for ${LINK_LOST_MS} ms; link lost")
                running.set(false)
                onError(
                    "Lost the connection to the PC. Check that both devices are still on the same Wi-Fi and Ultra Display is open on the PC.",
                    null
                )
            }
        }
    }

    private fun runTcpAdb() {
        val sock = Socket()
        sock.connect(InetSocketAddress("127.0.0.1", port), 1500)
        sock.tcpNoDelay = true
        sock.receiveBufferSize = 2 * 1024 * 1024
        val out = DataOutputStream(sock.getOutputStream())
        val inp = DataInputStream(sock.getInputStream())
        tcpOut = out

        sendTcpPacket(out, buildHandshake())
        Log.i("UltraDisplay", "Connected ADB TCP 127.0.0.1:$port and sent handshake")

        val reassembler = FrameReassembler()
        var lastFrameId = 0L
        var lastFrameSendUs = 0L
        var lastFrameRecvUs = 0L
        var bytesInWindow = 0L
        var framesInWindow = 0
        var metricTimer = System.currentTimeMillis()

        txThread = Thread({
            var pingTick = 0
            var handshakeWaitTicks = 0
            while (running.get()) {
                try {
                    if (!handshakeCompleted) {
                        Thread.sleep(600)
                        if (handshakeCompleted || !running.get()) continue
                        handshakeWaitTicks++
                        if (handshakeWaitTicks >= 25) {
                            Log.w("UltraDisplay", "ADB TCP handshake timed out")
                            running.set(false)
                            onError("The PC didn't answer over the USB cable. Make sure Ultra Display is open on the PC and USB debugging is allowed on this device.", null)
                            break
                        }
                        sendTcpPacket(out, buildHandshake(lastChallengedHostPubKey ?: hostPubKeyB64))
                        continue
                    }

                    Thread.sleep(50)
                    val nowUs = System.nanoTime() / 1000L
                    val fb = UltraProtocol.FeedbackTelemetry(
                        lastFrameId = lastFrameId,
                        lastFrameSendUs = lastFrameSendUs,
                        lastFrameRecvUs = lastFrameRecvUs,
                        lossPermille = 0,
                        fecRecovered = 0,
                        decodeUs = lastDecodeUs.get(),
                        requestIdr = requestIdrFlag.getAndSet(false)
                    )
                    val fbPkt = sealIfEncrypted(
                        UltraProtocol.encodeFeedbackPacket(fb, feedbackSeq.getAndIncrement(), nowUs)
                    )
                    sendTcpPacket(out, fbPkt)
                    pingTick++
                    if (pingTick % 5 == 0) {
                        sendTcpPacket(out, UltraProtocol.encodePingPacket(feedbackSeq.getAndIncrement(), nowUs))
                    }
                } catch (_: Throwable) {
                    break
                }
            }
        }, "ultra-adb-tx").apply { start() }

        val lenBuf = ByteArray(4)
        while (running.get()) {
            inp.readFully(lenBuf)
            val pktLen = ByteBuffer.wrap(lenBuf).order(ByteOrder.LITTLE_ENDIAN).int
            if (pktLen <= 0 || pktLen > 4_194_304) break
            val pkt = ByteArray(pktLen)
            inp.readFully(pkt)
            val recvUs = System.nanoTime() / 1000L
            bytesInWindow += pktLen

            processInboundPacket(pkt, 0, pktLen, recvUs, reassembler) { assembled ->
                lastFrameId = assembled.frameId
                lastFrameSendUs = assembled.sendTimestampUs
                lastFrameRecvUs = assembled.recvTimestampUs
                framesInWindow++
                onFrame(assembled)
            }

            val nowMs = System.currentTimeMillis()
            if (nowMs - metricTimer >= 1000L) {
                val elapsedSec = ((nowMs - metricTimer).coerceAtLeast(1)) / 1000f
                onMetrics(
                    StreamMetrics(
                        fps = (framesInWindow / elapsedSec).toInt(),
                        bitrateMbps = (bytesInWindow * 8f) / (elapsedSec * 1_000_000f),
                        rttMs = latestRttUs.get() / 1000f,
                        decodeMs = lastDecodeUs.get() / 1000f,
                        fecRecoveredCount = 0L,
                        linkLabel = "USB cable",
                        encrypted = sessionCipher != null,
                        displayMode = negotiatedMode
                    )
                )
                bytesInWindow = 0L
                framesInWindow = 0
                metricTimer = nowMs
            }
        }
        sock.close()
    }

    private fun sendTcpPacket(out: DataOutputStream, pkt: ByteArray) {
        val lenBytes = ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(pkt.size).array()
        synchronized(txLock) {
            out.write(lenBytes)
            out.write(pkt)
            out.flush()
        }
    }
}

/** Turns a low-level exception into something a person can act on, keeping the detail after a blank line. */
internal fun friendlyNetworkError(t: Throwable): String {
    val raw = t.message.orEmpty()
    val lower = raw.lowercase()
    val headline = when {
        t is java.net.UnknownHostException -> "That PC address could not be found. Check the IP address."
        "econnrefused" in lower || "connection refused" in lower ->
            "The PC refused the connection. Make sure Ultra Display is open on the PC."
        "enetunreach" in lower || "network is unreachable" in lower || "ehostunreach" in lower ->
            "This device can't reach the PC. Connect both to the same Wi-Fi, or use a USB cable."
        t is java.net.SocketTimeoutException || "timed out" in lower -> "The connection to the PC timed out."
        "eaddrinuse" in lower -> "Another app is using the Ultra Display port. Close it and try again."
        else -> "The connection to the PC was lost."
    }
    return if (raw.isBlank()) headline else "$headline\n\nDetails: $raw"
}

/** Silence from the PC longer than this ends the session with an error (ms). */
internal const val LINK_LOST_MS = 4000L

/** Stats label for a UDP session, from the PC's address. */
internal fun udpLinkLabel(hostIp: String): String = when {
    hostIp.startsWith("192.168.42.") || hostIp.startsWith("192.168.137.") -> "USB tethering"
    hostIp.startsWith("192.168.43.") || hostIp.startsWith("192.168.49.") -> "Hotspot"
    else -> "Wi-Fi"
}
