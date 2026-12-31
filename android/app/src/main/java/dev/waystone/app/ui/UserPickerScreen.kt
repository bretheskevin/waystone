package dev.waystone.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import dev.waystone.app.ui.theme.LocalWaystoneSpacing
import dev.waystone.app.ui.theme.LocalWaystoneTypography
import dev.waystone.app.vm.UserPickerEngine
import dev.waystone.app.vm.UserPickerState
import uniffi.waystone_mobile.User

@Composable
fun UserPickerScreen(
    state: UserPickerState,
    onContinue: (selected: User?, newName: String) -> Unit,
    onRetry: () -> Unit,
) {
    var selectedSlug by remember(state.currentSlug) { mutableStateOf(state.currentSlug) }
    var newName by remember { mutableStateOf("") }
    val selected = state.users.firstOrNull { it.slug == selectedSlug }
    val enabled = !state.busy && !state.loading

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(LocalWaystoneSpacing.current.Lg),
        verticalArrangement = Arrangement.spacedBy(LocalWaystoneSpacing.current.Md),
    ) {
        Text("Who is playing?", style = LocalWaystoneTypography.current.xxxl)
        Text(
            "Each user has their own saves on the server.",
            style = LocalWaystoneTypography.current.sm,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        state.error?.let { ErrorBanner(it) }

        if (state.loading) {
            CircularProgressIndicator()
        } else {
            if (state.users.isEmpty()) {
                Text("No user on this server yet.", style = LocalWaystoneTypography.current.sm)
            }
            state.users.forEach { user ->
                val isSelected = user.slug == selectedSlug && newName.isBlank()
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .selectable(
                            selected = isSelected,
                            enabled = enabled,
                            role = Role.RadioButton,
                            onClick = {
                                selectedSlug = user.slug
                                newName = ""
                            },
                        ),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    RadioButton(selected = isSelected, onClick = null, enabled = enabled)
                    Text(user.name, style = LocalWaystoneTypography.current.base)
                }
            }
        }

        OutlinedTextField(
            value = newName,
            onValueChange = { newName = it },
            label = { Text("New user") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
            enabled = enabled,
        )
        Button(
            onClick = { onContinue(selected, newName) },
            enabled = enabled && UserPickerEngine.choiceOf(selected, newName) != null,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text(if (state.busy) "Opening…" else "Continue")
        }
        if (state.error != null && !state.busy) {
            OutlinedButton(onClick = onRetry, modifier = Modifier.fillMaxWidth()) { Text("Reload users") }
        }
    }
}
