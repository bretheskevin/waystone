package dev.waystone.app.nav

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import androidx.navigation.NavHostController
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import dev.waystone.app.BuildConfig
import dev.waystone.app.ServiceLocator
import androidx.compose.runtime.rememberCoroutineScope
import dev.waystone.app.log.Log
import dev.waystone.app.ui.NoInternetScreen
import dev.waystone.data.net.NoInternetReason
import dev.waystone.data.sync.runCatchingCancellable
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import dev.waystone.app.ui.ConflictsScreen
import dev.waystone.app.ui.DashboardScreen
import dev.waystone.app.ui.HistoryScreen
import dev.waystone.app.ui.SetupScreen
import dev.waystone.app.ui.SettingsScreen
import dev.waystone.app.ui.SnapshotsScreen
import dev.waystone.app.ui.UnlockScreen
import dev.waystone.app.ui.UpdateSection
import dev.waystone.app.ui.UserPickerScreen
import dev.waystone.app.vm.ConflictsViewModel
import dev.waystone.app.vm.DashboardViewModel
import dev.waystone.app.vm.HistoryViewModel
import dev.waystone.app.vm.SessionViewModel
import dev.waystone.app.vm.SettingsViewModel
import dev.waystone.app.vm.SetupViewModel
import dev.waystone.app.vm.SnapshotsViewModel
import dev.waystone.app.vm.UnlockViewModel
import dev.waystone.app.vm.UpdateViewModel
import dev.waystone.app.vm.UserPickerViewModel

