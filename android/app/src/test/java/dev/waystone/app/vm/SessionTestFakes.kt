package dev.waystone.app.vm

import uniffi.waystone_mobile.WaystoneException
import uniffi.waystone_mobile.WebDav

internal class FakeSessionCredStore(
    var creds: Pair<String, CharArray>? = null,
) : SessionCredStore {
    val savedCreds = mutableListOf<Pair<String, CharArray>>()
    var clearCount = 0

    override suspend fun loadCreds(): Pair<String, CharArray>? = creds
    override suspend fun saveCreds(username: String, password: CharArray): Boolean {
        savedCreds += username to password.copyOf()
        password.fill('\u0000')
        return true
    }

    override suspend fun clear() {
        clearCount++
        creds = null
    }
}

/** In-memory WebDAV; [rejectAuth] makes every request fail like a 401 from the server. */
internal class FakeWebDav(
    private val rejectAuth: Boolean = false,
) : WebDav {
    val puts = mutableListOf<Pair<String, ByteArray>>()
    val gets = mutableListOf<String>()
    val propfinds = mutableListOf<String>()

    private fun checkAuth(method: String, path: String) {
        if (rejectAuth) throw WaystoneException.WebDav("$method $path returned 401")
    }

    override fun get(path: String): ByteArray? {
        gets += path
        checkAuth("GET", path)
        return null
    }

    override fun put(path: String, body: ByteArray) {
        checkAuth("PUT", path)
        puts += path to body
    }

    override fun exists(path: String): Boolean {
        checkAuth("HEAD", path)
        return true
    }

    override fun propfind(path: String): List<String> {
        propfinds += path
        checkAuth("PROPFIND", path)
        return emptyList()
    }

    override fun mkdirP(path: String) {
        checkAuth("MKCOL", path)
    }
}
