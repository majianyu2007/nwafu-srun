#[cfg(desktop)]
mod desktop;
#[cfg(mobile)]
#[path = "../mobile/mod.rs"]
mod mobile;
mod platform;
mod runtime;

use nwafu_srun_core::{
    diagnostics::{self, DiagnosticResult},
    keepalive::Trigger,
    store::{Account, Settings, Store},
};
use tauri::{AppHandle, Manager, RunEvent, WebviewWindowBuilder};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_deep_link::DeepLinkExt;

use runtime::{display_error, spawn_trigger, Runtime, Sessions, Snapshot, UiResult};

#[tauri::command]
fn snapshot(runtime: tauri::State<'_, Runtime>) -> Snapshot {
    runtime.snapshot()
}

#[tauri::command]
fn window_ready(app: AppHandle) {
    spawn_trigger(&app, Trigger::Open);
}

#[tauri::command]
async fn connect(app: AppHandle, runtime: tauri::State<'_, Runtime>, force: bool) -> UiResult {
    runtime.connect(&app, force).await
}

#[tauri::command]
async fn probe(app: AppHandle, runtime: tauri::State<'_, Runtime>) -> UiResult {
    runtime.trigger(&app, Trigger::Manual).await
}

#[tauri::command]
async fn disconnect(app: AppHandle, runtime: tauri::State<'_, Runtime>) -> UiResult {
    runtime.disconnect(&app).await
}

#[tauri::command]
async fn save_account(app: AppHandle, runtime: tauri::State<'_, Runtime>, account: Account, password: Option<String>) -> UiResult {
    runtime.update_account(&app, |store| store.save_account(account, password).map(|_| ()).map_err(display_error)).await
}

#[tauri::command]
async fn select_account(app: AppHandle, runtime: tauri::State<'_, Runtime>, id: String) -> UiResult {
    runtime.update_account(&app, |store| store.select_account(&id).map_err(display_error)).await
}

#[tauri::command]
async fn delete_account(app: AppHandle, runtime: tauri::State<'_, Runtime>, id: String) -> UiResult {
    runtime.update_account(&app, |store| store.delete_account(&id).map_err(display_error)).await
}

#[tauri::command]
async fn save_settings(app: AppHandle, runtime: tauri::State<'_, Runtime>, settings: Settings) -> UiResult {
    runtime.save_settings(&app, settings).await
}

#[tauri::command]
async fn import_cli(app: AppHandle, runtime: tauri::State<'_, Runtime>) -> UiResult {
    runtime.update_account(&app, |store| store.import_cli().map(|_| ()).map_err(display_error)).await
}

#[tauri::command]
fn export_cli(runtime: tauri::State<'_, Runtime>) -> UiResult {
    runtime.export_cli()
}

#[tauri::command]
async fn sessions(runtime: tauri::State<'_, Runtime>) -> UiResult<Sessions> {
    runtime.sessions().await
}

#[tauri::command]
async fn end_session(app: AppHandle, runtime: tauri::State<'_, Runtime>, id: String) -> UiResult {
    runtime.end_session(&app, &id).await
}

#[tauri::command]
async fn end_all_sessions(app: AppHandle, runtime: tauri::State<'_, Runtime>) -> UiResult {
    runtime.end_all_sessions(&app).await
}

#[tauri::command]
async fn set_mac_auth(app: AppHandle, runtime: tauri::State<'_, Runtime>, enabled: bool) -> UiResult {
    runtime.set_mac_auth(&app, enabled).await
}

#[tauri::command]
async fn diagnostics(runtime: tauri::State<'_, Runtime>) -> UiResult<Vec<DiagnosticResult>> {
    Ok(runtime.diagnostics().await)
}

#[tauri::command]
fn proxy_rules(client: String) -> UiResult<String> {
    diagnostics::proxy_rules(&client)
}

#[tauri::command]
async fn copy_text(app: AppHandle, text: String) -> UiResult {
    app.clipboard().write_text(text).map_err(display_error)
}

