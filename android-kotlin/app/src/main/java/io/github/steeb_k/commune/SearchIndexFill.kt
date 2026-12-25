// The filling of the search index, as the Android application sees it: the
// core pages every encrypted room back in the background, three months
// unless another depth is chosen,
// and this says when it may — on a connection that is not metered, unless
// the user allows mobile data. See doc/search.md.

package io.github.steeb_k.commune

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.steeb_k.commune.core.CoreApp
import io.github.steeb_k.commune.core.FfiSearchCoverage
import java.text.DateFormat
import java.util.Date

class SearchIndexFill(private val context: Context, private val app: () -> CoreApp) {
    private val prefs = context.getSharedPreferences("search_fill", Context.MODE_PRIVATE)

    /// Whether the index is filled at all. Kept here and not with the
    /// session, so that it is the application's as its neighbor is
    /// (doc/android-settings.md); the core is told at every start.
    var enabled by mutableStateOf(prefs.getBoolean("enabled", true))
        private set

    /// Whether a metered connection may be used for it.
    var onMobileData by mutableStateOf(prefs.getBoolean("mobile_data", false))
        private set

    /// How far back it goes, in weeks; zero is everything.
    var depthWeeks by mutableStateOf(prefs.getInt("depth_weeks", DEFAULT_WEEKS))
        private set

    private var started = false

    /// Called once the session is ready: starts the filling, and follows
    /// the connection from then on.
    fun start() {
        if (started) return
        started = true
        try {
            // The depth first, so that the first run has it.
            app().setSearchBackfillWeeks(depthWeeks.toUInt())
            app().setSearchBackfillEnabled(enabled)
        } catch (e: Exception) {
            Log.w(TAG, "Could not say whether the search index is filled", e)
        }
        tell()

        val manager = context.getSystemService(ConnectivityManager::class.java) ?: return
        try {
            manager.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
                // Whether a network is metered is one of its capabilities,
                // and this is called for a new default network as well as
                // for a change to the one there is.
                override fun onCapabilitiesChanged(
                    network: Network,
                    capabilities: NetworkCapabilities,
                ) {
                    tell(
                        metered = !capabilities.hasCapability(
                            NetworkCapabilities.NET_CAPABILITY_NOT_METERED,
                        ),
                    )
                }
            })
        } catch (_: RuntimeException) {
            // Too many callbacks registered. What was told above stands
            // until the settings are next changed.
        }
    }

    fun changeEnabled(value: Boolean) {
        enabled = value
        prefs.edit().putBoolean("enabled", value).apply()
        try {
            app().setSearchBackfillEnabled(value)
        } catch (e: Exception) {
            Log.w(TAG, "Could not change whether the search index is filled", e)
        }
    }

    fun changeDepthWeeks(value: Int) {
        depthWeeks = value
        prefs.edit().putInt("depth_weeks", value).apply()
        try {
            app().setSearchBackfillWeeks(value.toUInt())
        } catch (e: Exception) {
            Log.w(TAG, "Could not change how far back the search index is filled", e)
        }
    }

    fun changeOnMobileData(value: Boolean) {
        onMobileData = value
        prefs.edit().putBoolean("mobile_data", value).apply()
        tell()
    }

    /// How far back the given encrypted room can be searched, as a
    /// sentence, or null when there is nothing to say: the filling is
    /// off.
    fun coverageText(roomId: String): String? {
        if (!enabled) return null
        val coverage: FfiSearchCoverage? = try {
            app().searchCoverage(roomId)
        } catch (_: Exception) {
            return null
        }
        if (coverage == null) {
            return "Older messages of this room are still being fetched. Until they are, " +
                "only the messages this device has loaded can be found."
        }
        // Without a key backup "covered" only means fetched.
        val keysNote = if (coverage.hasKeyBackup) {
            ""
        } else {
            " This device has no key backup, so messages it has no keys for are not among them."
        }
        if (coverage.isComplete && coverage.reachedStart) {
            return "Every message of this room can be found.$keysNote"
        }
        val reached = coverage.reachedMs ?: return null
        val since = DateFormat.getDateInstance(DateFormat.LONG).format(Date(reached.toLong()))
        return if (coverage.isComplete) {
            "Messages since $since can be found. Older ones can only be found once this " +
                "device has loaded them.$keysNote"
        } else {
            "Messages since $since can be found so far. Older ones are still being " +
                "fetched.$keysNote"
        }
    }

    private fun tell(metered: Boolean = isMetered()) {
        try {
            app().setSearchBackfillNetworkAllowed(onMobileData || !metered)
        } catch (e: Exception) {
            Log.w(TAG, "Could not say whether the search index may be filled", e)
        }
    }

    private fun isMetered(): Boolean = try {
        context.getSystemService(ConnectivityManager::class.java).isActiveNetworkMetered
    } catch (_: Exception) {
        false
    }

    companion object {
        private const val TAG = "SearchIndexFill"
        const val DEFAULT_WEEKS = 13

        /// The depths that are offered, in weeks, with their names; the
        /// core's `BACKFILL_DEPTHS`.
        val DEPTHS = listOf(
            4 to "One Month",
            13 to "Three Months",
            26 to "Six Months",
            52 to "One Year",
            0 to "Everything",
        )
    }
}
