package com.ultradisplay.app.transport

import android.content.Context
import android.net.wifi.WifiManager
import android.util.Log
import com.ultradisplay.app.protocol.UltraProtocol
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.io.DataInputStream
import java.io.DataOutputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder

enum class LinkKind(val label: String, val priority: Int) {
    USB_ADB("USB cable", 0),
    USB_TETHER("USB tethering", 1),
    HOTSPOT("Hotspot", 2),
    WIFI_LAN("Wi-Fi / LAN", 3)
}

data class DiscoveredHost(
    val id: String,
    val hostName: String,
    val ip: String,
    val port: Int,
    val linkKind: LinkKind,
    val arch: String,
    val vddInstalled: Boolean,
    val vddBlocked: Boolean = false,
    val encrypted: Boolean = true,
    val hostPubKeyB64: String = "",
    val monitors: List<UltraProtocol.DiscoveredMonitor>,
    val lastSeenMs: Long,
    /** Found by pinging the local network rather than by the PC's broadcast (no PC details). */
    val probed: Boolean = false
)

/**
 * Finds PCs running Ultra Display three ways:
 *  1. the PC's broadcast on UDP 48789 (needs a Wi-Fi multicast lock on most phones/tablets),
 *  2. a ping sweep of this device's local network on the PC's stream ports, for routers that
 *     drop broadcasts (the PC answers any ping with a pong),
 *  3. the USB cable (adb reverse to 127.0.0.1).
 */
class DiscoveryClient {
    private val _hosts = MutableStateFlow<List<DiscoveredHost>>(emptyList())
    val hosts: StateFlow<List<DiscoveredHost>> = _hosts

    private var udpJob: Job? = null
    private var adbJob: Job? = null
    private var probeJob: Job? = null
    private var multicastLock: WifiManager.MulticastLock? = null

