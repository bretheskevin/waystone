package dev.waystone.data.session

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FakeSessionStoreTest {

    @Test
    fun `creds round-trip and password is zeroized by saveCreds`() {
        val store = FakeSessionStore()
        val password = charArrayOf('s', 'e', 'c', 'r', 'e', 't')
        assertTrue(store.saveCreds("alice", password))

        // saveCreds zeroizes the caller's CharArray.
        assertTrue(password.all { it == '\u0000' })

        val (user, pass) = store.loadCreds()!!
        assertEquals("alice", user)
        assertEquals("secret", pass.concatToString())
    }

    @Test
    fun `loadCreds with no stored creds returns null`() {
        assertNull(FakeSessionStore().loadCreds())
    }

    @Test
    fun `loadCreds after clear returns null`() {
        val store = FakeSessionStore()
        store.saveCreds("bob", charArrayOf('x'))
        store.clear()
        assertNull(store.loadCreds())
    }

    @Test
    fun `corrupt blob yields null creds so caller asks for the password`() {
        val store = FakeSessionStore()
        store.saveCreds("carol", charArrayOf('y'))
        store.simulateCorruption = true
        assertNull(store.loadCreds())
    }
}
