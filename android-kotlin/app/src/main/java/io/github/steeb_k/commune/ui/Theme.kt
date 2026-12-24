// Material You: the palette comes from the user's wallpaper on Android 12+
// (decided 27 Aug 2026, doc/kotlin-plan.md); older devices get the baseline
// Material scheme.
//
// Light or dark is the device's choice unless Settings ▸ Appearance says
// otherwise (`AppPrefs.themeMode`, doc/android-settings.md).
package io.github.steeb_k.commune.ui

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import io.github.steeb_k.commune.AppPrefs

/// Whether the application is drawing in its dark palette right now.
/// `isSystemInDarkTheme()` stopped being the answer once the theme could be
/// chosen; a page that draws its own bars (the media viewer does) reads
/// this to know what to put back when it leaves.
val LocalCommuneDark = staticCompositionLocalOf { false }

@Composable
fun CommuneTheme(content: @Composable () -> Unit) {
    val dark = when (AppPrefs.themeMode) {
        AppPrefs.ThemeMode.System -> isSystemInDarkTheme()
        AppPrefs.ThemeMode.Light -> false
        AppPrefs.ThemeMode.Dark -> true
    }

    val colorScheme = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        val context = LocalContext.current
        if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
    } else {
        if (dark) darkColorScheme() else lightColorScheme()
    }

    // The status and navigation bars are transparent and the application
    // draws behind them, so the icons on them have to be told which way
    // round to be. The window theme says it once, from the resources the
    // activity was created with — and the activity handles `uiMode`
    // changes itself (see the manifest), so nothing ever said it again:
    // switch the device to dark with the application open and the icons
    // stayed dark on a near-black bar. Said here instead, every time the
    // palette is decided.
    val view = LocalView.current
    if (!view.isInEditMode) {
        SideEffect {
            val window = view.context.findActivity()?.window ?: return@SideEffect
            val controller = WindowCompat.getInsetsController(window, view)
            controller.isAppearanceLightStatusBars = !dark
            controller.isAppearanceLightNavigationBars = !dark
        }
    }

    CompositionLocalProvider(LocalCommuneDark provides dark) {
        MaterialTheme(colorScheme = colorScheme, content = content)
    }
}

private fun Context.findActivity(): Activity? {
    var context = this
    while (context is ContextWrapper) {
        if (context is Activity) return context
        context = context.baseContext
    }
    return null
}
