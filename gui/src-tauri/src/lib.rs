#[cfg(desktop)]
mod desktop;
#[cfg(mobile)]
#[path = "../mobile/mod.rs"]
mod mobile;
mod platform;
mod runtime;

#[cfg(desktop)]
use std::sync::atomic::{AtomicBool, Ordering};

use nwafu_srun_core::{
    diagnostics::DiagnosticResult,
    keepalive::Trigger,
    srun::selfservice::{
        BillingOverview, BypassReport, HomeOverview, MacAuthOverview, ManualOpenResult,
        ProductTransferOverview, ProductTransferTargets, UsageAnalytics,
    },
    store::{Account, Settings, Store},
};
#[cfg(desktop)]
use tauri::{Emitter, RunEvent};
use tauri::{AppHandle, Manager, WebviewWindowBuilder};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_deep_link::DeepLinkExt;

use runtime::{display_error, spawn_trigger, Runtime, Sessions, Snapshot, UiResult};

#[cfg(desktop)]
static QUITTING: AtomicBool = AtomicBool::new(false);

#[cfg(desktop)]
pub fn request_quit(app: &AppHandle) {
    QUITTING.store(true, Ordering::SeqCst);
    app.exit(0);
}

#[tauri::command]
fn snapshot(runtime: tauri::State<'_, Runtime>) -> Snapshot {
    runtime.snapshot()
}

