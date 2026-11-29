package cn.nwafu.srun.mobile

import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService

class SrunTileService : TileService() {
    override fun onStartListening() {
        super.onStartListening()
        qsTile?.apply {
            label = "校园网"
            state = if (SrunBridge.state == "online") Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
            if (Build.VERSION.SDK_INT >= 29) subtitle = if (state == Tile.STATE_ACTIVE) "已连接" else "连接"
            updateTile()
        }
    }

    override fun onClick() {
        super.onClick()
        val action = if (SrunBridge.state == "online") "logout" else "connect"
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
