package dev.waystone.app.vm

import dev.waystone.app.log.Log
import dev.waystone.data.sync.SyncRepository
import dev.waystone.data.sync.runCatchingCancellable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.waystone_mobile.User
import uniffi.waystone_mobile.WebDav
import uniffi.waystone_mobile.createUser
import uniffi.waystone_mobile.ensureUserSpace
import uniffi.waystone_mobile.listUsers

sealed interface UserChoice {
    data class Existing(val user: User) : UserChoice

    data class New(val name: String) : UserChoice
}

/** The session of the picked user: its sync dav (`<server>/users/<slug>`) and repo. */
data class UserSession(val user: User, val dav: WebDav, val sync: SyncRepository)

/** Makes sure `users/<slug>` exists when a session opens; a failure is only logged (the session still opens). */
internal suspend fun ensureUserSpaceLogged(root: WebDav, slug: String, log: (String) -> Unit) {
    log("[user] ensuring the space of $slug")
    runCatchingCancellable { withContext(Dispatchers.IO) { ensureUserSpace(root, slug) } }
        .onSuccess { log("[user] space of $slug ready") }
        .onFailure { e -> log("[user] ensuring the space of $slug failed: ${e.javaClass.simpleName}: ${e.message}; session opens anyway") }
}

/**
 * The user step (setup, start without a user, Settings): lists the users of the server root,
 * creates or joins one, saves it in Settings and opens its session on the user's dav.
 */
class UserPickerEngine(
    private val settings: SettingsProvider,
    private val davProvider: DavProvider,
    private val log: (String) -> Unit = { Log.i(TAG, it) },
) {
    suspend fun list(): List<User> {
        val root = rootDav()
        log("[user] listing the users of the server")
        return try {
            withContext(Dispatchers.IO) { listUsers(root) }.also { log("[user] ${it.size} user(s) on the server") }
        } catch (e: Exception) {
            log("[user] listing users failed: ${e.javaClass.simpleName}: ${e.message}")
            throw e
        }
    }

    suspend fun choose(choice: UserChoice): UserSession {
        if (choice is UserChoice.New && choice.name.isBlank()) {
            log("[user] refused: blank name")
            throw IllegalArgumentException(BLANK_NAME)
        }
        val root = rootDav()
        try {
            // createUser makes the user's folder itself; a picked user's folder is made here.
            val user = when (choice) {
                is UserChoice.Existing -> choice.user.also {
                    log("[user] picked ${it.slug}")
                    withContext(Dispatchers.IO) { ensureUserSpace(root, it.slug) }
                }
                is UserChoice.New -> withContext(Dispatchers.IO) { createUser(root, choice.name) }
                    .also { log("[user] created or joined ${it.slug}") }
            }
            val old = settings.load()
            settings.save(old.copy(userSlug = user.slug, userName = user.name))
            log("[user] saved ${user.slug} (was ${old.userSlug ?: "none"})")
            val dav = davProvider.current() ?: error(NO_LOGIN)
            log("[user] session on ${user.slug}'s space")
            return UserSession(user, dav, SyncRepository(dav, old.deviceId))
        } catch (e: Exception) {
            log("[user] choosing a user failed: ${e.javaClass.simpleName}: ${e.message}")
            throw e
        }
    }

    private suspend fun rootDav(): WebDav = davProvider.root() ?: run {
        log("[user] no stored login: cannot reach the server")
        error(NO_LOGIN)
    }

    companion object {
        private const val TAG = "WS:USER"
        const val BLANK_NAME = "Enter a name"
        const val NO_LOGIN = "Not signed in: sign in again"

        /** A typed name wins (new or joined user), else the picked one; null = nothing to continue with. */
        fun choiceOf(selected: User?, newName: String): UserChoice? = when {
            newName.isNotBlank() -> UserChoice.New(newName)
            selected != null -> UserChoice.Existing(selected)
            else -> null
        }
    }
}