fn show_main(app: &AppHandle) -> UiResult {
    if let Some(window) = app.get_webview_window("main") {
        window.show().map_err(display_error)?;
        return window.set_focus().map_err(display_error);
    }
    let config = app.config().app.windows.first().expect("configured main window");
    WebviewWindowBuilder::from_config(app, config).and_then(WebviewWindowBuilder::build).map_err(display_error)?;
    Ok(())
}

fn link(app: &AppHandle, url: &tauri::Url) {
    if url.scheme() != "nwafu-srun" || !matches!(url.path(), "" | "/") || url.query().is_some() || url.fragment().is_some() {
        return;
    }
    let Some(action @ ("connect" | "logout")) = url.host_str() else { return; };
    let logout = action == "logout";
    let Some(runtime) = app.try_state::<Runtime>() else { return; };
    let app = app.clone();
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn(async move {
        let result = if logout { runtime.disconnect(&app).await } else { runtime.connect(&app, false).await };
        if let Err(error) = result {
            runtime.log_system_error(&app, error);
        }
    });
}

#[cfg(mobile)]
fn mobile_event(app: &AppHandle, event: mobile::MobileEvent) {
    let Some(runtime) = app.try_state::<Runtime>() else { return; };
    let runtime = runtime.inner().clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        use mobile::MobileEvent::*;
        let result = match event {
            Connect => runtime.connect(&app, false).await,
            Logout => runtime.disconnect(&app).await,
            Resume => runtime.trigger(&app, Trigger::Wake).await,
            NetworkChanged => runtime.trigger(&app, Trigger::Network).await,
            #[cfg(target_os = "android")]
            ServiceStopped => runtime.service_stopped(&app).await,
            #[allow(unreachable_patterns)]
            _ => Ok(()),
        };
        if let Err(error) = result {
            runtime.log_system_error(&app, error);
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, _, _| { let _ = show_main(app); }))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--autostart"])));
    let builder = builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_notification::init());
    #[cfg(mobile)]
    let builder = builder.plugin(mobile::init(mobile_event));
    builder
        .invoke_handler(tauri::generate_handler![snapshot, window_ready, connect, probe, disconnect,
            save_account, select_account, delete_account, save_settings, import_cli, export_cli,
            sessions, end_session, end_all_sessions, set_mac_auth, diagnostics, proxy_rules, copy_text])
        .setup(|app| {
            #[cfg(desktop)]
            let store = Store::open(Store::default_dir()?)?;
            #[cfg(mobile)]
            let store = Store::open(app.path().app_config_dir()?)?;
            let runtime = Runtime::new(store);
            app.manage(runtime.clone());
            #[cfg(desktop)]
            desktop::init(app.handle())?;
            #[cfg(target_os = "android")]
            {
                use tauri::Listener;
                let handle = app.handle().clone();
                app.listen("srun:mobile-error", move |event| {
                    handle.state::<Runtime>().log_system_error(&handle, event.payload());
                });
                platform::start_service_sync(app.handle(), &runtime);
            }
            runtime.start(app.handle().clone());
            let handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                for url in event.urls() { link(&handle, &url); }
            });
            if let Ok(Some(urls)) = app.deep_link().get_current() {
                for url in urls { link(app.handle(), &url); }
            }
            #[cfg(desktop)]
            let hidden = runtime.settings().start_hidden && std::env::args_os().any(|arg| arg == "--autostart");
            #[cfg(mobile)]
            let hidden = false;
            if !hidden {
                show_main(app.handle()).map_err(std::io::Error::other)?;
            } else {
                spawn_trigger(app.handle(), Trigger::Poll);
            }
            Ok(())
        })
        .on_window_event(|_window, _event| {
            #[cfg(desktop)]
            if let tauri::WindowEvent::CloseRequested { api, .. } = _event {
                let runtime = _window.state::<Runtime>();
                if runtime.settings().close_to_tray {
                    api.prevent_close();
                    if let Err(error) = _window.destroy() {
                        runtime.log_system_error(_window.app_handle(), error);
                    }
                } else {
                    _window.app_handle().exit(0);
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("start NWAFU Srun")
        .run(|_app, event| match event {
            #[cfg(desktop)]
            RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => { let _ = show_main(_app); }
            _ => {}
        });
}
