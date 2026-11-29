use std::time::{Duration, SystemTime};

use n0_watcher::Watcher;
use nwafu_srun_core::keepalive::{State, Trigger};
use tauri::{
    image::Image,
    menu::{CheckMenuItem, Menu, MenuItem, Submenu},
    tray::TrayIconBuilder,
    AppHandle, Manager,
};

use crate::runtime::{self, display_error, Runtime, UiResult, NETWORK_DEBOUNCE};

const TRAY: &str = "srun";

pub fn init(app: &AppHandle) -> tauri::Result<()> {
    let runtime = app.state::<Runtime>();
    let (menu, tooltip, state) = menu(app, &runtime)?;
    TrayIconBuilder::with_id(TRAY)
        .icon(icon(state))
        .tooltip(tooltip)
        .menu(&menu)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            match id {
                "open" => {
                    if let Err(error) = crate::show_main(app) {
                        crate::platform::notify(app, &display_error(error));
                    }
                    return;
                }
                "quit" => { app.exit(0); return; }
                _ => {}
            }
            let Some(runtime) = app.try_state::<Runtime>() else { return; };
            let runtime = runtime.inner().clone();
            let app = app.clone();
            let id = id.to_owned();
            tauri::async_runtime::spawn(async move {
                let result = match id.as_str() {
                    "connect" => runtime.connect(&app, false).await,
                    "disconnect" => runtime.disconnect(&app).await,
                    "keepalive" => {
                        let mut settings = runtime.settings();
                        settings.keep_alive = !settings.keep_alive;
                        runtime.save_settings(&app, settings).await
                    }
                    id if id.starts_with("account:") => {
                        runtime.update_account(&app, |store| store.select_account(&id[8..]).map_err(display_error)).await
                    }
                    _ => Ok(()),
                };
                if let Err(error) = result {
                    crate::platform::notify(&app, &error);
                }
            });
        })
        .build(app)?;
    watch_network(app.clone());
    watch_wake(app.clone());
    Ok(())
}

pub fn set_autostart(app: &AppHandle, enabled: bool) -> UiResult {
    use tauri_plugin_autostart::ManagerExt;
    let manager = app.autolaunch();
    if enabled { manager.enable() } else { manager.disable() }.map_err(display_error)
}

pub fn refresh(app: &AppHandle) {
    let app = app.clone();
    let dispatcher = app.clone();
    let _ = dispatcher.run_on_main_thread(move || {
        let (Some(tray), Some(runtime)) = (app.tray_by_id(TRAY), app.try_state::<Runtime>()) else { return; };
        if let Ok((menu, tooltip, state)) = menu(&app, &runtime) {
            let _ = tray.set_menu(Some(menu));
            let _ = tray.set_tooltip(Some(tooltip));
            let _ = tray.set_icon(Some(icon(state)));
        }
    });
}

fn menu(app: &AppHandle, runtime: &Runtime) -> tauri::Result<(Menu<tauri::Wry>, String, State)> {
    let (state, info, config) = runtime.tray_status();
    let zh = config.settings.locale == "zh-CN";
    let label = |cn, en| if zh { cn } else { en };
    let menu = Menu::new(app)?;
    let title = runtime::state_message(state, zh);
    let online = state == State::Online;
    let busy = matches!(state, State::Probing | State::Reconnecting);
    let active = config.active_id.as_deref();
    menu.append(&MenuItem::with_id(app, "status", title, false, None::<&str>)?)?;
    if let Some(info) = info.filter(|_| online) {
        menu.append(&MenuItem::with_id(app, "ip", info.ip, false, None::<&str>)?)?;
        menu.append(&MenuItem::with_id(app, "balance", format!("¥{}", info.balance), false, None::<&str>)?)?;
    }
    let connect = MenuItem::with_id(app, "connect", label("连接", "Connect"), active.is_some() && !busy && !online, None::<&str>)?;
    let disconnect = MenuItem::with_id(app, "disconnect", label("断开", "Disconnect"), online && !busy, None::<&str>)?;
    let keepalive = CheckMenuItem::with_id(app, "keepalive", label("自动保活", "Keep alive"), true, config.settings.keep_alive, None::<&str>)?;
    menu.append(&connect)?;
    menu.append(&disconnect)?;
    menu.append(&keepalive)?;
    if config.accounts.len() > 1 {
        let accounts = Submenu::new(app, label("切换账号", "Switch account"), !busy)?;
        for account in config.accounts {
            accounts.append(&CheckMenuItem::with_id(app, format!("account:{}", account.id), account.name, true, active == Some(account.id.as_str()), None::<&str>)?)?;
        }
        menu.append(&accounts)?;
    }
    menu.append(&MenuItem::with_id(app, "open", label("打开 NWAFU Srun", "Open NWAFU Srun"), true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "quit", label("退出", "Quit"), true, None::<&str>)?)?;
    Ok((menu, format!("NWAFU Srun: {title}"), state))
}

fn icon(state: State) -> Image<'static> {
    const SIZE: u32 = 24;
    let color = match state {
        State::Online => [38, 166, 105],
        State::ProxyConflict | State::OffCampus | State::Probing | State::Reconnecting => [205, 132, 44],
        State::AuthFailed => [215, 76, 76],
        _ => [120, 129, 141],
    };
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 + 0.5 - 12.0;
            let dy = 18.0 - y as f32;
            let r = dx.hypot(dy);
            let coverage = if dy > 0.65 * dx.abs() {
                let arc = (r - 7.5).abs().min((r - 12.25).abs());
                (1.6 - arc).clamp(0.0, 1.0)
            } else { 0.0 };
            let alpha = ((2.2 - r).clamp(0.0, 1.0).max(coverage) * 255.0) as u8;
            rgba.extend_from_slice(&[color[0], color[1], color[2], alpha]);
        }
    }
    Image::new_owned(rgba, SIZE, SIZE)
}

fn watch_network(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let monitor = match netwatch::netmon::Monitor::new().await {
            Ok(monitor) => monitor,
            Err(error) => {
                app.state::<Runtime>().log_system_error(&app, error);
                return;
            }
        };
        let mut changes = monitor.interface_state();
        while changes.updated().await.is_ok() {
            tokio::time::sleep(NETWORK_DEBOUNCE).await;
            let _ = changes.get();
            let _ = app.state::<Runtime>().trigger(&app, Trigger::Network).await;
        }
    });
}

fn watch_wake(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        const INTERVAL: Duration = Duration::from_secs(5);
        let mut last = SystemTime::now();
        loop {
            tokio::time::sleep(INTERVAL).await;
            let now = SystemTime::now();
            if now.duration_since(last).is_ok_and(|elapsed| elapsed >= 2 * INTERVAL) {
                let _ = app.state::<Runtime>().trigger(&app, Trigger::Wake).await;
            }
            last = SystemTime::now();
        }
    });
}
