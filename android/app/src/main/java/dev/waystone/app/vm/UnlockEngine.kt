package dev.waystone.app.vm

import dev.waystone.app.log.Log
import dev.waystone.data.config.Settings
import dev.waystone.data.sync.SyncRepository
import dev.waystone.data.sync.runCatchingCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import uniffi.waystone_mobile.WebDav

sealed interface UnlockResult {
    data class Unlocked(val dav: WebDav, val sync: SyncRepository) : UnlockResult

    /** Signed in, but no user is picked on this device yet: the user step comes first. */
    data object NeedsUser : UnlockResult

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
            val root = davProvider.root() ?: error(NOT_CONFIGURED)
            // Probe the server so rejected stored creds (401) surface here, not mid-sync.
            checkWebdavLogin(root, log)
            log("[session] auto sign-in: stored creds accepted")
            val loaded = settings.load()
            openUserSession(root, loaded) { storedUserDav() }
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
        val username = loaded.username ?: ""
        val root = when {
            havePassword -> {
                if (loaded.serverUrl.isBlank()) return UnlockResult.Failed(NOT_CONFIGURED)
                davFactory.create(loaded.serverUrl, username, String(webdavPassword))
            }
            needsWebdavPassword.value -> return UnlockResult.Failed("WebDAV password is required")
            else -> davProvider.root() ?: return UnlockResult.Failed(NOT_CONFIGURED)
        }
        return try {
            runCatchingCancellable {
                checkWebdavLogin(root, log)
                if (havePassword && !sessionCredStore.saveCreds(username, webdavPassword.copyOf())) {
                    log("[session] sign-in: storing the WebDAV creds failed; session kept for this run only")
                }
                log("[session] sign-in succeeded (newPassword=$havePassword)")
                openUserSession(root, loaded) { slug ->
                    if (havePassword) {
                        davFactory.create(loaded.serverUrl, username, String(webdavPassword), slug)
                    } else {
                        storedUserDav()
                    }
                }
            }.getOrElse { e ->
                log("[session] sign-in failed: ${e.javaClass.simpleName}: ${e.message}")
                UnlockResult.Failed(e.message ?: "Sign-in failed")
            }
        } finally {
            zeroizeWebdavPassword()
        }
    }

    /** After the login check: the user step when none is picked, else that user's session (space ensured once). */
    private suspend fun openUserSession(
        root: WebDav,
        loaded: Settings,
        userDav: suspend (slug: String) -> WebDav,
    ): UnlockResult {
        val slug = loaded.userSlug
        if (slug == null) {
            log("[user] no user picked on this device: user step")
            return UnlockResult.NeedsUser
        }
        ensureUserSpaceLogged(root, slug, log)
        val dav = userDav(slug)
        log("[session] session opened for user $slug")
        return UnlockResult.Unlocked(dav, SyncRepository(dav, loaded.deviceId))
    }

    /** The sync dav from the stored creds, at the saved user's space. */
    private suspend fun storedUserDav(): WebDav = davProvider.current() ?: error(NOT_CONFIGURED)

    internal fun webdavPasswordRef(): CharArray = webdavPassword

    private companion object {
        const val TAG = "WS:UNLOCK"
        const val NOT_CONFIGURED = "Server is not configured"
    }
}
