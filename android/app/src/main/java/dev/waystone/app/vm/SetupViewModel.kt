package dev.waystone.app.vm

import android.app.Application
import dev.waystone.app.log.Log
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.waystone.app.nav.Routes
import dev.waystone.data.config.withServer
import dev.waystone.data.sync.runCatchingCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import uniffi.waystone_mobile.redactUrl

data object SetupReady

class SetupViewModel(
    application: Application,
    private val settings: SettingsProvider,
    sessionCredStore: SessionCredStore,
    private val davFactory: DavFactory,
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
                val root = davFactory.create(serverUrl, username, password)
                engine.run(root, username, password.toCharArray())
            }
            val result = outcome.getOrElse { e ->
                Log.e(TAG, "setup failed", e)
                _uiState.value = UiState.Error(e.message ?: "Setup failed")
                return@launch
            }
            when (result) {
                SetupResult.Connected -> finish(serverUrl, username)
                is SetupResult.Failed -> {
                    Log.e(TAG, "setup failed: ${result.message}")
                    _uiState.value = UiState.Error(result.message)
                }
            }
        }
    }

    /** Login checked and creds stored: save the server, then the user step opens the session. */
    private suspend fun finish(serverUrl: String, username: String) {
        val existing = settings.load()
        val updated = existing.withServer(serverUrl, username)
        settings.save(updated)
        Log.i(TAG, "setup complete (user kept=${updated.userSlug != null}), navigating to the user step")
        _uiState.value = UiState.Ready(SetupReady)
        _navigateTo.value = Routes.USER
    }

    fun consumeNavigation() {
        _navigateTo.value = null
    }

    private companion object {
        const val TAG = "WS:SETUP"
    }
}
