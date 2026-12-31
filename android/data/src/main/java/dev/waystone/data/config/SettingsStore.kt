package dev.waystone.data.config

import android.content.Context
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import java.util.logging.Logger
import kotlinx.coroutines.flow.first
import uniffi.waystone_mobile.redactUrl

private val Context.settingsDataStore by preferencesDataStore("waystone_settings")

class SettingsStore(private val context: Context) {

    private val log = Logger.getLogger(SettingsStore::class.java.name)
    private val key = stringPreferencesKey("settings_json")

    suspend fun load(): Settings {
        val raw = context.settingsDataStore.data.first()[key]
        val settings = SettingsCodec.decode(raw)
        log.info("settings loaded: deviceId=${settings.deviceId} server=${redactUrl(settings.serverUrl)} sources=${settings.sources.size} user=${settings.userSlug ?: "none"}")
        return settings
    }

    suspend fun save(settings: Settings) {
        context.settingsDataStore.edit { it[key] = SettingsCodec.encode(settings) }
        log.info("settings saved: deviceId=${settings.deviceId} user=${settings.userSlug ?: "none"}")
    }

    companion object {
        /** True when the sync target moved: another server, or another user's space on it. */
        fun serverChanged(old: Settings?, new: Settings): Boolean =
            old == null || old.serverUrl != new.serverUrl || old.userSlug != new.userSlug
    }
}
