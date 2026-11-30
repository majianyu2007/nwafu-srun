package cn.nwafu.srun.mobile

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.Uri
import android.os.Build
import android.os.IBinder

class SrunForegroundService : Service() {
    companion object {
        internal var instance: SrunForegroundService? = null
            private set
        private const val CHANNEL = "srun-connection"
        private const val NOTIFICATION = 4107
        internal const val ACTION_CONNECT = "cn.nwafu.srun.mobile.ACTION_CONNECT"
        internal const val ACTION_LOGOUT = "cn.nwafu.srun.mobile.ACTION_LOGOUT"

        internal fun activityIntent(context: Context, action: String? = null): Intent {
            val launch = context.packageManager.getLaunchIntentForPackage(context.packageName)
                ?: throw IllegalStateException("Application launcher is unavailable")
            launch.flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            if (action != null) {
                launch.action = Intent.ACTION_VIEW
                launch.data = Uri.parse("nwafu-srun://$action")
            }
            return launch
        }

        internal fun activityPendingIntent(context: Context, action: String? = null): PendingIntent =
            PendingIntent.getActivity(
                context,
                when (action) { "connect" -> 1; "logout" -> 2; else -> 0 },
                activityIntent(context, action),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )

        private fun serviceActionIntent(context: Context, action: String, code: Int): PendingIntent {
            val intent = Intent(context, SrunForegroundService::class.java).setAction(action)
            return PendingIntent.getService(
                context,
                code,
                intent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )
        }
    }

    private var intentionalStop = false

    override fun onCreate() {
        super.onCreate()
        instance = this
        if (Build.VERSION.SDK_INT >= 26) {
            val channel = NotificationChannel(CHANNEL, "NWAFU Srun", NotificationManager.IMPORTANCE_LOW)
            channel.setShowBadge(false)
            getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_CONNECT -> {
                if (!SrunBridge.emit("connect")) {
                    startActivity(activityIntent(this, "connect"))
                }
            }
            ACTION_LOGOUT -> {
                if (!SrunBridge.emit("logout")) {
                    startActivity(activityIntent(this, "logout"))
                }
            }
        }
        val notification = notification()
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(NOTIFICATION, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        } else {
            startForeground(NOTIFICATION, notification)
        }
        SrunBridge.refreshTile(this)
        return START_NOT_STICKY
    }

    private fun notification(): Notification {
        val en = SrunBridge.locale == "en"
        val builder = if (Build.VERSION.SDK_INT >= 26) Notification.Builder(this, CHANNEL) else Notification.Builder(this)
        val status = when (SrunBridge.state) {
            "online" -> if (en) "Connected" else "已连接"
            "probing" -> if (en) "Checking connection" else "正在检测"
            "reconnecting" -> if (en) "Reconnecting" else "正在重连"
            "off_campus" -> if (en) "Off campus" else "不在校园网"
            "proxy_conflict" -> if (en) "Proxy conflict" else "代理冲突"
            "auth_failed" -> if (en) "Authentication failed" else "认证失败"
            "paused" -> if (en) "Paused" else "保活已暂停"
            "offline" -> if (en) "Offline" else "未连接"
            else -> if (en) "Stopped" else "未连接"
        }
        val text = if (SrunBridge.state == "online") {
            val details = buildList {
                add(status)
                if (SrunBridge.ip.isNotEmpty()) add(SrunBridge.ip)
                if (SrunBridge.balance.isNotEmpty()) add("¥${SrunBridge.balance}")
            }
            details.joinToString(" · ")
        } else {
            status
        }
        return builder
            .setSmallIcon(android.R.drawable.stat_notify_sync)
            .setContentTitle("NWAFU Srun")
            .setContentText(text)
            .setContentIntent(activityPendingIntent(this))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_SERVICE)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .addAction(Notification.Action.Builder(null, if (en) "Connect" else "连接", serviceActionIntent(this, ACTION_CONNECT, 11)).build())
            .addAction(Notification.Action.Builder(null, if (en) "Disconnect" else "断开", serviceActionIntent(this, ACTION_LOGOUT, 12)).build())
            .build()
    }

    internal fun refreshNotification() {
        getSystemService(NotificationManager::class.java).notify(NOTIFICATION, notification())
    }

    internal fun stopIntentionally() {
        intentionalStop = true
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        instance = null
        if (!intentionalStop) SrunBridge.emit("service_stopped")
        SrunBridge.refreshTile(this)
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null
}
