package cn.nwafu.srun.mobile

import android.Manifest
import android.app.Activity
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.service.quicksettings.TileService
import app.tauri.PermissionState
import androidx.appcompat.app.AppCompatActivity
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

@InvokeArg
class InitializeArgs {
    lateinit var callback: Channel
}

@InvokeArg
class UpdateArgs {
    var enabled: Boolean = false
    var state: String = "stopped"
}

// The Channel terminates in Rust, not JavaScript, so service events still reach
// the authentication engine while the WebView is suspended in the background.
internal object SrunBridge {
    var callback: Channel? = null
    var state: String = "stopped"
    var desiredEnabled: Boolean = false
    fun emit(event: String) { callback?.sendObject(event) }
    fun refreshTile(context: Context) {
        TileService.requestListeningState(context, ComponentName(context, SrunTileService::class.java))
    }
}

@TauriPlugin(permissions = [Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = "notifications")])
class SrunPlugin(private val activity: Activity) : Plugin(activity) {
    private var connectivity: ConnectivityManager? = null
    private val main = Handler(Looper.getMainLooper())
    private val networkChanged = Runnable { SrunBridge.emit("network_changed") }
    private fun scheduleNetworkEvent() {
        main.removeCallbacks(networkChanged)
        main.postDelayed(networkChanged, 2500)
    }
    private val networkCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) = scheduleNetworkEvent()
        override fun onLost(network: Network) = scheduleNetworkEvent()
        override fun onLinkPropertiesChanged(network: Network, properties: android.net.LinkProperties) =
            scheduleNetworkEvent()
    }

    @Command
    fun initialize(invoke: Invoke) {
        SrunBridge.callback = invoke.parseArgs(InitializeArgs::class.java).callback
        if (connectivity == null) {
            connectivity = activity.getSystemService(ConnectivityManager::class.java)
            connectivity!!.registerDefaultNetworkCallback(networkCallback)
        }
        invoke.resolve()
        SrunBridge.emit("resume")
    }

    @Command
    fun update(invoke: Invoke) {
        val args = invoke.parseArgs(UpdateArgs::class.java)
        SrunBridge.state = args.state
        SrunBridge.desiredEnabled = args.enabled
        SrunBridge.refreshTile(activity)
        if (args.enabled && Build.VERSION.SDK_INT >= 33 &&
            getPermissionState("notifications") != PermissionState.GRANTED) {
            // Only a visible user action can start this permission flow. A denied
            // prompt is not repeatedly shown on every polling/status update.
            val prefs = activity.getSharedPreferences("srun-mobile", Context.MODE_PRIVATE)
            if (!prefs.getBoolean("notificationAsked", false) && activity.hasWindowFocus()) {
                prefs.edit().putBoolean("notificationAsked", true).apply()
                requestPermissionForAlias("notifications", invoke, "notificationPermission")
                return
            }
        }
        applyState(invoke)
    }

    @PermissionCallback
    fun notificationPermission(invoke: Invoke) { applyState(invoke) }

    private fun applyState(invoke: Invoke) {
        try {
            val running = SrunForegroundService.instance
            if (!SrunBridge.desiredEnabled) {
                running?.stopIntentionally()
            } else if (running != null) {
                running.refreshNotification()
            } else {
                val intent = Intent(activity, SrunForegroundService::class.java)
                if (Build.VERSION.SDK_INT >= 26) activity.startForegroundService(intent)
                else activity.startService(intent)
            }
            invoke.resolve()
        } catch (error: RuntimeException) {
            // Android 12+ can refuse a new FGS while the app is in the background.
            // Surface the refusal; the next user open/resume can retry.
            invoke.reject(error.message ?: "Unable to start foreground service")
        }
    }

    override fun onResume(activity: AppCompatActivity) { SrunBridge.emit("resume") }

    override fun onDestroy(activity: AppCompatActivity) {
        // Keep the callback while the foreground service owns the Rust process.
        if (SrunForegroundService.instance == null) {
            main.removeCallbacks(networkChanged)
            connectivity?.unregisterNetworkCallback(networkCallback)
            connectivity = null
            SrunBridge.callback = null
        }
    }
}