    fun start(scope: CoroutineScope, context: Context? = null) {
        if (udpJob != null) return
        val map = LinkedHashMap<String, DiscoveredHost>()
        val appContext = context?.applicationContext
        val store = appContext?.let { PairedHostStore(it) }

        appContext?.let { acquireMulticastLock(it) }

        udpJob = scope.launch(Dispatchers.IO) {
            while (isActive) {
                var socket: DatagramSocket? = null
                try {
                    socket = DatagramSocket(null).apply {
                        reuseAddress = true
                        broadcast = true
                        soTimeout = 1000
                        bind(InetSocketAddress(UltraProtocol.DISCOVERY_PORT))
                    }
                    val buf = ByteArray(4096)
                    val pkt = DatagramPacket(buf, buf.size)
                    while (isActive) {
                        try {
                            pkt.setLength(buf.size)
                            socket.receive(pkt)
                            val beacon = UltraProtocol.DiscoveryBeacon.parse(pkt.data, pkt.length)
                            val ip = pkt.address?.hostAddress
                            if (beacon != null && ip != null) {
                                val entry = DiscoveredHost(
                                    id = "udp:$ip:${beacon.udpPort}",
                                    hostName = beacon.hostName,
                                    ip = ip,
                                    port = beacon.udpPort,
                                    linkKind = classifyIp(ip),
                                    arch = beacon.arch,
                                    vddInstalled = beacon.vddInstalled,
                                    vddBlocked = beacon.vddBlocked,
                                    encrypted = beacon.encrypted,
                                    hostPubKeyB64 = beacon.hostPubKeyB64,
                                    monitors = beacon.monitors,
                                    lastSeenMs = System.currentTimeMillis()
                                )
                                store?.let { runCatching { it.refreshAddress(beacon.hostName, ip, beacon.udpPort) } }
                                synchronized(map) {
                                    map[entry.id] = entry
                                    publishSorted(map)
                                }
                            }
                        } catch (_: java.net.SocketTimeoutException) {
                            synchronized(map) { publishSorted(map) }
                        }
                    }
                } catch (t: Throwable) {
                    Log.w(TAG, "Discovery listener failed, retrying: ${t.message}")
                } finally {
                    socket?.close()
                }
                delay(2000)
            }
        }

        probeJob = scope.launch(Dispatchers.IO) {
            while (isActive) {
                try {
                    probeLocalNetwork(map, store)
                } catch (t: Throwable) {
                    Log.w(TAG, "Network probe failed: ${t.message}")
                }
                delay(PROBE_INTERVAL_MS)
            }
        }

        adbJob = scope.launch(Dispatchers.IO) {
            while (isActive) {
                val adbReachable = try {
                    Socket().use { s ->
                        s.soTimeout = 400
                        s.connect(InetSocketAddress("127.0.0.1", UltraProtocol.DEFAULT_PORT), 300)
                        val out = DataOutputStream(s.getOutputStream())
                        val inp = DataInputStream(s.getInputStream())
                        val ping = UltraProtocol.encodePingPacket(1L, System.nanoTime() / 1000L)
                        val lenBuf = ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(ping.size).array()
                        out.write(lenBuf)
                        out.write(ping)
                        out.flush()
                        val rLenBuf = ByteArray(4)
                        inp.readFully(rLenBuf)
                        val rLen = ByteBuffer.wrap(rLenBuf).order(ByteOrder.LITTLE_ENDIAN).int
                        if (rLen in UltraProtocol.HEADER_SIZE..1024) {
                            val resp = ByteArray(rLen)
                            inp.readFully(resp)
                            UltraProtocol.parseHeader(resp, 0, rLen)?.msgType == UltraProtocol.MSG_PONG
                        } else {
                            false
                        }
                    }
                } catch (_: Throwable) {
                    false
                }
                synchronized(map) {
                    if (adbReachable) {
                        map["adb:127.0.0.1"] = DiscoveredHost(
                            id = "adb:127.0.0.1",
                            hostName = "Windows PC",
                            ip = "127.0.0.1",
                            port = UltraProtocol.DEFAULT_PORT,
                            linkKind = LinkKind.USB_ADB,
                            arch = "usb",
                            vddInstalled = false,
                            encrypted = false,
                            monitors = emptyList(),
                            lastSeenMs = System.currentTimeMillis()
                        )
                    } else {
                        map.remove("adb:127.0.0.1")
                    }
                    publishSorted(map)
                }
                delay(1200)
            }
        }
    }

    fun stop() {
        udpJob?.cancel()
        adbJob?.cancel()
        probeJob?.cancel()
        udpJob = null
        adbJob = null
        probeJob = null
        runCatching { multicastLock?.takeIf { it.isHeld }?.release() }
        multicastLock = null
    }

    private fun acquireMulticastLock(context: Context) {
        runCatching {
            val wifi = context.getSystemService(Context.WIFI_SERVICE) as? WifiManager ?: return
            multicastLock = wifi.createMulticastLock("ultra-display-discovery").apply {
                setReferenceCounted(false)
                acquire()
            }
        }.onFailure { Log.w(TAG, "No multicast lock: ${it.message}") }
    }

