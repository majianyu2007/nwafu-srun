use std::{
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use nwafu_srun_core::{
    diagnostics,
    keepalive::{Keepalive, ResultKind, State, Trigger},
    logs::{self, LogBuffer, LogEntry},
    srun::{BindOptions, LoginInfo, MacAuthEntry, SelfServiceClient, SessionInfo, SrunClient, SrunError},
    store::{Account, GuiConfig, Settings, Store},
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{Mutex as AsyncMutex, Notify};

pub type UiResult<T = ()> = Result<T, String>;

type Auth = (Account, Option<String>);

#[derive(Serialize)]
pub struct Snapshot {
    config: GuiConfig,
    state: &'static str,
    info: Option<LoginInfo>,
    logs: Vec<LogEntry>,
    can_import: bool,
    desktop: bool,
    error: Option<String>,
}

#[derive(Serialize)]
pub struct Sessions {
    sessions: Vec<SessionInfo>,
    macs: Vec<MacAuthEntry>,
}

struct Data {
    store: Store,
    machine: Keepalive,
    client: Option<SrunClient>,
    info: Option<LoginInfo>,
    logs: LogBuffer,
    error: Option<String>,
    balance_notice_day: Option<u64>,
    revision: u64,
}

impl Data {
    fn reset_account(&mut self) {
        self.machine = Keepalive::default();
        self.info = None;
        self.error = None;
        self.client = None;
        self.balance_notice_day = None;
        self.revision = self.revision.wrapping_add(1);
    }

    fn auth(&self) -> UiResult<Option<Auth>> {
        self.store.active_account().map(|account| {
            let password = self.store.password(&account.id).map_err(display_error)?;
            Ok((account.clone(), password))
        }).transpose()
    }
}

#[derive(Clone)]
pub struct Runtime(Arc<Inner>);

struct Inner {
    operation: AsyncMutex<()>,
    data: Mutex<Data>,
    reschedule: Notify,
}

impl Runtime {
    pub fn new(store: Store) -> Self {
        Self(Arc::new(Inner {
            operation: AsyncMutex::new(()),
            data: Mutex::new(Data {
                store,
                machine: Keepalive::default(),
                client: None,
                info: None,
                logs: LogBuffer::new(160),
                error: None,
                balance_notice_day: None,
                revision: 0,
            }),
            reschedule: Notify::new(),
        }))
    }

    pub fn settings(&self) -> Settings {
        self.0.data.lock().unwrap().store.config().settings.clone()
    }

    #[cfg(desktop)]
    pub fn tray_status(&self) -> (State, Option<LoginInfo>, GuiConfig) {
        let data = self.0.data.lock().unwrap();
        (data.machine.state(), data.info.clone(), data.store.config().clone())
    }

    #[cfg(target_os = "android")]
    pub fn service_status(&self) -> (bool, &'static str) {
        let data = self.0.data.lock().unwrap();
        let enabled = data.store.config().settings.keep_alive && data.store.active_account().is_some();
        (enabled, data.machine.state().key())
    }

    pub fn log_system_error(&self, app: &AppHandle, error: impl std::fmt::Display) {
        self.0.data.lock().unwrap().logs.push("error", &display_error(error));
        self.publish(app);
    }

    pub fn snapshot(&self) -> Snapshot {
        let data = self.0.data.lock().unwrap();
        Snapshot {
            config: data.store.config().clone(),
            state: data.machine.state().key(),
            info: data.info.clone(),
            logs: data.logs.snapshot(),
            can_import: data.store.can_import(),
            desktop: cfg!(desktop),
            error: data.error.clone(),
        }
    }

    pub fn changed(&self, app: &AppHandle) {
        self.0.reschedule.notify_one();
        self.publish(app);
    }

    fn publish(&self, app: &AppHandle) {
        let _ = app.emit("srun:changed", ());
        crate::platform::publish(app, self);
    }

    pub fn start(&self, app: AppHandle) {
        let runtime = self.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                let (delay, revision) = {
                    let data = runtime.0.data.lock().unwrap();
                    let settings = &data.store.config().settings;
                    let delay = if settings.keep_alive && data.store.active_account().is_some() {
                        data.machine.next_delay(settings.poll_secs, settings.retries, &settings.off_campus)
                    } else {
                        None
                    };
                    (delay, data.revision)
                };
                match delay {
                    Some(delay) => tokio::select! {
                        _ = runtime.0.reschedule.notified() => {},
                        _ = tokio::time::sleep(delay) => {
                            let _ = runtime.check(&app, Trigger::Poll, false, false, Some(revision)).await;
                        },
                    },
                    None => runtime.0.reschedule.notified().await,
                }
            }
        });
    }

    pub async fn trigger(&self, app: &AppHandle, trigger: Trigger) -> UiResult {
        self.check(app, trigger, false, false, None).await
    }

    pub async fn connect(&self, app: &AppHandle, force: bool) -> UiResult {
        self.check(app, Trigger::Manual, true, force, None).await
    }

    async fn check(&self, app: &AppHandle, trigger: Trigger, manual_auth: bool, force: bool, revision: Option<u64>) -> UiResult {
        let _operation = self.0.operation.lock().await;
        let (account, client, authenticate, status_only, paused) = {
            let mut data = self.0.data.lock().unwrap();
            if revision.is_some_and(|revision| revision != data.revision) {
                return Ok(());
            }
            let settings = &data.store.config().settings;
            let authenticate = match trigger {
                Trigger::Manual => manual_auth,
                Trigger::Open => settings.authenticate_on_open || settings.keep_alive,
                Trigger::Poll => settings.keep_alive,
                Trigger::Network if settings.keep_alive && settings.network_trigger => true,
                Trigger::Wake if (settings.keep_alive || (cfg!(mobile) && settings.authenticate_on_open)) && settings.wake_trigger => true,
                Trigger::Network | Trigger::Wake => return Ok(()),
            };
            if trigger == Trigger::Poll && !authenticate {
                return Ok(());
            }
            let Some(account) = data.store.active_account().cloned() else {
                return if manual_auth { Err("No account selected".into()) } else { Ok(()) };
            };
            let status_only = trigger == Trigger::Manual && !manual_auth;
            let paused = status_only && matches!(data.machine.state(), State::Paused | State::AuthFailed);
            if !paused && !data.machine.allows(trigger) {
                return Ok(());
            }
            if matches!(trigger, Trigger::Network | Trigger::Wake | Trigger::Open) || status_only {
                data.client = None;
            }
            let client = match data.client.take() {
                Some(client) => Ok(client),
                None => {
                    let password = data.store.password(&account.id).map_err(display_error)?;
                    Self::portal(&account, password)
                }
            };
            if manual_auth && client.as_ref().is_ok_and(|client| client.password.is_empty()) {
                return Err("Missing account password".into());
            }
            if !paused {
                data.machine.begin(trigger);
            }
            data.error = None;
            (account, client, authenticate, status_only, paused)
        };
        self.publish(app);
        let (client, result) = match client {
            Err(error) => (None, Err(error)),
            Ok(mut client) => {
                let status = client.get_login_info().await;
                let result = match status {
                    Ok(info) if info.username != account.username => {
                        Err(SrunError::Internal("This device is signed in with a different account".into()))
                    }
                    Ok(info) if !authenticate || !(force || account.force && manual_auth) => Ok(info),
                    Ok(_) => {
                        self.reconnecting(app);
                        match client.log_out(false).await {
                            Ok(()) => client.log_in().await,
                            Err(error) => Err(error),
                        }
                    }
                    Err(SrunError::NotOnline(_)) if authenticate && !client.password.is_empty() => {
                        self.reconnecting(app);
                        client.log_in().await
                    }
                    other => other,
                };
                (Some(client), result)
            }
        };
        let mut data = self.0.data.lock().unwrap();
        let kind = match &result {
            Ok(_) => ResultKind::Online,
            Err(SrunError::NotOnline(_)) => ResultKind::Offline,
            Err(error) if error.is_proxy_conflict() => ResultKind::ProxyConflict,
            Err(SrunError::PortalUnreachable(_)) => ResultKind::Unreachable,
            Err(SrunError::AuthFailed(_)) => ResultKind::BadCredentials,
            Err(_) => ResultKind::Failed,
        };
        if !matches!(kind, ResultKind::Unreachable | ResultKind::ProxyConflict) {
            data.client = client;
        }
        let changed = !paused && data.machine.settled(kind);
        let settings = &data.store.config().settings;
        let state = data.machine.state();
        let all = settings.notification == "all";
        let notify = settings.notification != "off";
        let zh = settings.locale == "zh-CN";
        let balance = settings.low_balance.and_then(|threshold| {
            result.as_ref().ok().and_then(|info| info.balance_f64()).filter(|balance| *balance < threshold)
        });
        let (error, response) = match result {
            Ok(info) => {
                data.info = Some(info);
                (None, Ok(()))
            }
            Err(SrunError::NotOnline(_)) if !manual_auth => {
                data.info = None;
                (None, Ok(()))
            }
            Err(err) => {
                data.info = None;
                let message = logs::redact_with_secrets(&err.to_string(), &[
                    data.client.as_ref().map_or("", |client| client.password.as_str()),
                ]);
                if changed || trigger == Trigger::Manual {
                    data.logs.push("error", &message);
                }
                let visible = (state != State::OffCampus || trigger == Trigger::Manual).then(|| message.clone());
                (visible, Err(message))
            }
        };
        data.error = error;
        if changed {
            data.logs.push(if status_only { "status" } else { "keepalive" }, state.key());
        }
        let day = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / 86_400;
        let low_balance = notify && balance.is_some() && data.balance_notice_day != Some(day);
        if low_balance {
            data.balance_notice_day = Some(day);
        }
        drop(data);
        self.changed(app);
        if notify && changed && (all || matches!(state, State::AuthFailed | State::ProxyConflict)) {
            crate::platform::notify(app, state_message(state, zh));
        }
        if low_balance {
            crate::platform::notify(app, if zh { "校园网余额不足" } else { "Campus network balance is low" });
        }
        response
    }

    fn reconnecting(&self, app: &AppHandle) {
        self.0.data.lock().unwrap().machine.reconnecting();
        self.publish(app);
    }

    fn portal(account: &Account, password: Option<String>) -> Result<SrunClient, SrunError> {
        let mut client = SrunClient::new(&account.username, password.unwrap_or_default(), &account.acid, account.bind.clone())?;
        client.logout_mode.clone_from(&account.logout_mode);
        Ok(client)
    }

    fn require_auth(&self) -> UiResult<Auth> {
        self.0.data.lock().unwrap().auth()?.ok_or_else(|| "No account selected".into())
    }

    pub async fn disconnect(&self, app: &AppHandle) -> UiResult {
        let _operation = self.0.operation.lock().await;
        let (account, password) = self.require_auth()?;
        let cached = self.0.data.lock().unwrap().client.take();
        let mut portal = match cached {
            Some(client) => client,
            None => Self::portal(&account, password).map_err(display_error)?,
        };
        let status = portal.get_login_info().await;
        match &status {
            Ok(info) if info.username == account.username => portal.log_out(false).await.map_err(display_error)?,
            Ok(_) => return Err("This device is signed in with a different account".into()),
            Err(SrunError::NotOnline(_)) => {},
            Err(_) => return Err(display_error(status.unwrap_err())),
        }
        {
            let mut data = self.0.data.lock().unwrap();
            let pause = data.store.config().settings.pause_on_logout;
            data.machine.logged_out(pause);
            data.info = None;
            data.error = None;
            data.revision = data.revision.wrapping_add(1);
            data.logs.push("auth", "disconnected");
        }
        self.changed(app);
        Ok(())
    }

    async fn self_service(&self) -> UiResult<SelfServiceClient> {
        let (account, password) = self.require_auth()?;
        let password = password.ok_or_else(|| "Missing account password".to_string())?;
        let mut client = SelfServiceClient::new(account.bind).map_err(display_error)?;
        client.sso_login_with_password(&account.username, &password).await
            .map_err(|error| logs::redact_with_secrets(&error.to_string(), &[&password]))?;
        Ok(client)
    }

    pub async fn sessions(&self) -> UiResult<Sessions> {
        let _operation = self.0.operation.lock().await;
        let client = self.self_service().await?;
        let (sessions, macs) = tokio::try_join!(client.list_sessions(), client.list_mac_auth()).map_err(display_error)?;
        Ok(Sessions { sessions, macs })
    }

    pub async fn end_session(&self, app: &AppHandle, id: &str) -> UiResult {
        let _operation = self.0.operation.lock().await;
        let client = self.self_service().await?;
        let session = client.list_sessions().await.map_err(display_error)?.into_iter().find(|s| s.id == id)
            .ok_or_else(|| "Session is no longer online".to_string())?;
        client.end_session(&session).await.map_err(display_error)?;
        let cleared = {
            let mut data = self.0.data.lock().unwrap();
            let own = data.info.as_ref().is_some_and(|info| !info.mac.is_empty() && info.mac == session.mac);
            if own {
                let pause = data.store.config().settings.pause_on_logout;
                data.machine.logged_out(pause);
                data.info = None;
                data.client = None;
                data.revision = data.revision.wrapping_add(1);
            }
            data.logs.push("auth", "session_ended");
            own
        };
        if cleared { self.changed(app); } else { self.publish(app); }
        Ok(())
    }

    pub async fn end_all_sessions(&self, app: &AppHandle) -> UiResult {
        let _operation = self.0.operation.lock().await;
        let client = self.self_service().await?;
        let count = client.end_all_sessions().await.map_err(display_error)?;
        if count > 0 {
            let mut data = self.0.data.lock().unwrap();
            let pause = data.store.config().settings.pause_on_logout;
            data.machine.logged_out(pause);
            data.info = None;
            data.client = None;
            data.revision = data.revision.wrapping_add(1);
            data.logs.push("auth", "sessions_ended");
        }
        self.changed(app);
        Ok(())
    }

    pub async fn set_mac_auth(&self, app: &AppHandle, enabled: bool) -> UiResult {
        let _operation = self.0.operation.lock().await;
        let (account, password) = self.require_auth()?;
        let password = password.ok_or_else(|| "Missing account password".to_string())?;
        let mut client = Self::portal(&account, Some(password)).map_err(display_error)?;
        let info = client.get_login_info().await.map_err(display_error)?;
        if info.username != account.username {
            return Err("This device is signed in with a different account".into());
        }
        if enabled { client.bind_mac_auth("NWAFU Srun").await } else { client.unbind_mac_auth().await }.map_err(display_error)?;
        self.0.data.lock().unwrap().logs.push("auth", if enabled { "mac_bound" } else { "mac_unbound" });
        self.publish(app);
        Ok(())
    }

    pub async fn update_account(&self, app: &AppHandle, update: impl FnOnce(&mut Store) -> UiResult) -> UiResult {
        let _operation = self.0.operation.lock().await;
        let (sync_result, trigger) = {
            let mut data = self.0.data.lock().unwrap();
            update(&mut data.store)?;
            data.reset_account();
            let trigger = if data.store.config().settings.keep_alive { Trigger::Poll } else { Trigger::Manual };
            (Self::sync_cli(&data.store), trigger)
        };
        self.changed(app);
        spawn_trigger(app, trigger);
        if let Err(error) = sync_result {
            self.log_system_error(app, error);
        }
        Ok(())
    }

    fn sync_cli(store: &Store) -> UiResult {
        if store.config().settings.auto_sync_cli && store.active_account().is_some() {
            store.export_cli().map_err(display_error)?;
        }
        Ok(())
    }

    pub async fn save_settings(&self, app: &AppHandle, settings: Settings) -> UiResult {
        let previous = {
            let _operation = self.0.operation.lock().await;
            let mut data = self.0.data.lock().unwrap();
            let previous = data.store.config().settings.clone();
            crate::platform::set_autostart(app, &previous, &settings)?;
            if let Err(error) = data.store.save_settings(settings.clone()) {
                let _ = crate::platform::set_autostart(app, &settings, &previous);
                return Err(display_error(error));
            }
            data.revision = data.revision.wrapping_add(1);
            previous
        };
        self.changed(app);
        if previous.keep_alive != settings.keep_alive && settings.keep_alive {
            let runtime = self.clone();
            let app = app.clone();
            tauri::async_runtime::spawn(async move { let _ = runtime.trigger(&app, Trigger::Poll).await; });
        }
        if !previous.auto_sync_cli && settings.auto_sync_cli {
            let result = Self::sync_cli(&self.0.data.lock().unwrap().store);
            if let Err(error) = result {
                self.log_system_error(app, error);
            }
        }
        Ok(())
    }

    pub fn export_cli(&self) -> UiResult {
        self.0.data.lock().unwrap().store.export_cli().map(|_| ()).map_err(display_error)
    }

    pub async fn diagnostics(&self) -> Vec<diagnostics::DiagnosticResult> {
        let bind = self.0.data.lock().unwrap().store.active_account().map(|account| account.bind.clone()).unwrap_or_else(BindOptions::default);
        diagnostics::run(&bind).await
    }

    #[cfg(target_os = "android")]
    pub async fn service_stopped(&self, app: &AppHandle) -> UiResult {
        let mut settings = self.settings();
        settings.keep_alive = false;
        self.save_settings(app, settings).await
    }
}