#[tauri::command]
fn window_ready(app: AppHandle) {
    #[cfg(target_os = "ios")]
    mobile::lock_ios_webview();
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
async fn save_account(
    app: AppHandle,
    runtime: tauri::State<'_, Runtime>,
    account: Account,
    password: Option<String>,
) -> UiResult {
    runtime
        .update_account(&app, |store| {
            store
                .save_account(account, password)
                .map(|_| ())
                .map_err(display_error)
        })
        .await
}

#[tauri::command]
async fn select_account(
    app: AppHandle,
    runtime: tauri::State<'_, Runtime>,
    id: String,
) -> UiResult {
    runtime
        .update_account(&app, |store| {
            store.select_account(&id).map_err(display_error)
        })
        .await
}

#[tauri::command]
async fn delete_account(
    app: AppHandle,
    runtime: tauri::State<'_, Runtime>,
    id: String,
) -> UiResult {
    runtime
        .update_account(&app, |store| {
            store.delete_account(&id).map_err(display_error)
        })
        .await
}

#[tauri::command]
async fn save_settings(
    app: AppHandle,
    runtime: tauri::State<'_, Runtime>,
    settings: Settings,
) -> UiResult {
    runtime.save_settings(&app, settings).await
}

#[tauri::command]
async fn import_cli(app: AppHandle, runtime: tauri::State<'_, Runtime>) -> UiResult {
    runtime
        .update_account(&app, |store| {
            store.import_cli().map(|_| ()).map_err(display_error)
        })
        .await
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
async fn end_session(
    app: AppHandle,
    runtime: tauri::State<'_, Runtime>,
    id: String,
) -> UiResult {
    runtime.end_session(&app, &id).await
}

#[tauri::command]
async fn end_all_sessions(app: AppHandle, runtime: tauri::State<'_, Runtime>) -> UiResult {
    runtime.end_all_sessions(&app).await
}

#[tauri::command]
async fn end_other_sessions(app: AppHandle, runtime: tauri::State<'_, Runtime>) -> UiResult<usize> {
    runtime.end_other_sessions(&app).await
}

#[tauri::command]
async fn bypass(
    app: AppHandle,
    runtime: tauri::State<'_, Runtime>,
    all: bool,
) -> UiResult<BypassReport> {
    runtime.bypass(&app, all).await
}

#[tauri::command]
async fn set_mac_auth(
    app: AppHandle,
    runtime: tauri::State<'_, Runtime>,
    enabled: bool,
) -> UiResult {
    runtime.set_mac_auth(&app, enabled).await
}

#[tauri::command]
async fn unbind_mac_auth(
    app: AppHandle,
    runtime: tauri::State<'_, Runtime>,
    mac: String,
) -> UiResult {
    runtime.unbind_mac_auth(&app, &mac).await
}

#[tauri::command]
async fn selfservice_home(runtime: tauri::State<'_, Runtime>) -> UiResult<HomeOverview> {
    runtime.selfservice_home().await
}

#[tauri::command]
async fn selfservice_manual_open(
    app: AppHandle,
    runtime: tauri::State<'_, Runtime>,
) -> UiResult<ManualOpenResult> {
    runtime.selfservice_manual_open(&app).await
}

#[tauri::command]
async fn mac_auth_toggle_global(
    app: AppHandle,
    runtime: tauri::State<'_, Runtime>,
) -> UiResult<MacAuthOverview> {
    runtime.mac_auth_toggle_global(&app).await
}

#[tauri::command]
async fn mac_auth_add(
    app: AppHandle,
    runtime: tauri::State<'_, Runtime>,
    mac: String,
    remark: String,
) -> UiResult<MacAuthOverview> {
    runtime.mac_auth_add(&app, &mac, &remark).await
}

#[tauri::command(rename_all = "snake_case")]
async fn mac_auth_update_remark(
    app: AppHandle,
    runtime: tauri::State<'_, Runtime>,
    mac: String,
    remark: String,
    editable_key: Option<String>,
    editable_index: Option<String>,
) -> UiResult<MacAuthOverview> {
    runtime
        .mac_auth_update_remark(
            &app,
            &mac,
            &remark,
            editable_key.as_deref(),
            editable_index.as_deref(),
        )
        .await
}

#[tauri::command]
async fn selfservice_products(
    runtime: tauri::State<'_, Runtime>,
) -> UiResult<ProductTransferOverview> {
    runtime.selfservice_products().await
}

#[tauri::command(rename_all = "snake_case")]
async fn selfservice_product_targets(
    runtime: tauri::State<'_, Runtime>,
    src_id: String,
) -> UiResult<ProductTransferTargets> {
    runtime.selfservice_product_targets(&src_id).await
}

#[tauri::command(rename_all = "snake_case")]
async fn selfservice_change_product(
    app: AppHandle,
    runtime: tauri::State<'_, Runtime>,
    src_id: String,
    dst_id: String,
    change_type: String,
) -> UiResult {
    runtime
        .selfservice_change_product(&app, &src_id, &dst_id, &change_type)
        .await
}

#[tauri::command]
async fn selfservice_usage(
    runtime: tauri::State<'_, Runtime>,
    days: u32,
) -> UiResult<UsageAnalytics> {
    runtime.selfservice_usage(days).await
}

#[tauri::command]
async fn selfservice_billing(runtime: tauri::State<'_, Runtime>) -> UiResult<BillingOverview> {
    runtime.selfservice_billing().await
}

#[tauri::command]
async fn diagnostics(runtime: tauri::State<'_, Runtime>) -> UiResult<Vec<DiagnosticResult>> {
    Ok(runtime.diagnostics().await)
}

#[tauri::command]
fn proxy_rules(runtime: tauri::State<'_, Runtime>, client: String) -> UiResult<String> {
    runtime.proxy_rules(&client)
}

#[tauri::command]
fn clear_logs(app: AppHandle, runtime: tauri::State<'_, Runtime>) {
    runtime.clear_logs(&app);
}

#[tauri::command]
async fn copy_text(app: AppHandle, text: String) -> UiResult {
    app.clipboard().write_text(text).map_err(display_error)
}

#[cfg(target_os = "macos")]
fn set_macos_dock_visible(app: &AppHandle, visible: bool) {
    let policy = if visible {
        tauri::ActivationPolicy::Regular
    } else {
        tauri::ActivationPolicy::Accessory
    };
    let _ = app.set_activation_policy(policy);
}

fn show_main(app: &AppHandle) -> UiResult {
    #[cfg(desktop)]
    {
        show_main_page(app, None)
    }
    #[cfg(not(desktop))]
    {
        if let Some(window) = app.get_webview_window("main") {
            window.show().map_err(display_error)?;
            return window.set_focus().map_err(display_error);
        }
        let config = app
            .config()
            .app
            .windows
            .first()
            .expect("configured main window");
        let window = WebviewWindowBuilder::from_config(app, config)
            .and_then(WebviewWindowBuilder::build)
            .map_err(display_error)?;
        let _ = window.set_focus();
        Ok(())
    }
}

#[cfg(desktop)]
pub fn show_main_page(app: &AppHandle, page: Option<&str>) -> UiResult {
    let page = page.filter(|p| matches!(*p, "overview" | "sessions" | "diagnostics" | "settings"));
    #[cfg(target_os = "macos")]
    set_macos_dock_visible(app, true);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        window.show().map_err(display_error)?;
        #[cfg(target_os = "macos")]
        let _ = app.show();
        window.set_focus().map_err(display_error)?;
        if let Some(page) = page {
            let _ = app.emit("srun:navigate", page);
        }
        return Ok(());
    }
    let config = app
        .config()
        .app
        .windows
        .first()
        .expect("configured main window");
    let mut builder = WebviewWindowBuilder::from_config(app, config).map_err(display_error)?;
    if let Some(page) = page {
        builder = builder.initialization_script(&format!(
            "if (!window.location.hash) {{ window.location.hash = '#{page}'; }}"
        ));
    }
    let window = builder.build().map_err(display_error)?;
    #[cfg(target_os = "macos")]
    let _ = app.show();
    let _ = window.set_focus();
    Ok(())
}

fn link(app: &AppHandle, url: &tauri::Url) {
    if url.scheme() != "nwafu-srun"
        || !matches!(url.path(), "" | "/")
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return;
    }
    let Some(action @ ("connect" | "logout")) = url.host_str() else {
        return;
    };
    let logout = action == "logout";
    let Some(runtime) = app.try_state::<Runtime>() else {
        return;
    };
    let app = app.clone();
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn(async move {
        let result = if logout {
            runtime.disconnect(&app).await
        } else {
            runtime.connect(&app, false).await
        };
        if let Err(error) = result {
            runtime.log_system_error(&app, error);
        }
    });
}