    /**
     * Pings every address of this device's local IPv4 networks (at most a /24 around our own
     * address) on the PC's first stream ports, and lists every PC that answers.
     */
    private suspend fun probeLocalNetwork(map: LinkedHashMap<String, DiscoveredHost>, store: PairedHostStore?) {
        val targets = localSubnetTargets()
        if (targets.isEmpty()) return
        DatagramSocket().use { sock ->
            sock.soTimeout = 150
            val ping = UltraProtocol.encodePingPacket(PROBE_SEQ, System.nanoTime() / 1000L)
            for (addr in targets) {
                for (port in PROBE_PORTS) {
                    runCatching { sock.send(DatagramPacket(ping, ping.size, addr, port)) }
                }
            }
            val buf = ByteArray(512)
            val pkt = DatagramPacket(buf, buf.size)
            val deadline = System.currentTimeMillis() + 1200
            val saved = runCatching { store?.loadAll() }.getOrNull().orEmpty()
            while (System.currentTimeMillis() < deadline) {
                try {
                    pkt.setLength(buf.size)
                    sock.receive(pkt)
                } catch (_: java.net.SocketTimeoutException) {
                    continue
                }
                if (UltraProtocol.parseHeader(pkt.data, 0, pkt.length)?.msgType != UltraProtocol.MSG_PONG) continue
                val ip = pkt.address?.hostAddress ?: continue
                val port = pkt.port
                val id = "udp:$ip:$port"
                val name = saved.firstOrNull { it.ip == ip }?.hostName ?: "Windows PC ($ip)"
                synchronized(map) {
                    val existing = map[id]
                    // A broadcast entry has the real details; only refresh its timestamp.
                    map[id] = existing?.copy(lastSeenMs = System.currentTimeMillis())
                        ?: DiscoveredHost(
                            id = id,
                            hostName = name,
                            ip = ip,
                            port = port,
                            linkKind = classifyIp(ip),
                            arch = "",
                            vddInstalled = false,
                            encrypted = false,
                            monitors = emptyList(),
                            lastSeenMs = System.currentTimeMillis(),
                            probed = true
                        )
                    publishSorted(map)
                }
            }
        }
    }

    private fun localSubnetTargets(): List<InetAddress> {
        val out = ArrayList<InetAddress>()
        val ifaces = runCatching { NetworkInterface.getNetworkInterfaces()?.toList() }.getOrNull().orEmpty()
        for (ni in ifaces) {
            if (!runCatching { ni.isUp && !ni.isLoopback }.getOrDefault(false)) continue
            // Skip mobile data and VPN tunnels: the PC is on Wi-Fi, a hotspot or USB tethering.
            val name = ni.name.lowercase()
            if (name.startsWith("rmnet") || name.startsWith("ccmni") || name.startsWith("tun") || name.startsWith("dummy")) continue
            for (ia in ni.interfaceAddresses) {
                val a = ia.address as? Inet4Address ?: continue
                if (!a.isSiteLocalAddress) continue
                val b = a.address
                for (last in 1..254) {
                    if (last == (b[3].toInt() and 0xFF)) continue
                    out.add(InetAddress.getByAddress(byteArrayOf(b[0], b[1], b[2], last.toByte())))
                }
            }
        }
        return out
    }

    private fun publishSorted(map: LinkedHashMap<String, DiscoveredHost>) {
        val now = System.currentTimeMillis()
        val iter = map.entries.iterator()
        while (iter.hasNext()) {
            val e = iter.next()
            val ttl = if (e.value.probed) PROBE_TTL_MS else BEACON_TTL_MS
            if (e.value.linkKind != LinkKind.USB_ADB && now - e.value.lastSeenMs > ttl) {
                iter.remove()
            }
        }
        // A PC found both by broadcast and by probe appears once (the broadcast has its name).
        val beaconIps = map.values.filter { !it.probed }.map { it.ip to it.port }.toSet()
        _hosts.value = map.values
            .filter { !(it.probed && (it.ip to it.port) in beaconIps) }
            .sortedWith(compareBy<DiscoveredHost> { it.linkKind.priority }.thenBy { it.hostName })
    }

    private fun classifyIp(ip: String): LinkKind {
        return when {
            ip.startsWith("192.168.42.") || ip.startsWith("192.168.137.") -> LinkKind.USB_TETHER
            ip.startsWith("192.168.43.") || ip.startsWith("192.168.49.") -> LinkKind.HOTSPOT
            else -> LinkKind.WIFI_LAN
        }
    }

    private companion object {
        const val TAG = "UltraDiscovery"
        const val PROBE_SEQ = 0x5544L
        const val PROBE_INTERVAL_MS = 4000L
        const val PROBE_TTL_MS = 10_000L
        const val BEACON_TTL_MS = 5000L
        /** The PC binds 48790 and falls back upward if it's taken. */
        val PROBE_PORTS = intArrayOf(UltraProtocol.DEFAULT_PORT, UltraProtocol.DEFAULT_PORT + 1, UltraProtocol.DEFAULT_PORT + 2)
    }
}
