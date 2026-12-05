package com.ultradisplay.app.transport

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
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder

enum class LinkKind(val label: String, val priority: Int) {
    USB_ADB("USB ADB", 0),
    USB_TETHER("USB Tether", 1),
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
    val lastSeenMs: Long
)

class DiscoveryClient {
    private val _hosts = MutableStateFlow<List<DiscoveredHost>>(emptyList())
    val hosts: StateFlow<List<DiscoveredHost>> = _hosts

    private var udpJob: Job? = null
    private var adbJob: Job? = null

    fun start(scope: CoroutineScope) {
        if (udpJob != null) return
        val map = LinkedHashMap<String, DiscoveredHost>()

        udpJob = scope.launch(Dispatchers.IO) {
            var socket: DatagramSocket? = null
            try {
                socket = DatagramSocket(null).apply {
                    reuseAddress = true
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
                            val kind = classifyIp(ip)
                            val entry = DiscoveredHost(
                                id = "udp:$ip:${beacon.udpPort}",
                                hostName = beacon.hostName,
                                ip = ip,
                                port = beacon.udpPort,
                                linkKind = kind,
                                arch = beacon.arch,
                                vddInstalled = beacon.vddInstalled,
                                vddBlocked = beacon.vddBlocked,
                                encrypted = beacon.encrypted,
                                hostPubKeyB64 = beacon.hostPubKeyB64,
                                monitors = beacon.monitors,
                                lastSeenMs = System.currentTimeMillis()
                            )
                            synchronized(map) {
                                map[entry.id] = entry
                                publishSorted(map)
                            }
                        }
                    } catch (_: java.net.SocketTimeoutException) {
                        synchronized(map) { publishSorted(map) }
                    }
                }
            } catch (_: Throwable) {
            } finally {
                socket?.close()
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
                            hostName = "Windows PC (USB Cable)",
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
        udpJob = null
        adbJob = null
    }

    private fun publishSorted(map: LinkedHashMap<String, DiscoveredHost>) {
        val now = System.currentTimeMillis()
        val iter = map.entries.iterator()
        while (iter.hasNext()) {
            val e = iter.next()
            if (e.value.linkKind != LinkKind.USB_ADB && now - e.value.lastSeenMs > 5000) {
                iter.remove()
            }
        }
        _hosts.value = map.values.sortedWith(
            compareBy<DiscoveredHost> { it.linkKind.priority }.thenBy { it.hostName }
        )
    }

    private fun classifyIp(ip: String): LinkKind {
        return when {
            ip.startsWith("192.168.42.") || ip.startsWith("192.168.137.") -> LinkKind.USB_TETHER
            ip.startsWith("192.168.43.") || ip.startsWith("192.168.49.") -> LinkKind.HOTSPOT
            else -> LinkKind.WIFI_LAN
        }
    }
}
