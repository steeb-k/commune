// The first-run notifications choice: instant push through ntfy
// (UnifiedPush) when a distributor is installed, the built-in
// background sync otherwise. Reachable again from Settings ▸ Notifications ▸
// Delivery, where it is an ordinary page: `onBack` gives it a top bar, and
// leaving it changes nothing.
//
// Once a method is chosen the battery question (PushBattery.kt) follows,
// shown once; MainActivity draws it.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.PushManager
import io.github.steeb_k.commune.R

@Composable
fun PushOnboardingScreen(state: CommuneState, onBack: (() -> Unit)? = null) {
    // From Settings, a choice that took effect is the end of the visit.
    // UnifiedPush answers a moment after "Connect", so this watches the
    // mode rather than the button.
    val modeOnEntry = remember { state.pushMode }
    LaunchedEffect(state.pushMode) {
        if (onBack != null && state.pushMode != modeOnEntry) onBack()
    }

    Column(modifier = Modifier.fillMaxSize()) {
        if (onBack != null) SettingsTopBar("Notification Delivery", onBack)
        PushOnboardingContent(state, firstRun = onBack == null, modifier = Modifier.weight(1f))
    }
}

@Composable
private fun PushOnboardingContent(state: CommuneState, firstRun: Boolean, modifier: Modifier) {
    val context = LocalContext.current
    val hasDistributor = PushManager.distributors(context).isNotEmpty()
    // What is in use now, when the page was opened from Settings.
    val current = if (firstRun) null else state.pushMode

    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Spacer(Modifier.height(32.dp))
        Icon(
            painterResource(R.drawable.ic_app_symbolic),
            contentDescription = null,
            tint = MaterialTheme.colorScheme.primary,
            modifier = Modifier.size(64.dp),
        )
        Spacer(Modifier.height(16.dp))
        Text("Notifications", style = MaterialTheme.typography.headlineSmall)
        Spacer(Modifier.height(8.dp))
        Text(
            "Choose how Commune should let you know about new messages.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.height(24.dp))

        Card(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(16.dp)) {
                Text("Instant push (recommended)", style = MaterialTheme.typography.titleMedium)
                Spacer(Modifier.height(4.dp))
                Text(
                    if (hasDistributor) {
                        "Messages arrive the moment they are sent, delivered " +
                            "through your UnifiedPush app, and Commune does not " +
                            "have to stay running."
                    } else {
                        "Requires a UnifiedPush app. Install ntfy — free, from " +
                            "the Play Store or F-Droid — then come back here " +
                            "through Settings."
                    },
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.height(12.dp))
                Button(
                    enabled = hasDistributor && !state.pushBusy &&
                        current != PushManager.MODE_UNIFIEDPUSH,
                    onClick = {
                        state.ensureNotificationPermission?.invoke()
                        state.connectUnifiedPush()
                    },
                ) {
                    Text(
                        when {
                            state.pushBusy -> "Connecting…"
                            current == PushManager.MODE_UNIFIEDPUSH -> "In Use"
                            else -> "Connect"
                        }
                    )
                }
            }
        }

        Spacer(Modifier.height(16.dp))

        Card(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(16.dp)) {
                Text("Background sync", style = MaterialTheme.typography.titleMedium)
                Spacer(Modifier.height(4.dp))
                Text(
                    "Commune keeps itself running and checks for messages. " +
                        "No extra app needed; uses more battery.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.height(12.dp))
                OutlinedButton(
                    enabled = !state.pushBusy && current != PushManager.MODE_SYNC,
                    onClick = {
                        state.ensureNotificationPermission?.invoke()
                        state.useBackgroundSync()
                    },
                ) {
                    Text(if (current == PushManager.MODE_SYNC) "In Use" else "Use background sync")
                }
            }
        }

        state.pushError?.let { error ->
            Spacer(Modifier.height(16.dp))
            Text(
                error,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.error,
            )
        }

        if (firstRun) {
            Spacer(Modifier.height(16.dp))
            // Nothing is lost by waiting: with no choice made the
            // background sync is what runs.
            TextButton(
                enabled = !state.pushBusy,
                onClick = { state.deferPushOnboarding() },
            ) {
                Text("Decide Later")
            }
            Text(
                "Background sync is used until you choose, in Settings.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
