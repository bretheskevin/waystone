package dev.waystone.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.PasswordVisualTransformation
import dev.waystone.app.ui.theme.LocalWaystoneSpacing
import dev.waystone.app.ui.theme.LocalWaystoneTypography
import dev.waystone.app.vm.SetupPrefill
import dev.waystone.app.vm.SetupReady
import dev.waystone.app.vm.UiState

@Composable
fun SetupScreen(
    state: UiState<SetupReady>,
    prefill: SetupPrefill,
    onSubmit: (serverUrl: String, username: String, password: String) -> Unit,
    updates: @Composable () -> Unit,
) {
    var serverUrl by remember(prefill.serverUrl) { mutableStateOf(prefill.serverUrl) }
    var username by remember(prefill.username) { mutableStateOf(prefill.username) }
    var password by remember { mutableStateOf("") }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(LocalWaystoneSpacing.current.Lg),
        verticalArrangement = Arrangement.spacedBy(LocalWaystoneSpacing.current.Md),
    ) {
        Text("Set up Waystone", style = LocalWaystoneTypography.current.xxxl)
        (state as? UiState.Error)?.let { ErrorBanner(it.message) }

        OutlinedTextField(
            value = serverUrl,
            onValueChange = { serverUrl = it },
            label = { Text("Server URL") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
            enabled = state !is UiState.Loading,
        )
        OutlinedTextField(
            value = username,
            onValueChange = { username = it },
            label = { Text("Username (optional)") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
            enabled = state !is UiState.Loading,
        )
        OutlinedTextField(
            value = password,
            onValueChange = { password = it },
            label = { Text("WebDAV password (optional)") },
            singleLine = true,
            visualTransformation = PasswordVisualTransformation(),
            modifier = Modifier.fillMaxWidth(),
            enabled = state !is UiState.Loading,
        )
        Button(
            onClick = { onSubmit(serverUrl, username, password) },
            enabled = state !is UiState.Loading,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text(if (state is UiState.Loading) "Connecting…" else "Connect")
        }
        updates()
    }
}
