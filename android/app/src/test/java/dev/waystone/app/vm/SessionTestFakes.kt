package dev.waystone.app.vm

import dev.waystone.data.config.Settings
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

internal class FakeSettingsProvider(var settings: Settings) : SettingsProvider {
    val saved = mutableListOf<Settings>()

    override suspend fun load(): Settings = settings
    override suspend fun save(settings: Settings) {
        saved += settings
        this.settings = settings
    }
}

/** Root dav [root]; user dav from [userDav] for the slug saved in [settings], null without one. */
internal class FakeDavProvider(
    private val settings: FakeSettingsProvider?,
    private val root: WebDav?,
    private val userDav: (String) -> WebDav? = { null },
) : DavProvider {
    val currentSlugs = mutableListOf<String>()

    override suspend fun root(): WebDav? = root
    override suspend fun current(): WebDav? {
        val slug = settings?.settings?.userSlug ?: return null
        currentSlugs += slug
        return userDav(slug)
    }
}

internal data class CreatedDav(val serverUrl: String, val username: String, val password: String, val userSlug: String?)

/** Returns [root] for a root dav and [user] for a user's dav, recording every call. */
internal class RecordingDavFactory(private val root: WebDav, private val user: WebDav = root) : DavFactory {
    val created = mutableListOf<CreatedDav>()
    override suspend fun create(serverUrl: String, username: String, password: String, userSlug: String?): WebDav {
        created += CreatedDav(serverUrl, username, password, userSlug)
        return if (userSlug == null) root else user
    }
}

/**
 * In-memory WebDAV (files + MKCOL'd folders; PROPFIND lists a folder's child folders as hrefs);
 * [rejectAuth] makes every request fail like a 401 from the server.
 */
internal class FakeWebDav(
    private val rejectAuth: Boolean = false,
    /** Fails MKCOL only, like a server refusing to create a folder. */
    private val failMkdir: Boolean = false,
) : WebDav {
    val puts = mutableListOf<Pair<String, ByteArray>>()
    val gets = mutableListOf<String>()
    val propfinds = mutableListOf<String>()
    val mkdirs = mutableListOf<String>()
    val files = mutableMapOf<String, ByteArray>()
    val dirs = mutableSetOf<String>()

    private fun checkAuth(method: String, path: String) {
        if (rejectAuth) throw WaystoneException.WebDav("$method $path returned 401")
    }

    override fun get(path: String): ByteArray? {
        gets += path
        checkAuth("GET", path)
        return files[path]
    }

    override fun put(path: String, body: ByteArray) {
        checkAuth("PUT", path)
        puts += path to body
        files[path] = body
    }

    override fun exists(path: String): Boolean {
        checkAuth("HEAD", path)
        return true
    }

    override fun propfind(path: String): List<String> {
        propfinds += path
        checkAuth("PROPFIND", path)
        val prefix = path.trim('/').let { if (it.isEmpty()) "" else "$it/" }
        return dirs.filter { it.startsWith(prefix) && !it.removePrefix(prefix).contains('/') && it != prefix.trimEnd('/') }
            .map { "/$it/" }
    }

    override fun mkdirP(path: String) {
        checkAuth("MKCOL", path)
        if (failMkdir) throw WaystoneException.WebDav("MKCOL $path returned 403")
        mkdirs += path
        val segs = path.trim('/').split('/').filter { it.isNotEmpty() }
        for (i in 1..segs.size) dirs += segs.take(i).joinToString("/")
    }
}
