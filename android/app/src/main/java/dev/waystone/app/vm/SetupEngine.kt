package dev.waystone.app.vm

import dev.waystone.app.log.Log
import dev.waystone.data.config.Settings
import dev.waystone.data.sync.runCatchingCancellable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.waystone_mobile.WebDav

sealed interface SetupResult {
    data object Connected : SetupResult

    data class Failed(val message: String) : SetupResult
}

/** Setup form values carried over from Settings (e.g. after "Forget this server"). */
data class SetupPrefill(val serverUrl: String, val username: String) {
    companion object {
        val EMPTY = SetupPrefill("", "")

        fun of(settings: Settings) = SetupPrefill(settings.serverUrl, settings.username.orEmpty())
    }
}

/** The setup / sign-in login check: a PROPFIND of the root, which throws when it is refused. */
internal suspend fun checkWebdavLogin(dav: WebDav, log: (String) -> Unit) {
    log("[session] checking login (PROPFIND /)")
    val entries = withContext(Dispatchers.IO) { dav.propfind("/") }
    log("[session] login ok (${entries.size} root entries)")
}

/** Pure setup flow: checks the WebDAV login with a PROPFIND of the root, then stores the creds. */
class SetupEngine(
    private val sessionCredStore: SessionCredStore,
    private val log: (String) -> Unit = { Log.i(TAG, it) },
) {
    suspend fun run(dav: WebDav, username: String, password: CharArray): SetupResult =
        runCatchingCancellable {
            log("[session] setup for user=$username")
            checkWebdavLogin(dav, log)
            sessionCredStore.clear()
            if (!sessionCredStore.saveCreds(username, password)) {
                log("[session] setup: storing the WebDAV creds failed")
                return SetupResult.Failed(CREDS_STORE_ERROR)
            }
            log("[session] setup: connected, creds stored")
            SetupResult.Connected
        }.getOrElse { e ->
            log("[session] setup failed: ${e.javaClass.simpleName}: ${e.message}")
            SetupResult.Failed(e.message ?: "Setup failed")
        }

    private companion object {
        const val TAG = "WS:SETUP"
        const val CREDS_STORE_ERROR = "Failed to store the login"
    }
}
