package dev.yunexal.mobile

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID

data class PanelHost(
    val id: String,
    val name: String,
    val url: String,
    val allowSelfSignedTls: Boolean = false,
)

class HostStore(context: Context) {
    private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    fun listHosts(): List<PanelHost> {
        val raw = prefs.getString(KEY_HOSTS, null) ?: return emptyList()
        val result = mutableListOf<PanelHost>()
        try {
            val arr = JSONArray(raw)
            for (i in 0 until arr.length()) {
                val obj = arr.optJSONObject(i) ?: continue
                val id = obj.optString("id").ifBlank { UUID.randomUUID().toString() }
                val name = obj.optString("name").ifBlank { "Yunexal Panel" }
                val url = obj.optString("url").trim()
                if (url.isNotEmpty()) {
                    result.add(
                        PanelHost(
                            id = id,
                            name = name,
                            url = url,
                            allowSelfSignedTls = obj.optBoolean("allowSelfSignedTls", false),
                        ),
                    )
                }
            }
        } catch (_: Exception) {
            return emptyList()
        }
        return result
    }

    fun activeHost(): PanelHost? {
        val hosts = listHosts()
        if (hosts.isEmpty()) return null
        val activeId = prefs.getString(KEY_ACTIVE_ID, null)
        return hosts.firstOrNull { it.id == activeId } ?: hosts.first()
    }

    fun setActiveHost(id: String) {
        prefs.edit().putString(KEY_ACTIVE_ID, id).apply()
    }

    fun upsertHost(host: PanelHost): PanelHost {
        val normalized = host.copy(
            name = host.name.trim().ifBlank { deriveName(host.url) },
            url = normalizeUrl(host.url),
        )
        val hosts = listHosts().toMutableList()
        val idx = hosts.indexOfFirst { it.id == normalized.id }
        if (idx >= 0) {
            hosts[idx] = normalized
        } else {
            hosts.add(normalized)
        }
        saveHosts(hosts)
        if (prefs.getString(KEY_ACTIVE_ID, null).isNullOrBlank()) {
            setActiveHost(normalized.id)
        }
        return normalized
    }

    fun deleteHost(id: String) {
        val hosts = listHosts().filterNot { it.id == id }
        saveHosts(hosts)
        if (prefs.getString(KEY_ACTIVE_ID, null) == id) {
            prefs.edit().putString(KEY_ACTIVE_ID, hosts.firstOrNull()?.id).apply()
        }
    }

    private fun saveHosts(hosts: List<PanelHost>) {
        val arr = JSONArray()
        for (h in hosts) {
            val obj = JSONObject()
            obj.put("id", h.id)
            obj.put("name", h.name)
            obj.put("url", h.url)
            obj.put("allowSelfSignedTls", h.allowSelfSignedTls)
            arr.put(obj)
        }
        prefs.edit().putString(KEY_HOSTS, arr.toString()).apply()
    }

    companion object {
        private const val PREFS_NAME = "yunexal_mobile_hosts"
        private const val KEY_HOSTS = "hosts_json"
        private const val KEY_ACTIVE_ID = "active_host_id"

        fun normalizeUrl(raw: String): String {
            val trimmed = raw.trim().trimEnd('/')
            if (trimmed.isEmpty()) return ""
            return if (trimmed.startsWith("http://", ignoreCase = true) ||
                trimmed.startsWith("https://", ignoreCase = true)
            ) {
                trimmed
            } else {
                "http://$trimmed"
            }
        }

        fun deriveName(rawUrl: String): String {
            val cleaned = rawUrl.trim()
                .removePrefix("https://")
                .removePrefix("http://")
                .substringBefore('/')
            return cleaned.ifBlank { "Yunexal Panel" }
        }
    }
}