#[cfg(mobile)]
fn mobile_event(app: &AppHandle, event: mobile::MobileEvent, done: Option<mobile::DoneCallback>) {
    let Some(runtime) = app.try_state::<Runtime>() else {
        if let Some(cb) = done {
            cb(false);
        }
        return;
    };
    let runtime = runtime.inner().clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        use mobile::MobileEvent::*;
        let result = match event {
            Connect => runtime.connect(&app, false).await,
            Logout => runtime.disconnect(&app).await,
            // Mobile foreground resume follows `authenticate_on_open` regardless of desktop wake_trigger.
            Resume => runtime.trigger(&app, Trigger::Open).await,
            NetworkChanged => runtime.trigger(&app, Trigger::Network).await,
            #[cfg(target_os = "android")]
            ServiceStopped => {
                runtime.service_stopped(&app);
                Ok(())
            }
            #[allow(unreachable_patterns)]
            _ => Ok(()),
        };
        let ok = result.is_ok();
        if let Err(error) = result {
            runtime.log_system_error(&app, error);
        }
        if let Some(cb) = done {
            cb(ok);
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if !args.iter().any(|arg| arg.starts_with("nwafu-srun://")) {
                let _ = show_main(app);
            }
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--autostart"]),
        ));
    let builder = builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_notification::init());
    #[cfg(mobile)]
    let builder = builder.plugin(mobile::init(mobile_event));
    builder
        .invoke_handler(tauri::generate_handler![
            snapshot,
            window_ready,
            connect,
            probe,
            disconnect,
            save_account,
            select_account,
            delete_account,
            save_settings,
            import_cli,
            export_cli,
            sessions,
            end_session,
            end_all_sessions,
            end_other_sessions,
            bypass,
            set_mac_auth,
            unbind_mac_auth,
            selfservice_home,
            selfservice_manual_open,
            mac_auth_toggle_global,
            mac_auth_add,
            mac_auth_update_remark,
            selfservice_products,
            selfservice_product_targets,
            selfservice_change_product,
            selfservice_usage,
            selfservice_billing,
            diagnostics,
            proxy_rules,
            clear_logs,
            copy_text
        ])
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
                    handle
                        .state::<Runtime>()
                        .log_system_error(&handle, event.payload());
                });
                mobile::start_android_bridge(app.handle());
                platform::start_service_sync(app.handle(), &runtime);
            }
            #[cfg(target_os = "ios")]
            mobile::activate_ios_callbacks(app.handle(), mobile_event);
            runtime.start(app.handle().clone());
            let handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                for url in event.urls() {
                    link(&handle, &url);
                }
            });
            if let Ok(Some(urls)) = app.deep_link().get_current() {
                for url in urls {
                    link(app.handle(), &url);
                }
            }
            #[cfg(desktop)]
            let hidden = runtime.settings().start_hidden
                && std::env::args_os().any(|arg| arg == "--autostart");
            #[cfg(mobile)]
            let hidden = false;
            if !hidden {
                show_main(app.handle()).map_err(std::io::Error::other)?;
            } else {
                #[cfg(target_os = "macos")]
                set_macos_dock_visible(app.handle(), false);
                spawn_trigger(app.handle(), Trigger::Open);
            }
            Ok(())
        })
        .on_window_event(|_window, _event| {
            #[cfg(desktop)]
            match _event {
                tauri::WindowEvent::CloseRequested { .. } => {
                    let runtime = _window.state::<Runtime>();
                    if !runtime.settings().close_to_tray {
                        request_quit(_window.app_handle());
                    }
                    // When close_to_tray is enabled, allowing CloseRequested to proceed naturally
                    // destroys the WebView cleanly without re-entrant teardown while RunEvent::ExitRequested
                    // keeps the resident Rust daemon & tray running.
                }
                #[cfg(target_os = "macos")]
                tauri::WindowEvent::Destroyed => {
                    let app = _window.app_handle().clone();
                    let dispatcher = app.clone();
                    let _ = dispatcher.run_on_main_thread(move || {
                        let close_to_tray = app
                            .try_state::<Runtime>()
                            .is_some_and(|r| r.settings().close_to_tray);
                        if close_to_tray
                            && !QUITTING.load(Ordering::SeqCst)
                            && app.webview_windows().is_empty()
                        {
                            set_macos_dock_visible(&app, false);
                        }
                    });
                }
                _ => {}
            }
        })
        .build(tauri::generate_context!())
        .expect("start NWAFU Srun")
        .run(|_app, event| match event {
            #[cfg(desktop)]
            RunEvent::ExitRequested { code: None, api, .. } => {
                let close_to_tray = _app
                    .try_state::<Runtime>()
                    .is_some_and(|r| r.settings().close_to_tray);
                if close_to_tray
                    && !QUITTING.load(Ordering::SeqCst)
                    && _app.webview_windows().is_empty()
                {
                    api.prevent_exit();
                    #[cfg(target_os = "macos")]
                    set_macos_dock_visible(_app, false);
                }
            }
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => {
                let _ = show_main(_app);
            }
            _ => {}
        });
}
