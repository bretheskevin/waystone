package dev.waystone.app.vm

/**
 * Drops this device's login (stored WebDAV creds) and the in-memory session.
 * Settings and server data are left untouched.
 */
internal suspend fun forgetSession(
    store: SessionCredStore,
    onSessionCleared: () -> Unit,
    log: (String) -> Unit,
) {
    log("[session] forget: clearing stored WebDAV creds")
    store.clear()
    onSessionCleared()
    log("[session] forget: stored login and in-memory session cleared")
}
