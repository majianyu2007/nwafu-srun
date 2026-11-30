package cn.nwafu.srun.mobile

import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService

class SrunTileService : TileService() {
    override fun onStartListening() {
        super.onStartListening()
        val en = SrunBridge.locale == "en"
        qsTile?.apply {
            label = if (en) "NWAFU Srun" else "校园网"
            state = if (SrunBridge.state == "online") Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
            if (Build.VERSION.SDK_INT >= 29) {
                subtitle = if (state == Tile.STATE_ACTIVE) {
                    SrunBridge.ip.ifEmpty { if (en) "Connected" else "已连接" }
                } else {
                    if (en) "Connect" else "点击连接"
                }
            }
            updateTile()
        }
    }

    override fun onClick() {
        super.onClick()
        val action = if (SrunBridge.state == "online") "logout" else "connect"
        // If Rust runtime is already alive in this process, trigger silently without yanking UI open.
        if (SrunBridge.emit(action)) {
            onStartListening()
            return
        }
        val launch = Runnable {
            if (Build.VERSION.SDK_INT >= 34) {
                startActivityAndCollapse(SrunForegroundService.activityPendingIntent(this, action))
            } else {
                @Suppress("DEPRECATION")
                startActivityAndCollapse(SrunForegroundService.activityIntent(this, action))
            }
        }
        if (isLocked) unlockAndRun(launch) else launch.run()
    }
}
