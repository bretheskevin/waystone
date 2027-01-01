package dev.waystone.data.session

interface SessionStore {
    /** Encrypt "user\npass" and persist; zeroizes [password]. false on failure. */
    fun saveCreds(username: String, password: CharArray): Boolean

    /** null when absent/corrupt; caller clears the returned CharArray. */
    fun loadCreds(): Pair<String, CharArray>?

    fun clear()
}
