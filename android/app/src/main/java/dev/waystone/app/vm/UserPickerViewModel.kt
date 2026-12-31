package dev.waystone.app.vm

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.waystone.app.log.Log
import dev.waystone.app.nav.NavEvent
import dev.waystone.app.nav.Routes
import dev.waystone.data.sync.runCatchingCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import uniffi.waystone_mobile.User

/** The picker: the server's users, the one this device uses (null = none yet), busy while choosing, an inline error. */
data class UserPickerState(
    val users: List<User> = emptyList(),
    val currentSlug: String? = null,
    val loading: Boolean = true,
    val busy: Boolean = false,
    val error: String? = null,
)

class UserPickerViewModel(
    application: Application,
    private val settings: SettingsProvider,
    davProvider: DavProvider,
    private val session: SessionViewModel,
) : AndroidViewModel(application) {

    private val engine = UserPickerEngine(settings, davProvider)

    private val _state = MutableStateFlow(UserPickerState())
    val state: StateFlow<UserPickerState> = _state.asStateFlow()

    private val _navigateTo = MutableStateFlow<NavEvent?>(null)
    val navigateTo: StateFlow<NavEvent?> = _navigateTo.asStateFlow()

    init {
        load()
    }

    fun load() {
        viewModelScope.launch {
            _state.value = _state.value.copy(loading = true, error = null)
            runCatchingCancellable {
                val current = settings.load().userSlug
                current to engine.list()
            }.onSuccess { (current, users) ->
                Log.i(TAG, "[user] picker ready: ${users.size} user(s), current=${current ?: "none"}")
                _state.value = _state.value.copy(users = users, currentSlug = current, loading = false)
            }.onFailure { e ->
                Log.e(TAG, "[user] picker load failed", e)
                _state.value = _state.value.copy(loading = false, error = e.message ?: "Could not list the users")
            }
        }
    }

    fun choose(selected: User?, newName: String) {
        val choice = UserPickerEngine.choiceOf(selected, newName) ?: run {
            Log.w(TAG, "[user] continue without a user picked or a name typed; ignoring")
            return
        }
        viewModelScope.launch {
            _state.value = _state.value.copy(busy = true, error = null)
            runCatchingCancellable { engine.choose(choice) }
                .onSuccess { picked ->
                    session.attach(picked.dav, picked.sync)
                    Log.i(TAG, "[user] now syncing as ${picked.user.slug} (${picked.user.name}); session rebuilt, to dashboard")
                    _state.value = _state.value.copy(busy = false, currentSlug = picked.user.slug)
                    _navigateTo.value = NavEvent(Routes.DASHBOARD, clearBackStack = true)
                }
                .onFailure { e ->
                    Log.e(TAG, "[user] choosing a user failed", e)
                    _state.value = _state.value.copy(busy = false, error = e.message ?: "Could not use this user")
                }
        }
    }

    fun consumeNavigation() {
        _navigateTo.value = null
    }

    private companion object {
        const val TAG = "WS:USER"
    }
}
