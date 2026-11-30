package cn.nwafu.srun.mobile

import android.Manifest
import android.app.Activity
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.service.quicksettings.TileService
import androidx.appcompat.app.AppCompatActivity
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import java.lang.ref.WeakReference

@InvokeArg
class InitializeArgs {
    lateinit var callback: Channel
}

@InvokeArg
class UpdateArgs {
    var enabled: Boolean = false
    var state: String = "stopped"
    var ip: String = ""
    var balance: String = ""
    var locale: String = "zh-CN"
}

// Process-wide bridge terminating in Rust so events survive Activity recreation
// and WebView suspension while the foreground service is active.
internal object SrunBridge {
    @Volatile var callback: Channel? = null
    @Volatile var state: String = "stopped"
    @Volatile var ip: String = ""
    @Volatile var balance: String = ""
    @Volatile var locale: String = "zh-CN"
    @Volatile var desiredEnabled: Boolean = false

    private var networkRegistered = false
    private val main = Handler(Looper.getMainLooper())
    private val networkChanged = Runnable { emit("network_changed") }

    private fun scheduleNetworkEvent() {
        main.removeCallbacks(networkChanged)
        main.postDelayed(networkChanged, 2500)
    }

    private val defaultCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) = scheduleNetworkEvent()
        override fun onLost(network: Network) = scheduleNetworkEvent()
        override fun onLinkPropertiesChanged(network: Network, properties: android.net.LinkProperties) =
            scheduleNetworkEvent()
    }

    private val wifiCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) = scheduleNetworkEvent()
        override fun onLost(network: Network) = scheduleNetworkEvent()
        override fun onLinkPropertiesChanged(network: Network, properties: android.net.LinkProperties) =
            scheduleNetworkEvent()
    }

    fun emit(event: String): Boolean {
        val ch = callback ?: return false
        ch.sendObject(event)
        return true
    }

    @Synchronized
    fun ensureNetworkObservers(appContext: Context) {
        if (networkRegistered) return
        val cm = appContext.getSystemService(ConnectivityManager::class.java) ?: return
        try {
            cm.registerDefaultNetworkCallback(defaultCallback)
            // Captive-portal campus Wi-Fi may not become default while cellular data is active.
            val wifiRequest = NetworkRequest.Builder()
                .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
                .build()
            cm.registerNetworkCallback(wifiRequest, wifiCallback)
            networkRegistered = true
        } catch (_: RuntimeException) {
            // Keep running even if OS enforces network callback quota.
        }
    }

    fun refreshTile(context: Context) {
        TileService.requestListeningState(
            context.applicationContext,
            ComponentName(context.applicationContext, SrunTileService::class.java)
        )
    }
}

@TauriPlugin(permissions = [Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = "notifications")])
class SrunPlugin(private val activity: Activity) : Plugin(activity) {
    private val appContext: Context = activity.applicationContext
    @Volatile private var liveActivity: WeakReference<Activity> = WeakReference(activity)

    @Command
    fun initialize(invoke: Invoke) {
        SrunBridge.callback = invoke.parseArgs(InitializeArgs::class.java).callback
        SrunBridge.ensureNetworkObservers(appContext)
        invoke.resolve()
    }

    @Command
    fun update(invoke: Invoke) {
        val args = invoke.parseArgs(UpdateArgs::class.java)
        SrunBridge.state = args.state
        SrunBridge.ip = args.ip
        SrunBridge.balance = args.balance
        SrunBridge.locale = args.locale
        SrunBridge.desiredEnabled = args.enabled
        SrunBridge.refreshTile(appContext)

        // Request notification permission once on a visible Activity without blocking service sync.
        val visible = liveActivity.get()?.takeIf { !it.isFinishing && !it.isDestroyed && it.hasWindowFocus() }
        if (args.enabled && Build.VERSION.SDK_INT >= 33 && visible != null &&
            getPermissionState("notifications") != PermissionState.GRANTED) {
            val prefs = appContext.getSharedPreferences("srun-mobile", Context.MODE_PRIVATE)
            if (!prefs.getBoolean("notificationAsked", false)) {
                prefs.edit().putBoolean("notificationAsked", true).apply()
                visible.runOnUiThread {
                    visible.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 4107)
                }
            }
        }
        applyState(invoke)
    }

    @PermissionCallback
    fun notificationPermission(invoke: Invoke) {
        applyState(invoke)
    }

    private fun applyState(invoke: Invoke) {
        try {
            val running = SrunForegroundService.instance
            if (!SrunBridge.desiredEnabled) {
                running?.stopIntentionally()
            } else if (running != null) {
                running.refreshNotification()
            } else {
                val intent = Intent(appContext, SrunForegroundService::class.java)
                if (Build.VERSION.SDK_INT >= 26) appContext.startForegroundService(intent)
                else appContext.startService(intent)
            }
            invoke.resolve()
        } catch (error: RuntimeException) {
            invoke.reject(error.message ?: "Unable to start foreground service")
        }
    }

    override fun onResume(activity: AppCompatActivity) {
        liveActivity = WeakReference(activity)
        SrunBridge.ensureNetworkObservers(appContext)
        SrunBridge.emit("resume")
    }

    override fun onDestroy(activity: AppCompatActivity) {
        if (liveActivity.get() === activity) {
            liveActivity.clear()
        }
    }
}
