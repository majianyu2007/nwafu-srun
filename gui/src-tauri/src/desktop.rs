use std::time::{Duration, SystemTime};

use n0_watcher::Watcher;
use nwafu_srun_core::keepalive::{State, Trigger};
use tauri::{
    image::Image,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::TrayIconBuilder,
    AppHandle, Manager,
};

use crate::runtime::{self, display_error, Runtime, UiResult, NETWORK_DEBOUNCE};

const TRAY: &str = "srun";

pub fn init(app: &AppHandle) -> tauri::Result<()> {
    let runtime = app.state::<Runtime>();
    let (menu, tooltip, tray_title, state) = menu(app, &runtime)?;
    let builder = TrayIconBuilder::with_id(TRAY)
        .icon(icon(state))
        .tooltip(tooltip)
        .menu(&menu);
    #[cfg(target_os = "macos")]
    let builder = if let Some(ref title) = tray_title {
        builder.title(title)
    } else {
        builder
    };
    #[cfg(not(target_os = "macos"))]
    let _ = tray_title;
    builder
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            match id {
                "open" | "open_balance" => {
                    if let Err(error) = crate::show_main(app) {
                        if let Some(runtime) = app.try_state::<Runtime>() {
                            runtime.log_system_error(app, &error);
                            if runtime.settings().notification != "off" {
                                crate::platform::notify(app, &display_error(error));
                            }
                        }
                    }
                    return;
                }
                "quit" => {
                    crate::request_quit(app);
                    return;
                }
                _ => {}
            }
            let Some(runtime) = app.try_state::<Runtime>() else {
                return;
            };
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
                        runtime
                            .update_account(&app, |store| {
                                store.select_account(&id[8..]).map_err(display_error)
                            })
                            .await
                    }
                    _ => Ok(()),
                };
                if let Err(error) = result {
                    if runtime.settings().notification != "off" {
                        crate::platform::notify(&app, &error);
                    }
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
    if enabled {
        manager.enable()
    } else {
        manager.disable()
    }
    .map_err(display_error)
}

pub fn refresh(app: &AppHandle) {
    let app = app.clone();
    let dispatcher = app.clone();
    let _ = dispatcher.run_on_main_thread(move || {
        let (Some(tray), Some(runtime)) = (app.tray_by_id(TRAY), app.try_state::<Runtime>()) else {
            return;
        };
        if let Ok((menu, tooltip, tray_title, state)) = menu(&app, &runtime) {
            let _ = tray.set_menu(Some(menu));
            let _ = tray.set_tooltip(Some(tooltip));
            let _ = tray.set_icon(Some(icon(state)));
            #[cfg(target_os = "macos")]
            let _ = tray.set_title(tray_title.as_deref());
            #[cfg(not(target_os = "macos"))]
            let _ = tray_title;
        }
    });
}

fn format_cny(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.parse::<f64>() {
        Ok(val) if val.is_finite() => format!("¥{val:.2}"),
        _ => format!("¥{trimmed}"),
    }
}

