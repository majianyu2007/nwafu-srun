use tauri::{plugin::TauriPlugin, AppHandle, Runtime};

#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobileEvent {
    Connect,
    Logout,
    Resume,
    NetworkChanged,
    ServiceStopped,
}

#[cfg(target_os = "android")]
struct AndroidBridge<R: Runtime>(tauri::plugin::PluginHandle<R>);

#[cfg(target_os = "ios")]
static IOS_CALLBACK: std::sync::OnceLock<Box<dyn Fn(MobileEvent) + Send + Sync>> =
    std::sync::OnceLock::new();

#[cfg(target_os = "ios")]
#[no_mangle]
pub extern "C" fn srun_mobile_event(code: i32) {
    // Swift calls this on the main queue; never block the UIKit thread.
    if let Some(callback) = IOS_CALLBACK.get() {
        match code {
            1 => callback(MobileEvent::Resume),
            2 => callback(MobileEvent::Connect),
            3 => callback(MobileEvent::Logout),
            _ => {}
        }
    }
}

pub fn init<R: Runtime>(
    handler: impl Fn(&AppHandle<R>, MobileEvent) + Send + Sync + 'static,
) -> TauriPlugin<R> {
    tauri::plugin::Builder::new("srun-mobile")
        .setup(move |app, api| {
            #[cfg(target_os = "android")]
            {
                use tauri::Manager;
                let native = api.register_android_plugin("cn.nwafu.srun.mobile", "SrunPlugin")?;
                let handle = app.clone();
                let channel = tauri::ipc::Channel::<MobileEvent>::new(move |event| {
                    handler(&handle, event.deserialize()?);
                    Ok(())
                });
                app.manage(AndroidBridge(native.clone()));
                let app = app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    use tauri::Emitter;
                    if let Err(error) = native.run_mobile_plugin::<serde_json::Value>(
                        "initialize",
                        serde_json::json!({"callback": channel}),
                    ) {
                        let _ = app.emit("srun:mobile-error", error.to_string());
                    }
                });
            }
            #[cfg(target_os = "ios")]
            {
                let app = app.clone();
                IOS_CALLBACK
                    .set(Box::new(move |event| handler(&app, event)))
                    .map_err(|_| "mobile lifecycle callback already initialized")?;
            }
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            let _ = (app, api, handler);
            #[cfg(target_os = "ios")]
            let _ = api;
            Ok(())
        })
        .build()
}

/// Synchronizes Android's user-enabled foreground service.
#[cfg(target_os = "android")]
pub async fn sync<R: Runtime>(
    app: &AppHandle<R>,
    enabled: bool,
    state: &str,
) -> Result<(), String> {
    use tauri::Manager;
    let native = app.state::<AndroidBridge<R>>().0.clone();
    let payload = serde_json::json!({"enabled": enabled, "state": state});
    tauri::async_runtime::spawn_blocking(move || {
        native
            .run_mobile_plugin::<serde_json::Value>("update", payload)
            .map(|_| ())
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}