pub fn display_error(error: impl std::fmt::Display) -> String {
    logs::redact(&error.to_string())
}

pub fn state_message(state: State, zh: bool) -> &'static str {
    match (state, zh) {
        (State::Stopped, true) => "未连接",
        (State::Probing, true) => "正在检查",
        (State::Online, true) => "已连接",
        (State::Offline, true) => "已断开",
        (State::Reconnecting, true) => "正在连接",
        (State::OffCampus, true) => "不在校园网",
        (State::ProxyConflict, true) => "代理冲突",
        (State::AuthFailed, true) => "认证失败",
        (State::Paused, true) => "保活已暂停",
        (State::Stopped, false) => "Not connected",
        (State::Probing, false) => "Checking connection",
        (State::Online, false) => "Connected",
        (State::Offline, false) => "Disconnected",
        (State::Reconnecting, false) => "Connecting",
        (State::OffCampus, false) => "Off campus",
        (State::ProxyConflict, false) => "Proxy conflict",
        (State::AuthFailed, false) => "Authentication failed",
        (State::Paused, false) => "Keep-alive paused",
    }
}

pub fn spawn_trigger(app: &AppHandle, trigger: Trigger) {
    let app = app.clone();
    let runtime = app.state::<Runtime>().inner().clone();
    tauri::async_runtime::spawn(async move { let _ = runtime.trigger(&app, trigger).await; });
}

pub const NETWORK_DEBOUNCE: Duration = Duration::from_millis(2500);
