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

pub type DoneCallback = Box<dyn FnOnce(bool) + Send + 'static>;

#[cfg(target_os = "android")]
struct AndroidBridge<R: Runtime> {
    native: tauri::plugin::PluginHandle<R>,
    handler: std::sync::Arc<dyn Fn(&AppHandle<R>, MobileEvent, Option<DoneCallback>) + Send + Sync>,
}

#[cfg(target_os = "ios")]
type IosCallback = Box<dyn Fn(MobileEvent, Option<DoneCallback>) + Send + Sync>;

#[cfg(target_os = "ios")]
struct IosQueueState {
    callback: Option<IosCallback>,
    pending: Vec<(MobileEvent, Option<DoneCallback>)>,
}

#[cfg(target_os = "ios")]
static IOS_STATE: std::sync::LazyLock<std::sync::Mutex<IosQueueState>> =
    std::sync::LazyLock::new(|| {
        std::sync::Mutex::new(IosQueueState {
            callback: None,
            pending: Vec::new(),
        })
    });

#[cfg(target_os = "ios")]
fn decode_ios_event(code: i32) -> Option<MobileEvent> {
    match code {
        1 => Some(MobileEvent::Resume),
        2 => Some(MobileEvent::Connect),
        3 => Some(MobileEvent::Logout),
        _ => None,
    }
}

#[cfg(target_os = "ios")]
fn dispatch_ios_event(event: MobileEvent, done: Option<DoneCallback>) {
    let mut state = IOS_STATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ref callback) = state.callback {
        callback(event, done);
    } else if state.pending.len() < 16 {
        state.pending.push((event, done));
    } else if let Some(cb) = done {
        cb(false);
    }
}

#[cfg(target_os = "ios")]
#[no_mangle]
pub extern "C" fn srun_mobile_event(code: i32) {
    // Swift calls this on the main queue; never block the UIKit thread.
    if let Some(event) = decode_ios_event(code) {
        dispatch_ios_event(event, None);
    }
}

#[cfg(target_os = "ios")]
#[no_mangle]
pub extern "C" fn srun_mobile_action(
    code: i32,
    ctx: *mut std::ffi::c_void,
    completion: extern "C" fn(*mut std::ffi::c_void, bool),
) {
    let addr = ctx as usize;
    let done: DoneCallback = Box::new(move |ok| completion(addr as *mut std::ffi::c_void, ok));
    match decode_ios_event(code) {
        Some(event) => dispatch_ios_event(event, Some(done)),
        None => done(false),
    }
}

#[cfg(target_os = "ios")]
static IOS_LOCK_WEBVIEW: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

#[cfg(target_os = "ios")]
#[no_mangle]
pub extern "C" fn srun_mobile_register_lock_webview(cb: extern "C" fn()) {
    IOS_LOCK_WEBVIEW.store(cb as usize, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(target_os = "ios")]
pub fn lock_ios_webview() {
    let addr = IOS_LOCK_WEBVIEW.load(std::sync::atomic::Ordering::SeqCst);
    if addr != 0 {
        let cb: extern "C" fn() = unsafe { std::mem::transmute(addr) };
        cb();
    }
}

#[cfg(target_os = "ios")]
pub fn activate_ios_callbacks<R: Runtime>(
    app: &AppHandle<R>,
    handler: impl Fn(&AppHandle<R>, MobileEvent, Option<DoneCallback>) + Send + Sync + 'static,
) {
    let handle = app.clone();
    let cb: IosCallback = Box::new(move |event, done| handler(&handle, event, done));
    let pending = {
        let mut state = IOS_STATE.lock().unwrap_or_else(|e| e.into_inner());
        state.callback = Some(cb);
        std::mem::take(&mut state.pending)
    };
    let state = IOS_STATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ref callback) = state.callback {
        for (event, done) in pending {
            callback(event, done);
        }
    }
}

pub fn init<R: Runtime>(
    handler: impl Fn(&AppHandle<R>, MobileEvent, Option<DoneCallback>) + Send + Sync + 'static,
) -> TauriPlugin<R> {
    tauri::plugin::Builder::new("srun-mobile")
        .setup(move |app, api| {
            #[cfg(target_os = "android")]
            {
                use tauri::Manager;
                let native = api.register_android_plugin("cn.nwafu.srun.mobile", "SrunPlugin")?;
                app.manage(AndroidBridge {
                    native,
                    handler: std::sync::Arc::new(handler),
                });
            }
            #[cfg(not(target_os = "android"))]
            let _ = (app, api, handler);
            Ok(())
        })
        .build()
}

/// Initializes the Android Kotlin bridge AFTER Runtime & event listeners are registered.
#[cfg(target_os = "android")]
pub fn start_android_bridge<R: Runtime>(app: &AppHandle<R>) {
    use tauri::{Emitter, Manager};
    let Some(bridge) = app.try_state::<AndroidBridge<R>>() else {
        return;
    };
    let native = bridge.native.clone();
    let handler = bridge.handler.clone();
    let handle = app.clone();
    let channel = tauri::ipc::Channel::<MobileEvent>::new(move |event| {
        handler(&handle, event.deserialize()?, None);
        Ok(())
    });
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = native.run_mobile_plugin::<serde_json::Value>(
            "initialize",
            serde_json::json!({"callback": channel}),
        ) {
            let _ = app.emit("srun:mobile-error", error.to_string());
        }
    });
}

/// Synchronizes Android's user-enabled foreground service & tile state.
#[cfg(target_os = "android")]
pub async fn sync<R: Runtime>(
    app: &AppHandle<R>,
    enabled: bool,
    state: &str,
    ip: &str,
    balance: &str,
    locale: &str,
) -> Result<(), String> {
    use tauri::Manager;
    let Some(bridge) = app.try_state::<AndroidBridge<R>>() else {
        return Ok(());
    };
    let native = bridge.native.clone();
    let payload = serde_json::json!({
        "enabled": enabled,
        "state": state,
        "ip": ip,
        "balance": balance,
        "locale": locale,
    });
    tauri::async_runtime::spawn_blocking(move || {
        native
            .run_mobile_plugin::<serde_json::Value>("update", payload)
            .map(|_| ())
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}
