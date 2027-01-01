package dev.waystone.data.config

import java.util.UUID
import java.util.logging.Level
import java.util.logging.Logger
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import uniffi.waystone_mobile.userBaseUrl

@Serializable
data class SourceFolder(
    val uri: String,
    val adapter: String,
    val system: String,
    /** External save tree (SAF) for emulator presets whose saves live outside the ROM folder. */
    val saveUri: String? = null,
    /** EmulatorPreset.id, or null for a manual source. */
    val preset: String? = null,
) {
    /** Identity of a configured source: one ROM folder can back several presets. Not serialized. */
    val key: String get() = listOf(uri, adapter, system, saveUri.orEmpty(), preset.orEmpty()).joinToString("|")
}

@Serializable
data class Settings(
    val deviceId: String,
    val serverUrl: String = "",
    val conflictPolicy: String = "newest-wins",
    val username: String? = null,
    val safetyBackup: Boolean = true,
    val sources: List<SourceFolder> = emptyList(),
    /** Save space `users/<slug>/` on the server; null until a user is picked (sync is blocked). */
    val userSlug: String? = null,
    /** Display name of [userSlug], from its `user.json`. */
    val userName: String? = null,
)

/** Settings for the server [serverUrl] (trimmed) and login [username]; another server drops the user (its list is per server). */
fun Settings.withServer(serverUrl: String, username: String?): Settings {
    val url = serverUrl.trim()
    val keepUser = url == this.serverUrl.trim()
    return copy(
        serverUrl = url,
        username = username,
        userSlug = userSlug.takeIf { keepUser },
        userName = userName.takeIf { keepUser },
    )
}

/**
 * WebDAV base URL: the server root for a null [userSlug] (login check, user list),
 * else the user's save space `<server>/users/<slug>`, where every sync path lives.
 */
fun davBaseUrl(serverUrl: String, userSlug: String?): String {
    val root = serverUrl.trim()
    return if (userSlug == null) root else userBaseUrl(root, userSlug)
}

object SettingsCodec {
    private val log = Logger.getLogger(SettingsCodec::class.java.name)

    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
    }

    fun encode(settings: Settings): String = json.encodeToString(settings)

    fun decode(raw: String?): Settings {
        if (raw == null) return fresh()
        return try {
            json.decodeFromString<Settings>(raw)
        } catch (e: Exception) {
            log.log(Level.WARNING, "settings decode failed, generating fresh deviceId", e)
            fresh()
        }
    }

    private fun fresh() = Settings(deviceId = UUID.randomUUID().toString())
}
