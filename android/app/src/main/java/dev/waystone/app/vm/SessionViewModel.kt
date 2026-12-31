package dev.waystone.app.vm

import android.app.Application
import dev.waystone.app.log.Log
import androidx.lifecycle.AndroidViewModel
import dev.waystone.data.sync.SyncRepository
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.waystone_mobile.WebDav

sealed interface SessionState {
    data object NoSession : SessionState
    data object Ready : SessionState
}

class SessionViewModel(application: Application) : AndroidViewModel(application) {

    private val _sessionState = MutableStateFlow<SessionState>(SessionState.NoSession)
    val sessionState: StateFlow<SessionState> = _sessionState.asStateFlow()

    // Handles never enter state objects; only the enum does.
    private var dav: WebDav? = null
    private var sync: SyncRepository? = null

    fun currentDav(): WebDav? = dav

    fun syncRepo(): SyncRepository? = sync

    fun attach(newDav: WebDav, newSync: SyncRepository) {
        dav = newDav
        sync = newSync
        _sessionState.value = SessionState.Ready
        Log.i(TAG, "[session] attached, state=Ready")
    }

    fun clear() {
        dav = null
        sync = null
        _sessionState.value = SessionState.NoSession
        Log.i(TAG, "[session] cleared, state=NoSession")
    }

    private companion object {
        const val TAG = "WS:SESSION"
    }
}