@Composable
fun WaystoneNavHost(startDestination: String = Routes.SETUP) {
    val navController = rememberNavController()
    val activity = LocalContext.current as ComponentActivity
    val session: SessionViewModel = viewModel(viewModelStoreOwner = activity)
    val updates: UpdateViewModel = viewModel(
        viewModelStoreOwner = activity,
        factory = viewModelFactory { initializer { UpdateViewModel(activity.application, BuildConfig.VERSION_NAME) } },
    )
    val updateSection: @Composable () -> Unit = { UpdateSection(updates) }

    NavHost(navController = navController, startDestination = startDestination) {
        composable(Routes.NO_INTERNET) {
            val scope = rememberCoroutineScope()
            NoInternetScreen(
                reason = NoInternetReason.NoNetwork,
                onRetry = {
                    val online = ServiceLocator.networkMonitor.isOnline()
                    Log.i("WS:APP", "no-internet retry: online=$online")
                    if (online) {
                        scope.launch {
                            if (navController.previousBackStackEntry != null) {
                                navController.popBackStack()
                            } else {
                                val url = runCatchingCancellable { ServiceLocator.settingsStore.load().serverUrl }.getOrNull()
                                navController.navigate(StartDestinationResolver.resolve(url, true)) {
                                    popUpTo(Routes.NO_INTERNET) { inclusive = true }
                                }
                            }
                        }
                    }
                    online
                },
                onExit = { activity.finish() },
            )
        }

        composable(Routes.SETUP) {
            val vm: SetupViewModel = viewModel(
                factory = viewModelFactory { initializer {
                    SetupViewModel(
                        activity.application,
                        ServiceLocator.settingsProvider,
                        ServiceLocator.sessionCredStore,
                        ServiceLocator.davFactory,
                    )
                    }
                },
            )
            val state by vm.uiState.collectAsState()
            val prefill by vm.prefill.collectAsState()
            NavEventEffect(vm.navigateTo, navController, vm::consumeNavigation)
            SetupScreen(
                state = state,
                prefill = prefill,
                onSubmit = vm::submit,
                updates = updateSection,
            )
        }

        composable(Routes.USER) {
            val vm: UserPickerViewModel = viewModel(
                factory = viewModelFactory { initializer {
                    UserPickerViewModel(
                        activity.application,
                        ServiceLocator.settingsProvider,
                        ServiceLocator.davProvider,
                        session,
                    )
                    }
                },
            )
            val state by vm.state.collectAsState()
            NavEventEffect(vm.navigateTo, navController, vm::consumeNavigation)
            UserPickerScreen(state = state, onContinue = vm::choose, onRetry = vm::load)
        }

        composable(Routes.UNLOCK) {
            val vm: UnlockViewModel = viewModel(
                factory = viewModelFactory { initializer {
                    UnlockViewModel(
                        activity.application,
                        ServiceLocator.settingsProvider,
                        ServiceLocator.sessionCredStore,
                        ServiceLocator.davProvider,
                        ServiceLocator.davFactory,
                        session,
                    )
                    }
                },
            )
            val state by vm.uiState.collectAsState()
            val needsWebdav by vm.needsWebdavPassword.collectAsState()
            NavEventEffect(vm.navigateTo, navController, vm::consumeNavigation)
            UnlockScreen(
                state = state,
                needsWebdavPassword = needsWebdav,
                onWebdavPasswordChange = vm::updateWebdavPassword,
                onSubmit = vm::submit,
                onForgetServer = vm::forgetServer,
                updates = updateSection,
            )
        }

        composable(Routes.DASHBOARD) {
            val vm: DashboardViewModel = viewModel(
                factory = viewModelFactory { initializer {
                    DashboardViewModel(
                        activity.application,
                        session,
                        ServiceLocator.settingsProvider,
                        ServiceLocator.saveSourceProvider,
                        ServiceLocator.snapshotStoreProvider,
                        ServiceLocator.networkMonitor,
                    )
                    }
                },
            )
            val state by vm.uiState.collectAsState()
            NavEventEffect(vm.navigateTo, navController, vm::consumeNavigation)
            LaunchedEffect(Unit) { vm.refreshIfSkippedOffline() }
            val syncRun by vm.syncRun.collectAsState()
            DashboardScreen(
                state = state,
                onRefresh = vm::refresh,
                onSyncAll = vm::syncAll,
                onSyncSource = vm::syncSource,
                onPush = vm::push,
                onPull = vm::pull,
                onOpenHistory = { navController.navigate(Routes.history(it)) },
                onOpenSnapshots = { navController.navigate(Routes.snapshots(it)) },
                onAddSource = vm::addSource,
                onOpenConflicts = { navController.navigate(Routes.CONFLICTS) },
                onOpenSettings = { navController.navigate(Routes.SETTINGS) },
                syncRun = syncRun,
                onCancelSync = vm::cancelSync,
                onCloseSync = vm::dismissSync,
                loadArt = vm::artFor,
            )
        }

        composable(Routes.CONFLICTS) {
            val vm: ConflictsViewModel = viewModel(
                factory = viewModelFactory { initializer {
                    ConflictsViewModel(
                        activity.application,
                        session,
                        ServiceLocator.settingsProvider,
                        ServiceLocator.saveSourceProvider,
                        ServiceLocator.snapshotStoreProvider,
                    )
                    }
                },
            )
            val state by vm.state.collectAsState()
            NavEventEffect(vm.navigateTo, navController, vm::consumeNavigation)
            ConflictsScreen(
                state = state,
                onKeepLocal = vm::keepLocal,
                onKeepRemote = vm::keepRemote,
            )
        }

        composable(
            Routes.HISTORY,
            arguments = listOf(navArgument("groupKey") { type = NavType.StringType }),
        ) { entry ->
            val groupKey = entry.arguments?.getString("groupKey").orEmpty()
            val vm: HistoryViewModel = viewModel(
                factory = viewModelFactory { initializer {
                    HistoryViewModel(
                        activity.application,
                        session,
                        ServiceLocator.settingsProvider,
                        ServiceLocator.saveSourceProvider,
                        ServiceLocator.snapshotStoreProvider,
                        groupKey,
                    )
                    }
                },
            )
            val state by vm.uiState.collectAsState()
            HistoryScreen(state = state, onRestore = vm::restore)
        }

        composable(
            Routes.SNAPSHOTS,
            arguments = listOf(navArgument("groupKey") { type = NavType.StringType }),
        ) { entry ->
            val groupKey = entry.arguments?.getString("groupKey").orEmpty()
            val vm: SnapshotsViewModel = viewModel(
                factory = viewModelFactory { initializer {
                    SnapshotsViewModel(
                        activity.application,
                        session,
                        ServiceLocator.settingsProvider,
                        ServiceLocator.saveSourceProvider,
                        ServiceLocator.snapshotStoreProvider,
                        groupKey,
                    )
                    }
                },
            )
            val state by vm.uiState.collectAsState()
            SnapshotsScreen(state = state, onRestore = vm::restore)
        }

        composable(Routes.SETTINGS) {
            val vm: SettingsViewModel = viewModel(
                factory = viewModelFactory { initializer {
                    SettingsViewModel(
                        activity.application,
                        ServiceLocator.settingsProvider,
                        ServiceLocator.sessionCredStore,
                        session,
                        BuildConfig.VERSION_NAME,
                    )
                    }
                },
            )
            val state by vm.uiState.collectAsState()
            NavEventEffect(vm.navigateTo, navController, vm::consumeNavigation)
            val logsStatus by vm.logsStatus.collectAsState()
            val shareIntent by vm.shareLogsIntent.collectAsState()
            val context = LocalContext.current
            LaunchedEffect(shareIntent) {
                shareIntent?.let {
                    context.startActivity(it)
                    vm.consumeShareLogs()
                }
            }
            SettingsScreen(
                state = state,
                onChangeServer = vm::changeServer,
                onChangeUser = vm::changeUser,
                onPolicyChange = vm::setConflictPolicy,
                onSafetyBackupChange = vm::setSafetyBackup,
                onLogout = vm::logout,
                updates = updateSection,
                logsStatus = logsStatus,
                onShareLogs = vm::shareLogs,
            )
        }
    }
}

/** Collects [events] so a nav event fires even when nothing else on the screen recomposes. */
@Composable
private fun NavEventEffect(events: StateFlow<String?>, navController: NavHostController, onConsumed: () -> Unit) {
    val route by events.collectAsState()
    NavEventEffect(route?.let { NavEvent(it) }, navController, onConsumed)
}

@JvmName("NavEventEffectWithOptions")
@Composable
private fun NavEventEffect(events: StateFlow<NavEvent?>, navController: NavHostController, onConsumed: () -> Unit) {
    val event by events.collectAsState()
    NavEventEffect(event, navController, onConsumed)
}

@Composable
private fun NavEventEffect(event: NavEvent?, navController: NavHostController, onConsumed: () -> Unit) {
    LaunchedEffect(event) {
        event?.let {
            Log.i("WS:APP", "navigate -> ${it.route} (clearBackStack=${it.clearBackStack})")
            navController.navigate(it.route) {
                if (it.clearBackStack) popUpTo(navController.graph.id) { inclusive = true }
            }
            onConsumed()
        }
    }
}
