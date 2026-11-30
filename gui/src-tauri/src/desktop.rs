use std::time::{Duration, SystemTime};

use n0_watcher::Watcher;
use nwafu_srun_core::{
    keepalive::{State, Trigger},
    store::{should_show_balance, Settings},
};
use tauri::{
    image::Image,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::TrayIconBuilder,
    AppHandle, Manager,
};
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::runtime::{self, display_error, Runtime, UiResult, NETWORK_DEBOUNCE};

const TRAY: &str = "srun";

fn open_window(app: &AppHandle, page: Option<&str>) {
    if let Err(error) = crate::show_main_page(app, page) {
        if let Some(runtime) = app.try_state::<Runtime>() {
            runtime.log_system_error(app, &error);
            if runtime.settings().notification != "off" {
                crate::platform::notify(app, &display_error(error));
            }
        }
    }
}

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
                "open" => {
                    open_window(app, None);
                    return;
                }
                "open_balance" => {
                    open_window(app, Some("overview"));
                    return;
                }
                "open_sessions" => {
                    open_window(app, Some("sessions"));
                    return;
                }
                "open_diagnostics" => {
                    open_window(app, Some("diagnostics"));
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
                    "force_reconnect" => runtime.connect(&app, true).await,
                    "disconnect" => runtime.disconnect(&app).await,
                    "probe" => runtime.trigger(&app, Trigger::Manual).await,
                    "keepalive" => {
                        let mut settings = runtime.settings();
                        settings.keep_alive = !settings.keep_alive;
                        runtime.save_settings(&app, settings).await
                    }
                    "auth_on_open" => {
                        let mut settings = runtime.settings();
                        settings.authenticate_on_open = !settings.authenticate_on_open;
                        runtime.save_settings(&app, settings).await
                    }
                    "copy_ip" => {
                        let status = runtime.tray_status();
                        if let Some(ip) = status
                            .info
                            .filter(|_| status.state == State::Online)
                            .map(|i| i.ip.trim().to_owned())
                            .filter(|s| !s.is_empty())
                        {
                            app.clipboard().write_text(ip).map_err(display_error)
                        } else {
                            Ok(())
                        }
                    }
                    "copy_mac" => {
                        let status = runtime.tray_status();
                        if let Some(mac) = status
                            .info
                            .filter(|_| status.state == State::Online)
                            .map(|i| i.mac.trim().to_owned())
                            .filter(|s| !s.is_empty())
                        {
                            app.clipboard().write_text(mac).map_err(display_error)
                        } else {
                            Ok(())
                        }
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

fn format_compact_num(val: f64) -> String {
    let formatted = format!("{val:.2}");
    formatted
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

fn format_data_used(used_mb: f64) -> String {
    let val = if used_mb.is_finite() && used_mb >= 0.0 {
        used_mb
    } else {
        0.0
    };
    if val >= 1024.0 {
        format!("{} GB", format_compact_num(val / 1024.0))
    } else {
        format!("{} MB", format_compact_num(val))
    }
}

fn resolve_tray_title(
    settings: &Settings,
    balance_title: Option<String>,
    ip_title: Option<String>,
) -> Option<String> {
    match settings.tray_display.as_str() {
        "icon" => None,
        "ip" => ip_title,
        _ => balance_title,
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
    let active_username = live_info
        .as_ref()
        .map(|i| i.username.as_str())
        .filter(|u| !u.is_empty())
        .or_else(|| {
            active.and_then(|id| {
                config
                    .accounts
                    .iter()
                    .find(|a| a.id == id)
                    .map(|a| a.username.as_str())
            })
        })
        .unwrap_or("");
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

    if let Some(info) = live_info.as_ref() {
        let formatted_usage = format_data_used(info.used_mb);
        let usage_line = if zh {
            format!("已用流量：{formatted_usage}")
        } else {
            format!("Data used: {formatted_usage}")
        };
        menu.append(&MenuItem::with_id(
            app,
            "usage",
            &usage_line,
            false,
            None::<&str>,
        )?)?;
    }

    let live_balance = live_info
        .as_ref()
        .map(|i| i.balance.as_str())
        .filter(|s| {
            !s.is_empty()
                && should_show_balance(&config.settings, active_username, s, low_balance_cutoff)
        });
    let mut balance_title: Option<String> = None;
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
        balance_title = Some(if is_low {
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
        if let Some(raw_bal) = status.last_balance.as_deref().filter(|s| {
            !s.is_empty() && should_show_balance(&config.settings, active_username, s, true)
        }) {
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
    let ip_title = live_info
        .as_ref()
        .map(|i| i.ip.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let mac_value = live_info
        .as_ref()
        .map(|i| i.mac.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let tray_title = resolve_tray_title(&config.settings, balance_title, ip_title.clone());
    menu.append(&PredefinedMenuItem::separator(app)?)?;

    let connect = MenuItem::with_id(
        app,
        "connect",
        label("连接校园网", "Connect"),
        active.is_some() && !busy && !online,
        None::<&str>,
    )?;
    let force_reconnect = MenuItem::with_id(
        app,
        "force_reconnect",
        label("强制重连", "Force reconnect"),
        active.is_some() && !busy,
        None::<&str>,
    )?;
    let disconnect = MenuItem::with_id(
        app,
        "disconnect",
        label("断开连接", "Disconnect"),
        online && !busy,
        None::<&str>,
    )?;
    let probe = MenuItem::with_id(
        app,
        "probe",
        label("立即刷新状态", "Refresh status"),
        active.is_some() && !busy,
        None::<&str>,
    )?;
    menu.append(&connect)?;
    menu.append(&force_reconnect)?;
    menu.append(&disconnect)?;
    menu.append(&probe)?;

    menu.append(&PredefinedMenuItem::separator(app)?)?;
    let keepalive = CheckMenuItem::with_id(
        app,
        "keepalive",
        label("保持在线", "Keep connected"),
        true,
        config.settings.keep_alive,
        None::<&str>,
    )?;
    let auth_on_open = CheckMenuItem::with_id(
        app,
        "auth_on_open",
        label("打开时自动认证", "Authenticate on open"),
        true,
        config.settings.authenticate_on_open,
        None::<&str>,
    )?;
    menu.append(&keepalive)?;
    menu.append(&auth_on_open)?;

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
    if let Some(ip) = ip_title {
        let copy_ip_label = if zh {
            format!("复制 IP ({ip})")
        } else {
            format!("Copy IP ({ip})")
        };
        menu.append(&MenuItem::with_id(
            app,
            "copy_ip",
            &copy_ip_label,
            true,
            None::<&str>,
        )?)?;
    }
    if let Some(mac) = mac_value {
        let copy_mac_label = if zh {
            format!("复制 MAC ({mac})")
        } else {
            format!("Copy MAC ({mac})")
        };
        menu.append(&MenuItem::with_id(
            app,
            "copy_mac",
            &copy_mac_label,
            true,
            None::<&str>,
        )?)?;
    }
    menu.append(&MenuItem::with_id(
        app,
        "open",
        label("打开主界面", "Open NWAFU Srun"),
        true,
        None::<&str>,
    )?)?;
    menu.append(&MenuItem::with_id(
        app,
        "open_sessions",
        label("设备与自服务", "Devices & self-service"),
        true,
        None::<&str>,
    )?)?;
    menu.append(&MenuItem::with_id(
        app,
        "open_diagnostics",
        label("网络诊断", "Diagnostics"),
        true,
        None::<&str>,
    )?)?;

    menu.append(&PredefinedMenuItem::separator(app)?)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_title_honors_tray_display_and_balance_visibility() {
        let mut settings = Settings::default();
        // Paid account with balance_display = "auto" and tray_display = "balance".
        assert!(should_show_balance(&settings, "2024010001", "48.60", false));
        assert_eq!(
            resolve_tray_title(&settings, Some("¥48.60".into()), Some("10.1.2.3".into())),
            Some("¥48.60".into())
        );

        // 0-yuan account in "auto": balance is omitted (None), so tray_display="balance" becomes icon-only.
        assert!(!should_show_balance(&settings, "2024010001", "0.00", false));
        assert_eq!(
            resolve_tray_title(&settings, None, Some("10.1.2.3".into())),
            None
        );

        // tray_display = "ip" still displays IP even when balance is hidden.
        settings.tray_display = "ip".into();
        assert_eq!(
            resolve_tray_title(&settings, None, Some("10.1.2.3".into())),
            Some("10.1.2.3".into())
        );

        // tray_display = "icon" always suppresses menu bar title.
        settings.tray_display = "icon".into();
        assert_eq!(
            resolve_tray_title(&settings, Some("¥48.60".into()), Some("10.1.2.3".into())),
            None
        );
    }

    #[test]
    fn format_data_used_formats_mb_and_gb_cleanly() {
        assert_eq!(format_data_used(0.0), "0 MB");
        assert_eq!(format_data_used(-5.0), "0 MB");
        assert_eq!(format_data_used(f64::NAN), "0 MB");
        assert_eq!(format_data_used(512.0), "512 MB");
        assert_eq!(format_data_used(128.5), "128.5 MB");
        assert_eq!(format_data_used(1024.0), "1 GB");
        assert_eq!(format_data_used(18.5 * 1024.0), "18.5 GB");
    }
}
