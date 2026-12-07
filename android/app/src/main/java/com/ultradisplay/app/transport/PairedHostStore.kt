package com.ultradisplay.app.transport

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject

data class SavedHost(
    val hostName: String,
    val ip: String,
    val port: Int,
    val pin: String,
    val hostPubKeyB64: String,
    val rawLan: Boolean
) {
    val key: String
        get() = if (hostPubKeyB64.isNotBlank()) hostPubKeyB64 else ip
}

class PairedHostStore(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences(
        "ultra_display_paired_hosts",
        Context.MODE_PRIVATE
    )

    fun loadAll(): List<SavedHost> {
        val raw = prefs.getString("hosts_json", null) ?: return emptyList()
        return try {
            val arr = JSONArray(raw)
            buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.getJSONObject(i)
                    add(
                        SavedHost(
                            hostName = o.optString("hostName", "Windows PC"),
                            ip = o.optString("ip", ""),
                            port = o.optInt("port", 48790),
                            pin = o.optString("pin", ""),
                            hostPubKeyB64 = o.optString("hostPubKeyB64", ""),
                            rawLan = o.optBoolean("rawLan", false)
                        )
                    )
                }
            }
        } catch (_: Throwable) {
            emptyList()
        }
    }

    fun findByHostKeyOrIp(hostPubKeyB64: String, ip: String): SavedHost? {
        val all = loadAll()
        if (hostPubKeyB64.isNotBlank()) {
            all.firstOrNull { it.hostPubKeyB64 == hostPubKeyB64 }?.let { return it }
        }
        return all.firstOrNull { it.ip == ip }
    }

    fun save(host: SavedHost) {
        val current = loadAll().filterNot {
            it.key == host.key ||
                (host.ip.isNotBlank() && it.ip == host.ip) ||
                // Same PC under a new address (the router gave it a different IP).
                (isRealName(host.hostName) && it.hostName == host.hostName)
        }
        val updated = listOf(host) + current
        writeList(updated.take(12))
    }

    /**
     * A PC we saved has shown up at a new address (seen by discovery): point the saved entry
     * at it, so "Recent PCs" never keeps an address that no longer works.
     */
    fun refreshAddress(hostName: String, ip: String, port: Int) {
        if (!isRealName(hostName)) return
        val all = loadAll()
        val idx = all.indexOfFirst { it.hostName == hostName }
        if (idx < 0) return
        val old = all[idx]
        if (old.ip == ip && old.port == port) return
        val updated = all.toMutableList().apply {
            set(idx, old.copy(ip = ip, port = port))
        }.distinctBy { it.ip }
        writeList(updated)
    }

    private fun isRealName(name: String): Boolean = name.isNotBlank() && name != "Windows PC"

    fun remove(key: String) {
        writeList(loadAll().filterNot { it.key == key || it.ip == key })
    }

    private fun writeList(list: List<SavedHost>) {
        val arr = JSONArray()
        for (h in list) {
            val o = JSONObject()
            o.put("hostName", h.hostName)
            o.put("ip", h.ip)
            o.put("port", h.port)
            o.put("pin", h.pin)
            o.put("hostPubKeyB64", h.hostPubKeyB64)
            o.put("rawLan", h.rawLan)
            arr.put(o)
        }
        prefs.edit().putString("hosts_json", arr.toString()).apply()
    }
}
