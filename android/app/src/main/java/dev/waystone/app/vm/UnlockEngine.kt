package dev.waystone.app.vm

import dev.waystone.app.log.Log
import dev.waystone.data.sync.SyncRepository
import dev.waystone.data.sync.runCatchingCancellable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.withContext
import uniffi.waystone_mobile.WebDav

sealed interface UnlockResult {
    data class Unlocked(val dav: WebDav, val sync: SyncRepository) : UnlockResult

    /** Show the sign-in form; true when the stored creds were cleared (fresh sign-in required). */
    data class Form(val clearedStoredSession: Boolean) : UnlockResult

    data class Failed(val message: String) : UnlockResult
}

/**
 * Pure sign-in flow, seam-injected so it stays unit-testable without Robolectric.
 * The WebDAV password lives only in [webdavPassword], never in state objects, and is
 * zeroized on submit and by [zeroizeWebdavPassword] (called on navigation-away).
 */
class UnlockEngine(
    private val settings: SettingsProvider,
    private val sessionCredStore: SessionCredStore,
    private val davProvider: DavProvider,
    private val davFactory: DavFactory,
    private val log: (String) -> Unit = { Log.i(TAG, it) },
) {
    val needsWebdavPassword = MutableStateFlow(false)

    private var webdavPassword = charArrayOf()

    fun updateWebdavPassword(value: String) {
        webdavPassword.fill('\u0000')
        webdavPassword = value.toCharArray()
    }

    fun zeroizeWebdavPassword() {
        webdavPassword.fill('\u0000')
        webdavPassword = charArrayOf()
    }

    suspend fun attemptAutoUnlock(): UnlockResult {
        val creds = runCatchingCancellable { sessionCredStore.loadCreds() }.getOrNull()
        if (creds == null) {
            log("[session] auto sign-in: no stored creds, waiting for the WebDAV password")
            needsWebdavPassword.value = true
            return UnlockResult.Form(clearedStoredSession = false)
        }
        creds.second.fill('\u0000')
        return runCatchingCancellable {
            val dav = davProvider.current() ?: error("Server is not configured")
            // Probe the server so rejected stored creds (401) surface here, not mid-sync.
            checkLogin(dav)
            log("[session] auto sign-in: stored creds accepted")
            UnlockResult.Unlocked(dav, SyncRepository(dav, settings.load().deviceId))
        }.getOrElse { e ->
            log("[session] auto sign-in failed: ${e.javaClass.simpleName}; clearing stored creds")
            sessionCredStore.clear()
            needsWebdavPassword.value = true
            UnlockResult.Form(clearedStoredSession = true)
        }
    }

    suspend fun submit(): UnlockResult {
        val loaded = settings.load()
        val havePassword = webdavPassword.isNotEmpty()
        val dav = when {
            havePassword -> {
                if (loaded.serverUrl.isBlank()) return UnlockResult.Failed("Server is not configured")
                davFactory.create(loaded.serverUrl, loaded.username ?: "", String(webdavPassword))
            }
            needsWebdavPassword.value -> return UnlockResult.Failed("WebDAV password is required")
            else -> davProvider.current() ?: return UnlockResult.Failed("Server is not configured")
        }
        return try {
            runCatchingCancellable {
                checkLogin(dav)
                if (havePassword && !sessionCredStore.saveCreds(loaded.username ?: "", webdavPassword.copyOf())) {
                    log("[session] sign-in: storing the WebDAV creds failed; session kept for this run only")
                }
                log("[session] sign-in succeeded (newPassword=$havePassword)")
                UnlockResult.Unlocked(dav, SyncRepository(dav, loaded.deviceId))
            }.getOrElse { e ->
                log("[session] sign-in failed: ${e.javaClass.simpleName}: ${e.message}")
                UnlockResult.Failed(e.message ?: "Sign-in failed")
            }
        } finally {
            zeroizeWebdavPassword()
        }
    }

    private suspend fun checkLogin(dav: WebDav) {
        log("[session] checking login (PROPFIND /)")
        val entries = withContext(Dispatchers.IO) { dav.propfind("/") }
        log("[session] login ok (${entries.size} root entries)")
    }

    internal fun webdavPasswordRef(): CharArray = webdavPassword

    private companion object {
        const val TAG = "WS:UNLOCK"
    }
}
