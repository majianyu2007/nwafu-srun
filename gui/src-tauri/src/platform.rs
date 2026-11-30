use nwafu_srun_core::store::Settings;
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

use crate::runtime::{Runtime, UiResult};

pub fn set_autostart(app: &AppHandle, old: &Settings, new: &Settings) -> UiResult {
    #[cfg(desktop)]
    if old.autostart != new.autostart {
        crate::desktop::set_autostart(app, new.autostart)?;
    }
    #[cfg(mobile)]
    let _ = (app, old, new);
    Ok(())
}

pub fn notify(app: &AppHandle, message: &str) {
    let _ = app
        .notification()
        .builder()
        .title("NWAFU Srun")
        .body(message)
        .show();
}

pub fn publish(app: &AppHandle, runtime: &Runtime) {
    #[cfg(desktop)]
    crate::desktop::refresh(app);
    #[cfg(target_os = "android")]
    {
        use tauri::Manager;
        if let Some(sync) = app.try_state::<AndroidSync>() {
            let status = runtime.service_status();
            sync.0.send_if_modified(|previous| {
                if *previous == status {
                    return false;
                }
                *previous = status;
                true
            });
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = (app, runtime);
}

#[cfg(target_os = "android")]
type AndroidStatus = (bool, &'static str, String, String, String);

#[cfg(target_os = "android")]
struct AndroidSync(tokio::sync::watch::Sender<AndroidStatus>);

#[cfg(target_os = "android")]
pub fn start_service_sync(app: &AppHandle, runtime: &Runtime) {
    use tauri::Manager;
    let (tx, mut rx) = tokio::sync::watch::channel(runtime.service_status());
    app.manage(AndroidSync(tx));
    let app = app.clone();
    let runtime = runtime.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let (enabled, state, ip, balance, locale) = rx.borrow_and_update().clone();
            if let Err(error) =
                crate::mobile::sync(&app, enabled, state, &ip, &balance, &locale).await
            {
                runtime.log_system_error(&app, error);
            }
            if rx.changed().await.is_err() {
                break;
            }
        }
    });
}
