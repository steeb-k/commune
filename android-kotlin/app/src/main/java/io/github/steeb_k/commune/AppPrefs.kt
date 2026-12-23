// What the application remembers about itself rather than about an
// account: the theme, and whether the first-run notifications page was
// put off. Kept in a SharedPreferences file of its own ("app") so that it
// survives a logout and is the same whichever account is selected — see
// doc/android-settings.md for which setting lives where.
package io.github.steeb_k.commune

import android.app.UiModeManager
import android.content.Context
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

object AppPrefs {
    /// Which palette the application draws in. `System` follows the
    /// device's dark-theme setting, which is all the application did
    /// before the choice existed.
    enum class ThemeMode(val key: String, val label: String) {
        System("system", "System"),
        Light("light", "Light"),
        Dark("dark", "Dark"),
    }

    var themeMode by mutableStateOf(ThemeMode.System)
        private set

    /// Whether "Decide Later" was pressed on the first-run notifications
    /// page. The delivery mode stays unset — which the application treats
    /// as background sync — and Settings is where the choice is made.
    var pushOnboardingDeferred by mutableStateOf(false)
        private set

    private fun prefs(context: Context) =
        context.getSharedPreferences("app", Context.MODE_PRIVATE)

    /// Read what was stored. Called once, from `CommuneApplication`,
    /// before any window exists.
    fun load(context: Context) {
        val stored = prefs(context)
        val key = stored.getString("theme", null)
        themeMode = ThemeMode.entries.firstOrNull { it.key == key } ?: ThemeMode.System
        pushOnboardingDeferred = stored.getBoolean("push_onboarding_deferred", false)
    }

    fun changeThemeMode(context: Context, mode: ThemeMode) {
        themeMode = mode
        prefs(context).edit().putString("theme", mode.key).apply()
        applyNightMode(context, mode)
    }

    /// The account that was on screen last, by its session ID. The core
    /// holds the choice in memory only, so without this the application
    /// came back on the first account after every restart, whichever had
    /// been in use.
    fun activeSession(context: Context): String? =
        prefs(context).getString("active_session", null)

    fun changeActiveSession(context: Context, sessionId: String?) {
        prefs(context).edit().putString("active_session", sessionId).apply()
    }

    fun changePushOnboardingDeferred(context: Context, deferred: Boolean) {
        if (pushOnboardingDeferred == deferred) return
        pushOnboardingDeferred = deferred
        prefs(context).edit().putBoolean("push_onboarding_deferred", deferred).apply()
    }

    /// Tell the system which night mode this application wants, where the
    /// system can be told (Android 12 and later). Compose draws from
    /// `themeMode` directly and does not need this; what does need it is
    /// everything that reads resources instead — the splash screen, the
    /// `values-night` window theme, and the View-library progress
    /// indicators, which would otherwise keep following the device. The
    /// system remembers the answer itself, so it holds from the very first
    /// frame of the next launch.
    private fun applyNightMode(context: Context, mode: ThemeMode) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
        val manager = context.getSystemService(UiModeManager::class.java) ?: return
        manager.setApplicationNightMode(
            when (mode) {
                ThemeMode.System -> UiModeManager.MODE_NIGHT_AUTO
                ThemeMode.Light -> UiModeManager.MODE_NIGHT_NO
                ThemeMode.Dark -> UiModeManager.MODE_NIGHT_YES
            }
        )
    }
}
