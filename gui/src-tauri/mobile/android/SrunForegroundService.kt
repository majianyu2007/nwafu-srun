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
            PendingIntent.getActivity(context, when (action) { "connect" -> 1; "logout" -> 2; else -> 0 },
                activityIntent(context, action), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    }

    private var intentionalStop = false

    override fun onCreate() {
        super.onCreate()
        instance = this
        if (Build.VERSION.SDK_INT >= 26) {
            val channel = NotificationChannel(CHANNEL, "校园网连接", NotificationManager.IMPORTANCE_LOW)
            channel.setShowBadge(false)
            getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val notification = notification()
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(NOTIFICATION, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        } else {
            startForeground(NOTIFICATION, notification)
        }
        SrunBridge.refreshTile(this)
        // A killed process must not resurrect a service without the Rust runtime
        // and credential store. Reopening or the tile starts a real app session.
        return START_NOT_STICKY
    }

    private fun notification(): Notification {
        val builder = if (Build.VERSION.SDK_INT >= 26) Notification.Builder(this, CHANNEL) else Notification.Builder(this)
        val label = when (SrunBridge.state) {
            "online" -> "已连接"
            "probing" -> "检测中"
            "reconnecting" -> "重新连接中"
            "off_campus" -> "校外网络"
            "proxy_conflict" -> "代理冲突"
            "auth_failed" -> "认证失败"
            "paused" -> "已暂停"
            "offline" -> "未连接"
            else -> "已停止"
        }
        return builder
            .setSmallIcon(android.R.drawable.stat_notify_sync)
            .setContentTitle("NWAFU Srun")
            .setContentText(label)
            .setContentIntent(activityPendingIntent(this))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_SERVICE)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .addAction(Notification.Action.Builder(null, "连接", activityPendingIntent(this, "connect")).build())
            .addAction(Notification.Action.Builder(null, "下线", activityPendingIntent(this, "logout")).build())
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