fn menu(
    app: &AppHandle,
    runtime: &Runtime,
) -> tauri::Result<(Menu<tauri::Wry>, String, Option<String>, State)> {
    let status = runtime.tray_status();
    let state = status.state;
    let config = status.config;
    let zh = config.settings.locale == "zh-CN";
    let label = |cn, en| if zh { cn } else { en };
    let menu = Menu::new(app)?;
    let title = runtime::state_message(state, zh);
    let online = state == State::Online;
    let busy = matches!(state, State::Probing | State::Reconnecting);
    let active = config.active_id.as_deref();
    let threshold = config.settings.low_balance;
    let low_balance_cutoff = status.error_code.as_deref() == Some("LOW_BALANCE_DISCONNECTED");

    let live_info = status.info.filter(|_| online);
    let status_header = match live_info.as_ref().filter(|i| !i.ip.is_empty()) {
        Some(info) => format!("{title} · {}", info.ip),
        None => title.to_string(),
    };
    menu.append(&MenuItem::with_id(
        app,
        "status",
        &status_header,
        false,
        None::<&str>,
    )?)?;

    let live_balance = live_info
        .as_ref()
        .map(|i| i.balance.as_str())
        .filter(|s| !s.is_empty());
    let mut tray_title: Option<String> = None;
    let mut tooltip = format!("NWAFU Srun · {status_header}");

    if let Some(raw_bal) = live_balance {
        let cny = format_cny(raw_bal);
        let parsed = raw_bal.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        let is_low = threshold.is_some_and(|th| parsed.is_some_and(|v| v < th));
        let balance_line = if is_low {
            let th = threshold.unwrap_or_default();
            if zh {
                format!("余额：{cny}（低于阈值 ¥{th:.2}）")
            } else {
                format!("Balance: {cny} (below ¥{th:.2})")
            }
        } else if zh {
            format!("余额：{cny}")
        } else {
            format!("Balance: {cny}")
        };
        // Enabled item renders with full contrast on macOS Liquid Glass and opens Overview on click.
        menu.append(&MenuItem::with_id(
            app,
            "open_balance",
            &balance_line,
            true,
            None::<&str>,
        )?)?;
        tray_title = Some(if is_low {
            if zh {
                format!("{cny} 低")
            } else {
                format!("{cny} Low")
            }
        } else {
            cny.clone()
        });
        tooltip = format!("NWAFU Srun · {status_header} · {balance_line}");
    } else if low_balance_cutoff {
        if let Some(raw_bal) = status.last_balance.as_deref().filter(|s| !s.is_empty()) {
            let cny = format_cny(raw_bal);
            let balance_line = if zh {
                format!("余额：{cny}（低于阈值已断开）")
            } else {
                format!("Balance: {cny} (low balance cutoff)")
            };
            menu.append(&MenuItem::with_id(
                app,
                "open_balance",
                &balance_line,
                true,
                None::<&str>,
            )?)?;
            tooltip = format!("NWAFU Srun · {balance_line}");
        }
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;

    let connect = MenuItem::with_id(
        app,
        "connect",
        label("连接校园网", "Connect"),
        active.is_some() && !busy && !online,
        None::<&str>,
    )?;
    let disconnect = MenuItem::with_id(
        app,
        "disconnect",
        label("断开连接", "Disconnect"),
        online && !busy,
        None::<&str>,
    )?;
    let keepalive = CheckMenuItem::with_id(
        app,
        "keepalive",
        label("保持在线", "Keep connected"),
        true,
        config.settings.keep_alive,
        None::<&str>,
    )?;
    menu.append(&connect)?;
    menu.append(&disconnect)?;
    menu.append(&keepalive)?;

    if config.accounts.len() > 1 {
        let accounts = Submenu::new(app, label("切换账号", "Switch account"), !busy)?;
        for account in config.accounts {
            accounts.append(&CheckMenuItem::with_id(
                app,
                format!("account:{}", account.id),
                account.name,
                true,
                active == Some(account.id.as_str()),
                None::<&str>,
            )?)?;
        }
        menu.append(&accounts)?;
    }

    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(
        app,
        "open",
        label("打开主界面", "Open NWAFU Srun"),
        true,
        None::<&str>,
    )?)?;
    menu.append(&MenuItem::with_id(
        app,
        "quit",
        label("退出", "Quit"),
        true,
        None::<&str>,
    )?)?;
    Ok((menu, tooltip, tray_title, state))
}

fn icon(state: State) -> Image<'static> {
    const SIZE: u32 = 44;
    let color = match state {
        State::Online => [34, 160, 102],
        State::ProxyConflict | State::Probing | State::Reconnecting => [205, 132, 44],
        State::AuthFailed => [212, 72, 76],
        _ => [124, 133, 145],
    };
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 + 0.5 - 22.0;
            let dy = 33.0 - y as f32;
            let r = dx.hypot(dy);
            let coverage = if dy > 0.65 * dx.abs() {
                let arc = (r - 13.5).abs().min((r - 22.5).abs());
                (2.8 - arc).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let dot = (3.9 - r).clamp(0.0, 1.0);
            let alpha = (dot.max(coverage) * 255.0) as u8;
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
            // Trailing-edge debounce: wait until a burst of DHCP/link events settles.
            loop {
                tokio::select! {
                    res = changes.updated() => {
                        if res.is_err() {
                            return;
                        }
                    }
                    _ = tokio::time::sleep(NETWORK_DEBOUNCE) => {
                        let _ = changes.get();
                        break;
                    }
                }
            }
            let _ = app.state::<Runtime>().trigger(&app, Trigger::Network).await;
        }
    });
}

fn watch_wake(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        const INTERVAL: Duration = Duration::from_secs(15);
        let mut last = SystemTime::now();
        loop {
            tokio::time::sleep(INTERVAL).await;
            let now = SystemTime::now();
            let slept = now
                .duration_since(last)
                .is_ok_and(|elapsed| elapsed >= Duration::from_secs(35));
            last = now;
            if slept {
                let settings = app.state::<Runtime>().settings();
                if settings.keep_alive && settings.wake_trigger {
                    tokio::time::sleep(NETWORK_DEBOUNCE).await;
                    let _ = app.state::<Runtime>().trigger(&app, Trigger::Wake).await;
                }
            }
        }
    });
}
