// The battery half of the notifications choice: asking Android to leave
// Commune — and the UnifiedPush app that delivers to it — running while
// the phone sleeps.
//
// A phone that has been still for a while dozes: applications that are
// not exempt lose the network and have their wake locks ignored. A push
// that arrives then still reaches Commune, because the distributor hands
// it over, but Commune cannot fetch the message it names, and a
// distributor that is itself restricted does not receive the push in the
// first place. Both showed as "nothing arrived until I opened the app".
//
// The page is shown once, unasked, after a delivery method is chosen while
// something is still restricted; "Not now" is an answer and it does not
// come back by itself. `CommuneState.showPushBatteryPrompt()` brings it up
// again, and [PushBatteryRows] is the same content without the page
// around it, for a settings page to embed.
package io.github.steeb_k.commune.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.PushManager
import io.github.steeb_k.commune.R

/// The page: what is being asked and why, the rows, and the way out.
@Composable
fun PushBatteryPage(state: CommuneState) {
    BackHandler { state.dismissPushBatteryPrompt() }

    Column(
        modifier = Modifier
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
        Text("Keep notifications on time", style = MaterialTheme.typography.headlineSmall)
        Spacer(Modifier.height(8.dp))
        Text(
            "Android puts apps to sleep to save battery, and an app that is " +
                "asleep shows its notifications late — sometimes only when " +
                "you next open it. Letting these run in the background " +
                "fixes that.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.height(24.dp))

        val allAllowed = PushBatteryRows(state.pushMode)

        Spacer(Modifier.height(24.dp))
        OutlinedButton(onClick = { state.dismissPushBatteryPrompt() }) {
            Text(if (allAllowed) "Done" else "Not now")
        }
    }
}

/// One card for Commune and, with UnifiedPush, one for the app that
/// delivers to it. Says whether nothing is left restricted, as far as the
/// system tells.
@Composable
fun PushBatteryRows(pushMode: String): Boolean {
    val context = LocalContext.current
    // Coming back from either system page is the moment to look again.
    var looked by remember { mutableIntStateOf(0) }
    val launcher = rememberLauncherForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { looked++ }

    val communeAllowed = remember(looked) { PushManager.batteryExempt(context) }
    val distributor = remember(pushMode) {
        if (pushMode == PushManager.MODE_UNIFIEDPUSH) PushManager.distributor(context) else null
    }
    val distributorAllowed = remember(looked, distributor) {
        distributor == null || PushManager.batteryExempt(context, distributor)
    }

    Card(modifier = Modifier.fillMaxWidth()) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text("Commune", style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.height(4.dp))
            Text(
                if (communeAllowed) {
                    "Allowed to run in the background."
                } else if (pushMode == PushManager.MODE_UNIFIEDPUSH) {
                    "Battery use is restricted. While the phone sleeps, a " +
                        "notification may say only \"New message\", or wait " +
                        "until the phone wakes."
                } else {
                    "Battery use is restricted. While the phone sleeps, " +
                        "Commune cannot check for messages."
                },
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (!communeAllowed) {
                Spacer(Modifier.height(12.dp))
                Button(onClick = { launcher.launchSafely(requestExemption(context), batterySettings()) }) {
                    Text("Allow")
                }
            }
        }
    }

    if (distributor != null) {
        val name = remember(distributor) { appLabel(context, distributor) }
        Spacer(Modifier.height(16.dp))
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(16.dp)) {
                Text(name, style = MaterialTheme.typography.titleMedium)
                Spacer(Modifier.height(4.dp))
                Text(
                    if (distributorAllowed) {
                        "Delivers your notifications to Commune, and is " +
                            "allowed to run in the background."
                    } else {
                        "Delivers your notifications to Commune, so it has " +
                            "to stay awake too. Commune cannot change this " +
                            "for another app: open its settings, then " +
                            "Battery, and choose Unrestricted."
                    },
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (!distributorAllowed) {
                    Spacer(Modifier.height(12.dp))
                    OutlinedButton(
                        onClick = { launcher.launchSafely(appDetails(distributor), batterySettings()) },
                    ) {
                        Text("Open $name settings")
                    }
                }
            }
        }
    }

    return communeAllowed && distributorAllowed
}

/// The system's own yes-or-no dialog for this application.
private fun requestExemption(context: Context) = Intent(
    Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
    Uri.parse("package:${context.packageName}"),
)

/// The list of every application's battery setting, for a phone whose
/// maker removed the page asked for.
private fun batterySettings() = Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)

private fun appDetails(packageName: String) = Intent(
    Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
    Uri.parse("package:$packageName"),
)

private fun androidx.activity.result.ActivityResultLauncher<Intent>.launchSafely(
    intent: Intent,
    otherwise: Intent,
) {
    try {
        launch(intent)
    } catch (_: ActivityNotFoundException) {
        try {
            launch(otherwise)
        } catch (_: ActivityNotFoundException) {
        }
    }
}

private fun appLabel(context: Context, packageName: String): String = try {
    val manager = context.packageManager
    manager.getApplicationLabel(manager.getApplicationInfo(packageName, 0)).toString()
} catch (_: Exception) {
    packageName
}
