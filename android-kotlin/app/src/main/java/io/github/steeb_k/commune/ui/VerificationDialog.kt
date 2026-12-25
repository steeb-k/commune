// The device-verification dialog: the request, the emoji row to compare,
// and the confirmation — the GTK identity-verification flow's SAS core,
// one dialog at a time.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import io.github.steeb_k.commune.CommuneState

@Composable
fun VerificationDialog(state: CommuneState) {
    val flowId = state.verificationFlowId ?: return

    when {
        state.verificationDone -> AlertDialog(
            onDismissRequest = { state.dismissVerification() },
            title = { Text("Verified") },
            text = { Text("This session is now verified.") },
            confirmButton = {
                TextButton(onClick = { state.dismissVerification() }) { Text("Done") }
            },
        )

        state.verificationEmojis.isNotEmpty() -> AlertDialog(
            onDismissRequest = {},
            title = { Text("Compare Emoji") },
            text = {
                Column {
                    Text(
                        "Confirm that both sessions show the same emoji, " +
                            "in the same order.",
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceEvenly,
                    ) {
                        for (emoji in state.verificationEmojis.take(4)) {
                            EmojiCell(emoji.symbol, emoji.description)
                        }
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceEvenly,
                    ) {
                        for (emoji in state.verificationEmojis.drop(4)) {
                            EmojiCell(emoji.symbol, emoji.description)
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { state.confirmVerification() }) { Text("They Match") }
            },
            dismissButton = {
                TextButton(onClick = { state.cancelVerification() }) { Text("No Match") }
            },
        )

        state.verificationScanned -> AlertDialog(
            onDismissRequest = {},
            title = { Text("Almost Done") },
            text = {
                Text("The code was scanned. Confirm it on the other session to finish.")
            },
            confirmButton = {},
            dismissButton = {
                TextButton(onClick = { state.cancelVerification() }) { Text("Cancel") }
            },
        )

        // Nothing is started for the user. The emoji comparison used to
        // start by itself the moment a request was accepted, which raced
        // the other session and left both waiting: `doc/verification.md`.
        state.verificationAccepted || state.verificationOutgoing -> AlertDialog(
            onDismissRequest = {},
            title = {
                Text(if (state.verificationOutgoing) "Verify This Session" else "Choose How to Verify")
            },
            text = {
                Text(
                    if (state.verificationOutgoing) {
                        "Accept the request on one of your other sessions. Then scan " +
                            "the QR code it shows, or compare emoji."
                    } else {
                        "Scan the QR code the other session shows, or compare emoji."
                    },
                    style = MaterialTheme.typography.bodyMedium,
                )
            },
            confirmButton = {
                Row {
                    TextButton(onClick = { state.compareEmoji() }) { Text("Compare Emoji") }
                    TextButton(onClick = { state.scanQrCode?.invoke() }) { Text("Scan QR") }
                }
            },
            dismissButton = {
                TextButton(onClick = { state.cancelVerification() }) { Text("Cancel") }
            },
        )

        else -> AlertDialog(
            onDismissRequest = {},
            title = { Text("Verification Request") },
            text = {
                Text(
                    "${state.verificationUser ?: "Someone"} wants to verify " +
                        "this session.",
                )
            },
            confirmButton = {
                TextButton(onClick = { state.acceptVerification() }) { Text("Accept") }
            },
            dismissButton = {
                TextButton(onClick = { state.cancelVerification() }) { Text("Decline") }
            },
        )
    }
}

@Composable
private fun EmojiCell(symbol: String, description: String) {
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Text(symbol, style = MaterialTheme.typography.headlineMedium)
        Text(
            description,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}
