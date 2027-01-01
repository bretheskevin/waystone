package dev.waystone.app.vm

import dev.waystone.data.config.Settings
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.waystone_mobile.WebDav

private const val DAV_PASSWORD = "dav-secret"

class UnlockEngineTest {

    private val withUser = Settings(
        deviceId = "device-1",
        serverUrl = "https://dav.example",
        username = "alice",
        userSlug = "alice",
        userName = "Alice",
    )

    private fun engine(
        store: FakeSessionCredStore,
        settings: Settings = withUser,
        root: WebDav = FakeWebDav(),
        userDav: WebDav = FakeWebDav(),
        factory: DavFactory = RecordingDavFactory(root, userDav),
        storedCreds: Boolean = true,
    ): UnlockEngine {
        val provider = FakeSettingsProvider(settings)
        return UnlockEngine(
            settings = provider,
            sessionCredStore = store,
            davProvider = if (storedCreds) FakeDavProvider(provider, root) { userDav } else FakeDavProvider(null, null),
            davFactory = factory,
            log = {},
        )
    }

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
    fun autoSignInChecksTheLoginOnTheRootAndOpensTheUserSession() = runTest {
        val store = FakeSessionCredStore(creds = "alice" to DAV_PASSWORD.toCharArray())
        val root = FakeWebDav()
        val userDav = FakeWebDav()
        val engine = engine(store, root = root, userDav = userDav)

        val result = engine.attemptAutoUnlock()

        assertTrue(result is UnlockResult.Unlocked)
        assertSame(userDav, (result as UnlockResult.Unlocked).dav)
        assertEquals(listOf("/"), root.propfinds)
        assertTrue(userDav.propfinds.isEmpty())
        assertFalse(engine.needsWebdavPassword.value)
        assertEquals(0, store.clearCount)
    }

    @Test
    fun autoSignInEnsuresTheUserSpaceOnTheRoot() = runTest {
        val store = FakeSessionCredStore(creds = "alice" to DAV_PASSWORD.toCharArray())
        val root = FakeWebDav()
        val engine = engine(store, root = root)

        engine.attemptAutoUnlock()

        assertEquals(listOf("users/alice"), root.mkdirs)
    }

    @Test
    fun autoSignInStillOpensTheSessionWhenEnsuringTheSpaceFails() = runTest {
        val store = FakeSessionCredStore(creds = "alice" to DAV_PASSWORD.toCharArray())
        val engine = engine(store, root = FakeWebDav(failMkdir = true))

        val result = engine.attemptAutoUnlock()

        assertTrue(result is UnlockResult.Unlocked)
        assertEquals(0, store.clearCount)
    }

    @Test
    fun autoSignInWithoutAUserGoesToTheUserStep() = runTest {
        val store = FakeSessionCredStore(creds = "alice" to DAV_PASSWORD.toCharArray())
        val root = FakeWebDav()
        val engine = engine(store, settings = withUser.copy(userSlug = null, userName = null), root = root)

        val result = engine.attemptAutoUnlock()

        assertEquals(UnlockResult.NeedsUser, result)
        assertEquals(listOf("/"), root.propfinds)
        assertTrue(root.mkdirs.isEmpty())
        assertEquals(0, store.clearCount)
    }

    @Test
    fun autoSignInRejectedByTheServerClearsStoredCreds() = runTest {
        val store = FakeSessionCredStore(creds = "alice" to DAV_PASSWORD.toCharArray())
        val engine = engine(store, root = FakeWebDav(rejectAuth = true))

        val result = engine.attemptAutoUnlock()

        assertEquals(UnlockResult.Form(clearedStoredSession = true), result)
        assertTrue(engine.needsWebdavPassword.value)
        assertEquals(1, store.clearCount)
    }

    @Test
    fun submitWithPasswordChecksTheRootAndSyncsInTheUserSpace() = runTest {
        val store = FakeSessionCredStore()
        val root = FakeWebDav()
        val userDav = FakeWebDav()
        val factory = RecordingDavFactory(root, userDav)
        val engine = engine(store, root = root, userDav = userDav, factory = factory, storedCreds = false)
        engine.attemptAutoUnlock()
        engine.updateWebdavPassword(DAV_PASSWORD)

        val result = engine.submit()

        assertTrue(result is UnlockResult.Unlocked)
        assertSame(userDav, (result as UnlockResult.Unlocked).dav)
        assertEquals(
            listOf(
                CreatedDav("https://dav.example", "alice", DAV_PASSWORD, null),
                CreatedDav("https://dav.example", "alice", DAV_PASSWORD, "alice"),
            ),
            factory.created,
        )
        assertEquals(listOf("/"), root.propfinds)
        assertEquals(listOf("users/alice"), root.mkdirs)
        assertEquals(listOf("alice"), store.savedCreds.map { it.first })
        assertEquals(listOf(DAV_PASSWORD.toCharArray().toList()), store.savedCreds.map { it.second.toList() })
        assertTrue(engine.webdavPasswordRef().all { it == '\u0000' })
    }

    @Test
    fun submitWithoutAUserGoesToTheUserStep() = runTest {
        val store = FakeSessionCredStore()
        val factory = RecordingDavFactory(FakeWebDav())
        val engine = engine(
            store,
            settings = withUser.copy(userSlug = null, userName = null),
            factory = factory,
            storedCreds = false,
        )
        engine.attemptAutoUnlock()
        engine.updateWebdavPassword(DAV_PASSWORD)

        assertEquals(UnlockResult.NeedsUser, engine.submit())
        assertEquals(listOf<String?>(null), factory.created.map { it.userSlug })
        assertEquals(listOf("alice"), store.savedCreds.map { it.first })
    }

    @Test
    fun submitWithWrongPasswordFailsWithoutPersistingCreds() = runTest {
        val store = FakeSessionCredStore()
        val engine = engine(store, root = FakeWebDav(rejectAuth = true), storedCreds = false)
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
        val engine = engine(FakeSessionCredStore(), storedCreds = false)
        engine.attemptAutoUnlock()

        assertEquals(UnlockResult.Failed("WebDAV password is required"), engine.submit())
    }

    @Test
    fun submitWithoutStoredCredsOrPasswordReportsServerNotConfigured() = runTest {
        val engine = engine(FakeSessionCredStore(creds = null), storedCreds = false)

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
