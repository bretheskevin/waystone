package dev.waystone.app.vm

import dev.waystone.data.config.Settings
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.waystone_mobile.WebDav

private const val DAV_PASSWORD = "dav-secret"

private class FakeSettingsProvider(private val settings: Settings) : SettingsProvider {
    override suspend fun load(): Settings = settings
    override suspend fun save(settings: Settings) {}
}

private fun davProviderOf(dav: WebDav?): DavProvider = object : DavProvider {
    override suspend fun current(): WebDav? = dav
}

private class RecordingDavFactory(private val dav: WebDav) : DavFactory {
    val created = mutableListOf<Triple<String, String, String>>()
    override suspend fun create(serverUrl: String, username: String, password: String): WebDav {
        created += Triple(serverUrl, username, password)
        return dav
    }
}

class UnlockEngineTest {

    private val settings = Settings(deviceId = "device-1", serverUrl = "https://dav.example", username = "alice")

    private fun engine(
        store: FakeSessionCredStore,
        dav: WebDav = FakeWebDav(),
        factory: DavFactory = RecordingDavFactory(dav),
        current: DavProvider = davProviderOf(dav),
    ) = UnlockEngine(
        settings = FakeSettingsProvider(settings),
        sessionCredStore = store,
        davProvider = current,
        davFactory = factory,
        log = {},
    )

    @Test
    fun autoSignInWithoutStoredCredsShowsPasswordForm() = runTest {
        val store = FakeSessionCredStore(creds = null)
        val engine = engine(store)

        val result = engine.attemptAutoUnlock()

        assertEquals(UnlockResult.Form(clearedStoredSession = false), result)
        assertTrue(engine.needsWebdavPassword.value)
        assertEquals(0, store.clearCount)
    }

    @Test
    fun autoSignInWithStoredCredsChecksTheServerAndOpensTheSession() = runTest {
        val store = FakeSessionCredStore(creds = "alice" to DAV_PASSWORD.toCharArray())
        val dav = FakeWebDav()
        val engine = engine(store, dav = dav)

        val result = engine.attemptAutoUnlock()

        assertTrue(result is UnlockResult.Unlocked)
        assertEquals(listOf("/"), dav.propfinds)
        assertTrue(dav.gets.none { it.contains("keys.json") })
        assertFalse(engine.needsWebdavPassword.value)
        assertEquals(0, store.clearCount)
    }

    @Test
    fun autoSignInRejectedByTheServerClearsStoredCreds() = runTest {
        val store = FakeSessionCredStore(creds = "alice" to DAV_PASSWORD.toCharArray())
        val engine = engine(store, dav = FakeWebDav(rejectAuth = true))

        val result = engine.attemptAutoUnlock()

        assertEquals(UnlockResult.Form(clearedStoredSession = true), result)
        assertTrue(engine.needsWebdavPassword.value)
        assertEquals(1, store.clearCount)
    }

    @Test
    fun submitWithPasswordSignsInAndPersistsCreds() = runTest {
        val store = FakeSessionCredStore()
        val factory = RecordingDavFactory(FakeWebDav())
        val engine = engine(store, factory = factory, current = davProviderOf(null))
        engine.attemptAutoUnlock()
        engine.updateWebdavPassword(DAV_PASSWORD)

        val result = engine.submit()

        assertTrue(result is UnlockResult.Unlocked)
        assertEquals(listOf(Triple("https://dav.example", "alice", DAV_PASSWORD)), factory.created)
        assertEquals(listOf("alice"), store.savedCreds.map { it.first })
        assertEquals(listOf(DAV_PASSWORD.toCharArray().toList()), store.savedCreds.map { it.second.toList() })
        assertTrue(engine.webdavPasswordRef().all { it == '\u0000' })
    }

    @Test
    fun submitWithWrongPasswordFailsWithoutPersistingCreds() = runTest {
        val store = FakeSessionCredStore()
        val engine = engine(store, dav = FakeWebDav(rejectAuth = true), current = davProviderOf(null))
        engine.attemptAutoUnlock()
        engine.updateWebdavPassword("wrong")

        val result = engine.submit()

        assertTrue(result is UnlockResult.Failed)
        assertTrue((result as UnlockResult.Failed).message.contains("401"))
        assertTrue(store.savedCreds.isEmpty())
        assertTrue(engine.webdavPasswordRef().all { it == '\u0000' })
    }

    @Test
    fun submitWithPasswordFormVisibleButEmptyRequiresPassword() = runTest {
        val engine = engine(FakeSessionCredStore(), current = davProviderOf(null))
        engine.attemptAutoUnlock()

        assertEquals(UnlockResult.Failed("WebDAV password is required"), engine.submit())
    }

    @Test
    fun submitWithoutStoredCredsOrPasswordReportsServerNotConfigured() = runTest {
        val engine = engine(FakeSessionCredStore(creds = null), current = davProviderOf(null))

        assertEquals(UnlockResult.Failed("Server is not configured"), engine.submit())
    }

    @Test
    fun updateWebdavPasswordZeroizesPreviousValue() = runTest {
        val engine = engine(FakeSessionCredStore())
        engine.updateWebdavPassword("first")
        val first = engine.webdavPasswordRef()

        engine.updateWebdavPassword("second")

        assertTrue(first.all { it == '\u0000' })
        assertEquals("second", engine.webdavPasswordRef().concatToString())
    }
}
