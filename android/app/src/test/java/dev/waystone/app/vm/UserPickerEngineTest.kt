package dev.waystone.app.vm

import dev.waystone.data.config.Settings
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import uniffi.waystone_mobile.User
import uniffi.waystone_mobile.WaystoneException
import uniffi.waystone_mobile.WebDav

class UserPickerEngineTest {

    private val base = Settings(deviceId = "device-1", serverUrl = "https://dav.example", username = "alice")

    private class Rig(settings: Settings) {
        val settings = FakeSettingsProvider(settings)
        val root = FakeWebDav()
        val userDavs = mutableMapOf<String, FakeWebDav>()
        val davs = FakeDavProvider(this.settings, root) { slug -> userDavs.getOrPut(slug) { FakeWebDav() } }
        val engine = UserPickerEngine(this.settings, davs, log = {})
    }

    private fun seedUser(root: FakeWebDav, slug: String, name: String) {
        root.dirs += listOf("users", "users/$slug")
        root.files["users/$slug/user.json"] = """{"name":"$name"}""".toByteArray()
    }

    @Test
    fun listsTheUsersOfTheServerRoot() = runTest {
        val rig = Rig(base)
        seedUser(rig.root, "bob", "Bob")
        seedUser(rig.root, "alice", "Alice")

        val users = rig.engine.list()

        assertEquals(listOf(User("alice", "Alice"), User("bob", "Bob")), users)
    }

    @Test
    fun pickingAnExistingUserSavesItAndOpensItsSession() = runTest {
        val rig = Rig(base)
        seedUser(rig.root, "bob", "Bob")

        val picked = rig.engine.choose(UserChoice.Existing(User("bob", "Bob")))

        assertEquals(User("bob", "Bob"), picked.user)
        assertEquals("bob", rig.settings.settings.userSlug)
        assertEquals("Bob", rig.settings.settings.userName)
        assertTrue(rig.root.mkdirs.contains("users/bob"))
        assertSame(rig.userDavs["bob"], picked.dav)
        assertSame(picked.dav, picked.sync.dav)
    }

    @Test
    fun typingANewNameCreatesTheUser() = runTest {
        val rig = Rig(base)

        val picked = rig.engine.choose(UserChoice.New("  Carol "))

        assertEquals(User("Carol", "Carol"), picked.user)
        assertEquals("""{"name":"Carol"}""", rig.root.files["users/Carol/user.json"]?.decodeToString())
        assertEquals("Carol", rig.settings.settings.userSlug)
        assertSame(rig.userDavs["Carol"], picked.dav)
    }

    @Test
    fun typingTheNameOfAnExistingUserJoinsIt() = runTest {
        val rig = Rig(base)
        seedUser(rig.root, "bob", "Bob")

        val picked = rig.engine.choose(UserChoice.New("bob"))

        assertEquals(User("bob", "Bob"), picked.user)
        assertEquals(emptyList<String>(), rig.root.puts.map { it.first })
    }

    @Test
    fun aBlankNameIsRejectedAndNothingIsSaved() = runTest {
        val rig = Rig(base)

        try {
            rig.engine.choose(UserChoice.New("   "))
            fail("a blank name must be rejected")
        } catch (e: WaystoneException.Invalid) {
            assertEquals("user name must not be empty", e.msg)
        }
        assertTrue(rig.settings.saved.isEmpty())
        assertTrue(rig.root.puts.isEmpty())
    }

    @Test
    fun changingTheUserRebuildsTheSessionOnTheNewUserDav() = runTest {
        val rig = Rig(base.copy(userSlug = "alice", userName = "Alice"))
        seedUser(rig.root, "alice", "Alice")
        seedUser(rig.root, "bob", "Bob")

        val picked = rig.engine.choose(UserChoice.Existing(User("bob", "Bob")))

        assertEquals(listOf("bob"), rig.davs.currentSlugs)
        assertSame(rig.userDavs["bob"], picked.dav)
        assertEquals("bob", rig.settings.settings.userSlug)
        assertEquals(base.serverUrl, rig.settings.settings.serverUrl)
    }

    @Test
    fun withoutStoredLoginTheChoiceFails() = runTest {
        val settings = FakeSettingsProvider(base)
        val engine = UserPickerEngine(settings, FakeDavProvider(null, null), log = {})

        try {
            engine.list()
            fail("no root dav must fail")
        } catch (e: IllegalStateException) {
            assertEquals(UserPickerEngine.NO_LOGIN, e.message)
        }
    }

    @Test
    fun choiceOfPrefersATypedNameThenThePickedUser() {
        val bob = User("bob", "Bob")
        assertEquals(UserChoice.New("Carol"), UserPickerEngine.choiceOf(bob, "Carol"))
        assertEquals(UserChoice.Existing(bob), UserPickerEngine.choiceOf(bob, "  "))
        assertNull(UserPickerEngine.choiceOf(null, "  "))
    }
}
