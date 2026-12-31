package dev.waystone.app.vm

import android.app.Application
import dev.waystone.app.log.Log
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.waystone.data.sync.SyncRepository
import dev.waystone.data.sync.runCatchingCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import uniffi.waystone_mobile.WebDav
import uniffi.waystone_mobile.redactUrl

data object SetupReady

class SetupViewModel(
    application: Application,
    private val settings: SettingsProvider,
    sessionCredStore: SessionCredStore,
    private val davFactory: DavFactory,
    private val session: SessionViewModel,
) : AndroidViewModel(application) {

    private val engine = SetupEngine(sessionCredStore)

    private val _uiState = MutableStateFlow<UiState<SetupReady>>(UiState.Ready(SetupReady))
    val uiState: StateFlow<UiState<SetupReady>> = _uiState.asStateFlow()

    private val _navigateTo = MutableStateFlow<String?>(null)
    val navigateTo: StateFlow<String?> = _navigateTo.asStateFlow()

    private val _prefill = MutableStateFlow(SetupPrefill.EMPTY)
    val prefill: StateFlow<SetupPrefill> = _prefill.asStateFlow()

    init {
        viewModelScope.launch {
            runCatchingCancellable { SetupPrefill.of(settings.load()) }
                .onSuccess {
                    Log.i(TAG, "prefill: server=${redactUrl(it.serverUrl)} username=${if (it.username.isEmpty()) "none" else "set"}")
                    _prefill.value = it
                }
                .onFailure { e -> Log.e(TAG, "prefill load failed, starting empty", e) }
        }
    }

    fun submit(
        serverUrl: String,
        username: String,
        password: String,
    ) {
        SetupValidator.validateForm(serverUrl)?.let {
            _uiState.value = UiState.Error(it)
            return
        }
        viewModelScope.launch {
            _uiState.value = UiState.Loading
            Log.i(TAG, "setup start: server=${redactUrl(serverUrl)}")
            val outcome = runCatchingCancellable {
                val dav = davFactory.create(serverUrl, username, password)
                dav to engine.run(dav, username, password.toCharArray())
            }
            val (dav, result) = outcome.getOrElse { e ->
                Log.e(TAG, "setup failed", e)
                _uiState.value = UiState.Error(e.message ?: "Setup failed")
                return@launch
            }
            when (result) {
                SetupResult.Connected -> finish(serverUrl, username, dav)
                is SetupResult.Failed -> {
                    Log.e(TAG, "setup failed: ${result.message}")
                    _uiState.value = UiState.Error(result.message)
                }
            }
        }
    }

    private suspend fun finish(serverUrl: String, username: String, dav: WebDav) {
        val existing = settings.load()
        settings.save(existing.copy(serverUrl = serverUrl.trim(), username = username))
        session.attach(dav, SyncRepository(dav, existing.deviceId))
        Log.i(TAG, "setup complete, navigating to dashboard")
        _uiState.value = UiState.Ready(SetupReady)
        _navigateTo.value = "dashboard"
    }

    fun consumeNavigation() {
        _navigateTo.value = null
    }

    private companion object {
        const val TAG = "WS:SETUP"
    }
}
