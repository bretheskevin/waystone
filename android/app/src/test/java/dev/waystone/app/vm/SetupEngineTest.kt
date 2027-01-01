package dev.waystone.app.vm

import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SetupEngineTest {

    private fun engine(store: FakeSessionCredStore) = SetupEngine(store, log = {})

    @Test
    fun connectChecksTheLoginAndSavesCredsWithoutWritingKeysJson() = runTest {
        val store = FakeSessionCredStore()
        val dav = FakeWebDav()

        val result = engine(store).run(dav, "alice", "pw".toCharArray())

        assertEquals(SetupResult.Connected, result)
        assertEquals(listOf("/"), dav.propfinds)
        assertTrue(dav.puts.isEmpty())
        assertTrue(dav.gets.none { it.contains("keys.json") })
        assertEquals(listOf("alice"), store.savedCreds.map { it.first })
        assertEquals(listOf("pw".toList()), store.savedCreds.map { it.second.toList() })
    }

    @Test
    fun connectDropsAPreviousStoredLogin() = runTest {
        val store = FakeSessionCredStore(creds = "old" to "x".toCharArray())

        engine(store).run(FakeWebDav(), "alice", "pw".toCharArray())

        assertEquals(1, store.clearCount)
        assertEquals(listOf("alice"), store.savedCreds.map { it.first })
    }

    @Test
    fun rejectedLoginFailsAndSavesNothing() = runTest {
        val store = FakeSessionCredStore()

        val result = engine(store).run(FakeWebDav(rejectAuth = true), "alice", "bad".toCharArray())

        assertTrue(result is SetupResult.Failed)
        assertTrue((result as SetupResult.Failed).message.contains("401"))
        assertTrue(store.savedCreds.isEmpty())
        assertEquals(0, store.clearCount)
    }
}
