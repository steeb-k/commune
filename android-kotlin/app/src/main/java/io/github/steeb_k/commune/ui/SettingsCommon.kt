// What the two settings pages are built from — Settings (the application's)
// and Account Settings (the selected account's); doc/android-settings.md
// says which row is on which and why. One set of rows for both, so that an
// action is the same color and sits in the same place wherever it is.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/// The bar across the top of a settings page: back, then the title.
@Composable
internal fun SettingsTopBar(title: String, onBack: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 4.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(onClick = onBack) {
            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
        }
        Text(
            title,
            style = MaterialTheme.typography.titleMedium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/// A settings page: the bar stays where it is and only what is under it
/// scrolls. The bar used to be the first row of the scrolling column, so a
/// page scrolled to its end had no title and no way back on screen.
@Composable
internal fun SettingsPage(
    title: String,
    onBack: () -> Unit,
    // Where the page is scrolled to. A page that has pages under it hands
    // in one that outlives it, so that coming back from one of them lands
    // where it was left and not at the top.
    scroll: androidx.compose.foundation.ScrollState = rememberScrollState(),
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(modifier = Modifier.fillMaxSize()) {
        // A line under the bar once something has gone beneath it.
        Surface(shadowElevation = if (scroll.value > 0) 3.dp else 0.dp) {
            SettingsTopBar(title, onBack)
        }
        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .imePadding()
                .verticalScroll(scroll),
        ) {
            content()
            Spacer(Modifier.height(24.dp))
        }
    }
}

/// The heading of a group of rows. `danger` is for the one group whose
/// rows cannot be taken back.
@Composable
internal fun SettingsGroup(title: String, danger: Boolean = false) {
    Text(
        title,
        style = MaterialTheme.typography.labelLarge,
        color = if (danger) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(start = 16.dp, top = 20.dp, bottom = 4.dp),
    )
}

/// A rule between a page's ordinary groups and the one that is set apart.
@Composable
internal fun SettingsDivider() {
    HorizontalDivider(modifier = Modifier.padding(top = 16.dp))
}

/// A row: a title, a caption under it, and whatever acts on it at the end.
@Composable
internal fun SettingsRow(
    title: String,
    caption: String? = null,
    captionIsError: Boolean = false,
    danger: Boolean = false,
    actions: @Composable RowScope.() -> Unit = {},
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                title,
                style = MaterialTheme.typography.bodyLarge,
                color = if (danger) {
                    MaterialTheme.colorScheme.error
                } else {
                    MaterialTheme.colorScheme.onSurface
                },
            )
            if (!caption.isNullOrEmpty()) {
                Text(
                    caption,
                    style = MaterialTheme.typography.bodySmall,
                    color = if (captionIsError) {
                        MaterialTheme.colorScheme.error
                    } else {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    },
                )
            }
        }
        actions()
    }
}

/// A row with one action. The action is the theme's accent everywhere —
/// some rows used to draw theirs in the text color, which read as a label
/// and not as something to press — and red only where it destroys.
@Composable
internal fun SettingsActionRow(
    title: String,
    caption: String?,
    action: String,
    danger: Boolean = false,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    SettingsRow(title = title, caption = caption, danger = danger) {
        SettingsAction(action, danger = danger, enabled = enabled, onClick = onClick)
    }
}

/// The button at the end of a row.
@Composable
internal fun SettingsAction(
    label: String,
    danger: Boolean = false,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    TextButton(onClick = onClick, enabled = enabled) {
        if (danger && enabled) {
            Text(label, color = MaterialTheme.colorScheme.error)
        } else {
            Text(label)
        }
    }
}

@Composable
internal fun SettingSwitch(
    title: String,
    checked: Boolean,
    onChange: (Boolean) -> Unit,
    subtitle: String? = null,
) {
    SettingsRow(title = title, caption = subtitle) {
        Spacer(Modifier.size(12.dp))
        Switch(checked = checked, onCheckedChange = onChange)
    }
}
