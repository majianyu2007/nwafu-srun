use std::{
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use nwafu_srun_core::{
    diagnostics,
    keepalive::{Keepalive, ResultKind, State, Trigger},
    logs::{self, LogBuffer, LogEntry},
    srun::{
        bind::NetworkOptions,
        errors::ErrorFeedback,
        mac_equal,
        selfservice::{
            BillingOverview, BypassReport, HomeOverview, MacAuthOverview, ManualOpenResult,
            ProductTransferOverview, ProductTransferTargets, UsageAnalytics,
        },
        BindOptions, LoginInfo, MacAuthEntry, SelfServiceClient, SessionInfo, SrunClient,
        SrunError,
    },
    store::{default_device_remark, Account, GuiConfig, Settings, Store},
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{watch, Mutex as AsyncMutex, Notify};

pub type UiResult<T = ()> = Result<T, String>;

type Auth = (Account, Option<String>);

#[derive(Serialize)]
pub struct Snapshot {
    config: GuiConfig,
    state: &'static str,
    info: Option<LoginInfo>,
    last_balance: Option<String>,
    logs: Vec<LogEntry>,
    can_import: bool,
    desktop: bool,
    device_name: String,
    error: Option<String>,
    error_feedback: Option<ErrorFeedback>,
}

#[cfg(desktop)]
pub struct TrayStatus {
    pub state: State,
    pub info: Option<LoginInfo>,
    pub last_balance: Option<String>,
    pub error_code: Option<String>,
    pub config: GuiConfig,
}

#[derive(Serialize)]
pub struct Sessions {
    sessions: Vec<SessionInfo>,
    macs: Vec<MacAuthEntry>,
}

enum CheckOutcome {
    Online(LoginInfo),
    LowBalanceDisconnected {
        info: LoginInfo,
        balance: f64,
        threshold: f64,
    },
    LowBalanceLogoutFailed {
        info: LoginInfo,
        balance: f64,
        threshold: f64,
        error: SrunError,
    },
    Err(SrunError),
}

struct Data {
    store: Store,
    machine: Keepalive,
    client: Option<SrunClient>,
    info: Option<LoginInfo>,
    last_balance: Option<String>,
    logs: LogBuffer,
    error: Option<String>,
    error_feedback: Option<ErrorFeedback>,
    balance_notice_day: Option<u64>,
    revision: u64,
}

impl Data {
    fn reset_account(&mut self) {
        self.machine = Keepalive::default();
        self.info = None;
        self.last_balance = None;
        self.error = None;
        self.error_feedback = None;
        self.client = None;
        self.balance_notice_day = None;
        self.revision = self.revision.wrapping_add(1);
    }

    fn auth(&self) -> UiResult<Option<Auth>> {
        self.store
            .active_account()
            .map(|account| {
                let password = self.store.password(&account.id).map_err(display_error)?;
                Ok((account.clone(), password))
            })
            .transpose()
    }
}

#[derive(Clone)]
pub struct Runtime(Arc<Inner>);

struct Inner {
    operation: AsyncMutex<()>,
    data: Mutex<Data>,
    reschedule: Notify,
    cancel: watch::Sender<u64>,
}

impl Runtime {
    pub fn new(store: Store) -> Self {
        let (cancel, _) = watch::channel(0u64);
        Self(Arc::new(Inner {
            operation: AsyncMutex::new(()),
            data: Mutex::new(Data {
                store,
                machine: Keepalive::default(),
                client: None,
                info: None,
                last_balance: None,
                logs: LogBuffer::new(200),
                error: None,
                error_feedback: None,
                balance_notice_day: None,
                revision: 0,
            }),
            reschedule: Notify::new(),
            cancel,
        }))
    }

    fn bump_cancel(&self) {
        self.0.cancel.send_modify(|gen| *gen = gen.wrapping_add(1));
    }

    pub fn settings(&self) -> Settings {
        self.0
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .store
            .config()
            .settings
            .clone()
    }

    #[cfg(desktop)]
    pub fn tray_status(&self) -> TrayStatus {
        let data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
        TrayStatus {
            state: data.machine.state(),
            info: data.info.clone(),
            last_balance: data.last_balance.clone(),
            error_code: data.error_feedback.as_ref().map(|fb| fb.code.clone()),
            config: data.store.config().clone(),
        }
    }

    #[cfg(target_os = "android")]
    pub fn service_status(&self) -> (bool, &'static str, String, String, String) {
        let data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
        let enabled =
            data.store.config().settings.keep_alive && data.store.active_account().is_some();
        let state = data.machine.state().key();
        let ip = data
            .info
            .as_ref()
            .map(|i| i.ip.clone())
            .unwrap_or_default();
        let username = data
            .info
            .as_ref()
            .map(|i| i.username.as_str())
            .filter(|u| !u.is_empty())
            .or_else(|| data.store.active_account().map(|a| a.username.as_str()))
            .unwrap_or("");
        let low_balance_cutoff = data
            .error_feedback
            .as_ref()
            .is_some_and(|fb| fb.code == "LOW_BALANCE_DISCONNECTED");
        let balance = data
            .info
            .as_ref()
            .map(|i| i.balance.as_str())
            .filter(|s| {
                !s.is_empty()
                    && nwafu_srun_core::store::should_show_balance(
                        &data.store.config().settings,
                        username,
                        s,
                        low_balance_cutoff,
                    )
            })
            .map(str::to_owned)
            .unwrap_or_default();
        let locale = data.store.config().settings.locale.clone();
        (enabled, state, ip, balance, locale)
    }

    pub fn log_system_error(&self, app: &AppHandle, error: impl std::fmt::Display) {
        self.0
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .logs
            .push("error", &display_error(error));
        self.publish(app);
    }

    #[cfg(target_os = "android")]
    pub fn log_warning(&self, app: &AppHandle, message: &str) {
        self.0
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .logs
            .push("warning", message);
        self.publish(app);
    }

    pub fn snapshot(&self) -> Snapshot {
        let data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
        Snapshot {
            config: data.store.config().clone(),
            state: data.machine.state().key(),
            info: data.info.clone(),
            last_balance: data.last_balance.clone(),
            logs: data.logs.snapshot(),
            can_import: data.store.can_import(),
            desktop: cfg!(desktop),
            device_name: default_device_remark(),
            error: data.error.clone(),
            error_feedback: data.error_feedback.clone(),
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
                    let data = runtime.0.data.lock().unwrap_or_else(|e| e.into_inner());
                    let settings = &data.store.config().settings;
                    let delay = if settings.keep_alive && data.store.active_account().is_some() {
                        data.machine.next_delay(
                            settings.poll_secs,
                            settings.retries,
                            &settings.off_campus,
                        )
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
        self.bump_cancel();
        self.check(app, Trigger::Manual, true, force, None).await
    }

    async fn check(
        &self,
        app: &AppHandle,
        trigger: Trigger,
        manual_auth: bool,
        force: bool,
        revision: Option<u64>,
    ) -> UiResult {
        let _operation = self.0.operation.lock().await;
        let (
            account,
            password_secret,
            client,
            authenticate,
            low_balance_cutoff,
            status_only,
            paused,
            start_revision,
            prev_machine,
            mut cancel_rx,
            cancel_gen,
        ) = {
            let mut data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
            if revision.is_some_and(|rev| rev != data.revision) {
                return Ok(());
            }
            let settings = &data.store.config().settings;
            let low_balance_cutoff = settings
                .disconnect_on_low_balance
                .then_some(settings.low_balance)
                .flatten();
            let authenticate = match trigger {
                Trigger::Manual => manual_auth,
                Trigger::Open => settings.authenticate_on_open || settings.keep_alive,
                Trigger::Poll => settings.keep_alive,
                Trigger::Network if settings.keep_alive && settings.network_trigger => true,
                Trigger::Wake if settings.keep_alive && settings.wake_trigger => true,
                Trigger::Network | Trigger::Wake => return Ok(()),
            };
            if trigger == Trigger::Poll && !authenticate {
                return Ok(());
            }
            let Some(account) = data.store.active_account().cloned() else {
                return if manual_auth {
                    Err("No account selected".into())
                } else {
                    Ok(())
                };
            };
            let status_only = trigger == Trigger::Manual && !manual_auth;
            let paused =
                status_only && matches!(data.machine.state(), State::Paused | State::AuthFailed);
            if !paused && !data.machine.allows(trigger) {
                return Ok(());
            }
            if matches!(trigger, Trigger::Network | Trigger::Wake | Trigger::Open) || status_only {
                data.client = None;
            }
            let password = data.store.password(&account.id).map_err(display_error)?;
            let password_secret = password.clone().unwrap_or_default();
            let net_opts = network_options(&data.store.config().settings);
            let client = match data.client.take() {
                Some(mut c) => {
                    c.password = password_secret.clone();
                    Ok(c)
                }
                None => Self::portal(&account, password, net_opts),
            };
            if manual_auth && password_secret.is_empty() {
                return Err("Missing account password".into());
            }
            let prev_machine = data.machine.clone();
            if !paused {
                data.machine.begin(trigger);
            }
            data.error = None;
            data.error_feedback = None;
            let cancel_rx = self.0.cancel.subscribe();
            let cancel_gen = *cancel_rx.borrow();
            (
                account,
                password_secret,
                client,
                authenticate,
                low_balance_cutoff,
                status_only,
                paused,
                data.revision,
                prev_machine,
                cancel_rx,
                cancel_gen,
            )
        };
        self.publish(app);

        let work = async {
            match client {
                Err(error) => (None, CheckOutcome::Err(error), None),
                Ok(mut client) => {
                    let status = client.get_login_info().await;
                    let should_force_relogin = force || (account.force && manual_auth);
                    let mut logged_in = false;
                    let result = match status {
                        Ok(info) if info.username != account.username => {
                            if authenticate && should_force_relogin {
                                self.reconnecting(app, start_revision);
                                let prev_user = client.username.clone();
                                if client.logout_mode == "portal" {
                                    client.username = info.username.clone();
                                }
                                // Quiet portal logout when switching away from a different username so we never
                                // send mismatched username+password to self-service SSO.
                                let out = client.log_out(client.logout_mode == "portal").await;
                                client.username = prev_user;
                                match out {
                                    Ok(()) => {
                                        if !client.timing.logout_settle.is_zero() {
                                            tokio::time::sleep(client.timing.logout_settle).await;
                                        }
                                        client.ip.clear();
                                        logged_in = true;
                                        client.log_in().await
                                    }
                                    Err(error) => Err(error),
                                }
                            } else {
                                Err(SrunError::Internal(
                                    "This device is signed in with a different account".into(),
                                ))
                            }
                        }
                        Ok(info) if !authenticate || !should_force_relogin => Ok(info),
                        Ok(_) => {
                            self.reconnecting(app, start_revision);
                            match client.log_out(false).await {
                                Ok(()) => {
                                    if !client.timing.logout_settle.is_zero() {
                                        tokio::time::sleep(client.timing.logout_settle).await;
                                    }
                                    client.ip.clear();
                                    logged_in = true;
                                    client.log_in().await
                                }
                                Err(error) => Err(error),
                            }
                        }
                        Err(SrunError::NotOnline(_))
                            if authenticate && !client.password.is_empty() =>
                        {
                            self.reconnecting(app, start_revision);
                            client.ip.clear();
                            logged_in = true;
                            client.log_in().await
                        }
                        other => other,
                    };
                    let outcome = match result {
                        Ok(info) => {
                            if let Some(threshold) = low_balance_cutoff {
                                if let Some(balance) = info.balance_f64().filter(|b| *b < threshold) {
                                    match client.log_out(false).await {
                                        Ok(()) => CheckOutcome::LowBalanceDisconnected {
                                            info,
                                            balance,
                                            threshold,
                                        },
                                        Err(error) => CheckOutcome::LowBalanceLogoutFailed {
                                            info,
                                            balance,
                                            threshold,
                                            error,
                                        },
                                    }
                                } else {
                                    CheckOutcome::Online(info)
                                }
                            } else {
                                CheckOutcome::Online(info)
                            }
                        }
                        Err(error) => CheckOutcome::Err(error),
                    };
                    let bypass = if logged_in && account.bypass && matches!(&outcome, CheckOutcome::Online(_)) {
                        Some(Self::bypass_account(&account, &mut client, account.all).await)
                    } else {
                        None
                    };
                    (Some(client), outcome, bypass)
                }
            }
        };

        let outcome = tokio::select! {
            _ = cancel_rx.wait_for(|v| *v != cancel_gen) => None,
            res = work => Some(res),
        };
        let restore_if_stuck = |data: &mut Data| {
            if matches!(data.machine.state(), State::Probing | State::Reconnecting) {
                data.machine = prev_machine.clone();
                if data.info.is_some() {
                    data.machine.reconcile_online();
                }
            }
        };
        let Some((client, result, bypass)) = outcome else {
            {
                let mut data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
                restore_if_stuck(&mut data);
            }
            self.publish(app);
            return Ok(());
        };

        let mut data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
        if data.revision != start_revision {
            restore_if_stuck(&mut data);
            drop(data);
            self.publish(app);
            return Ok(());
        }

        if let CheckOutcome::LowBalanceDisconnected {
            info,
            balance,
            threshold,
        } = result
        {
            data.client = client;
            data.info = None;
            data.last_balance = (!info.balance.is_empty())
                .then_some(info.balance)
                .or_else(|| Some(format!("{balance:.2}")));
            data.machine.logged_out(true);
            data.revision = data.revision.wrapping_add(1);
            let settings = &data.store.config().settings;
            let notify = settings.notification != "off";
            let zh = settings.locale == "zh-CN";
            let fb = ErrorFeedback {
                code: "LOW_BALANCE_DISCONNECTED".into(),
                message: format!("¥{balance:.2} < ¥{threshold:.2}"),
                hint_zh: format!(
                    "账户余额 ¥{balance:.2} 低于设定的断网阈值 ¥{threshold:.2}，已自动断开校园网并暂停保活。"
                ),
                hint_en: format!(
                    "Balance ¥{balance:.2} fell below threshold ¥{threshold:.2}; disconnected and paused keep-alive."
                ),
                is_proxy_conflict: false,
            };
            let notice = if zh {
                fb.hint_zh.clone()
            } else {
                fb.hint_en.clone()
            };
            data.error = Some(notice.clone());
            data.error_feedback = Some(fb);
            data.logs.push(
                "warning",
                &format!("low balance ¥{balance:.2} < ¥{threshold:.2}; auto-disconnected"),
            );
            drop(data);
            self.changed(app);
            if notify {
                crate::platform::notify(app, &notice);
            }
            return Ok(());
        }

        let kind = match &result {
            CheckOutcome::Online(_) | CheckOutcome::LowBalanceLogoutFailed { .. } => {
                ResultKind::Online
            }
            CheckOutcome::Err(SrunError::NotOnline(_)) => ResultKind::Offline,
            CheckOutcome::Err(error) if error.is_proxy_conflict() => ResultKind::ProxyConflict,
            CheckOutcome::Err(SrunError::PortalUnreachable(_)) => ResultKind::Unreachable,
            CheckOutcome::Err(SrunError::AuthFailed(_)) => ResultKind::BadCredentials,
            CheckOutcome::Err(_) => ResultKind::Failed,
            CheckOutcome::LowBalanceDisconnected { .. } => unreachable!(),
        };
        if !matches!(kind, ResultKind::Unreachable | ResultKind::ProxyConflict) {
            data.client = client;
        }

        let settings_keep_alive = data.store.config().settings.keep_alive;
        let settlement = if paused {
            if kind == ResultKind::Online {
                let changed = data.machine.reconcile_online();
                nwafu_srun_core::keepalive::Settlement {
                    changed,
                    reconnected: false,
                }
            } else {
                nwafu_srun_core::keepalive::Settlement {
                    changed: false,
                    reconnected: false,
                }
            }
        } else {
            let mut s = data.machine.settled(kind);
            // When opening GUI off-campus with keep-alive disabled, no 3s follow-up poll
            // will run, so settle straight into OffCampus instead of leaving an error banner.
            if trigger == Trigger::Open
                && !settings_keep_alive
                && kind == ResultKind::Unreachable
                && data.machine.state() != State::OffCampus
            {
                s = data.machine.settled(ResultKind::Unreachable);
            }
            s
        };

        let settings = &data.store.config().settings;
        let state = data.machine.state();
        let all = settings.notification == "all";
        let notify = settings.notification != "off";
        let zh = settings.locale == "zh-CN";
        let balance = settings.low_balance.and_then(|threshold| match &result {
            CheckOutcome::Online(info) => info.balance_f64().filter(|balance| *balance < threshold),
            _ => None,
        });
        let mut immediate_notice: Option<String> = None;
        let (error, feedback, response) = match result {
            CheckOutcome::Online(info) => {
                if !info.balance.is_empty() {
                    data.last_balance = Some(info.balance.clone());
                }
                data.info = Some(info);
                let error = match bypass {
                    Some(Ok(report)) => {
                        data.logs.push("auth", &format!("bypass: removed {} target session(s)", report.kicked));
                        report.warning.map(SrunError::MacAuthFailed)
                    }
                    Some(Err(error)) => Some(error),
                    None => None,
                };
                if let Some(error) = error {
                    let mut feedback = error.to_feedback();
                    feedback.message = redact_err(&error, &password_secret);
                    data.logs.push("error", &feedback.message);
                    let message = feedback.message.clone();
                    (Some(message.clone()), Some(feedback), Err(message))
                } else {
                    (None, None, Ok(()))
                }
            }
            CheckOutcome::LowBalanceLogoutFailed {
                info,
                balance,
                threshold,
                error,
            } => {
                if !info.balance.is_empty() {
                    data.last_balance = Some(info.balance.clone());
                }
                data.info = Some(info);
                let err_msg = logs::redact_with_secrets(&error.to_string(), &[&password_secret]);
                let fb = ErrorFeedback {
                    code: "LOW_BALANCE_LOGOUT_FAILED".into(),
                    message: err_msg.clone(),
                    hint_zh: format!(
                        "账户余额 ¥{balance:.2} 低于断网阈值 ¥{threshold:.2}，但自动断开失败，请手动断开连接。"
                    ),
                    hint_en: format!(
                        "Balance ¥{balance:.2} is below threshold ¥{threshold:.2}, but auto-disconnect failed. Please disconnect manually."
                    ),
                    is_proxy_conflict: error.is_proxy_conflict(),
                };
                let notice = if zh {
                    fb.hint_zh.clone()
                } else {
                    fb.hint_en.clone()
                };
                data.logs.push(
                    "error",
                    &format!(
                        "low balance auto-disconnect failed (¥{balance:.2} < ¥{threshold:.2}): {err_msg}"
                    ),
                );
                if notify {
                    immediate_notice = Some(notice.clone());
                }
                (Some(notice), Some(fb), Ok(()))
            }
            CheckOutcome::Err(SrunError::NotOnline(_)) if !manual_auth => {
                data.info = None;
                (None, None, Ok(()))
            }
            CheckOutcome::Err(err) => {
                data.info = None;
                let mut fb = err.to_feedback();
                let message = logs::redact_with_secrets(&fb.message, &[&password_secret]);
                fb.message = message.clone();
                if settlement.changed || trigger == Trigger::Manual {
                    data.logs.push("error", &message);
                }
                let visible = state != State::OffCampus || trigger == Trigger::Manual;
                (
                    visible.then(|| message.clone()),
                    visible.then_some(fb),
                    Err(message),
                )
            }
            CheckOutcome::LowBalanceDisconnected { .. } => unreachable!(),
        };
        data.error = error;
        data.error_feedback = feedback;
        if settlement.reconnected {
            data.logs.push("auth", "reconnected");
        } else if settlement.changed {
            data.logs.push(
                if status_only {
                    "status"
                } else if manual_auth {
                    "auth"
                } else {
                    "keepalive"
                },
                state.key(),
            );
        }
        // Align daily low-balance throttle to Asia/Shanghai (UTC+8) for NWAFU campus users.
        let local_day = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            .saturating_add(8 * 3600)
            / 86_400;
        let low_balance =
            notify && balance.is_some() && data.balance_notice_day != Some(local_day);
        if low_balance {
            data.balance_notice_day = Some(local_day);
        }
        drop(data);
        self.changed(app);
        if let Some(notice) = immediate_notice {
            crate::platform::notify(app, &notice);
        }
        if notify
            && (settlement.changed || settlement.reconnected)
            && (all || matches!(state, State::AuthFailed | State::ProxyConflict))
        {
            crate::platform::notify(app, state_message(state, zh));
        }
        if low_balance {
            let bal_str = balance
                .map(|b| format!("¥{b:.2}"))
                .unwrap_or_default();
            let notice = if zh {
                format!("校园网余额偏低（当前 {bal_str}）")
            } else {
                format!("Campus network balance is low ({bal_str})")
            };
            crate::platform::notify(app, &notice);
        }
        response
    }

    fn reconnecting(&self, app: &AppHandle, start_revision: u64) {
        let should_publish = {
            let mut data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
            if data.revision == start_revision {
                data.machine.reconnecting();
                true
            } else {
                false
            }
        };
        if should_publish {
            self.publish(app);
        }
    }

    fn current_network_options(&self) -> NetworkOptions {
        let data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
        network_options(&data.store.config().settings)
    }

    fn portal(
        account: &Account,
        password: Option<String>,
        network: NetworkOptions,
    ) -> Result<SrunClient, SrunError> {
        let mut client = SrunClient::new_with_options(
            &account.username,
            password.unwrap_or_default(),
            &account.acid,
            account.bind.clone(),
            network,
        )?;
        client.logout_mode.clone_from(&account.logout_mode);
        Ok(client)
    }

    fn require_auth(&self) -> UiResult<Auth> {
        self.0
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .auth()?
            .ok_or_else(|| "No account selected".into())
    }

    pub async fn disconnect(&self, app: &AppHandle) -> UiResult {
        self.bump_cancel();
        let _operation = self.0.operation.lock().await;
        let (account, password) = self.require_auth()?;
        let secret = password.clone().unwrap_or_default();
        let (cached, net_opts) = {
            let mut data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
            let opts = network_options(&data.store.config().settings);
            (data.client.take(), opts)
        };
        let mut portal = match cached {
            Some(client) => client,
            None => Self::portal(&account, password, net_opts)
                .map_err(|e| redact_err(e, &secret))?,
        };
        let status = portal.get_login_info().await;
        match status {
            Ok(info) => {
                let different_user = info.username != account.username;
                if different_user && portal.logout_mode != "portal" {
                    return Err("This device is signed in with a different account".into());
                }
                if different_user {
                    portal.username = info.username;
                }
                portal
                    .log_out(different_user)
                    .await
                    .map_err(|e| redact_err(e, &secret))?;
            }
            Err(SrunError::NotOnline(_)) => {}
            Err(err) => return Err(redact_err(err, &secret)),
        }
        {
            let mut data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
            let pause = data.store.config().settings.pause_on_logout;
            data.machine.logged_out(pause);
            data.info = None;
            data.error = None;
            data.error_feedback = None;
            data.revision = data.revision.wrapping_add(1);
            data.logs.push("auth", "disconnected");
        }
        self.changed(app);
        Ok(())
    }

    async fn bypass_account(
        account: &Account,
        portal: &mut SrunClient,
        all: bool,
    ) -> Result<BypassReport, SrunError> {
        let mac = if all {
            String::new()
        } else {
            portal.ensure_mac().await.ok_or_else(|| SrunError::MacUndetected(
                "sign in before running bypass on this device".into()))?
        };
        let mut service = SelfServiceClient::new_with_options(
            account.bind.clone(),
            portal.network_options().clone(),
        )?;
        service.sso_login_with_password(&account.username, &portal.password).await?;
        service.bypass(&mac, account.bypass_retries).await
    }

    pub async fn bypass(&self, app: &AppHandle, all: bool) -> UiResult<BypassReport> {
        let _operation = self.0.operation.lock().await;
        let (account, password) = self.require_auth()?;
        let secret = password.ok_or_else(|| "Missing account password".to_string())?;
        let net_opts = self.current_network_options();
        let mut portal = Self::portal(&account, Some(secret.clone()), net_opts)
            .map_err(|error| redact_err(error, &secret))?;
        if !all {
            let info = portal.get_login_info().await.map_err(|error| redact_err(error, &secret))?;
            if info.username != account.username {
                return Err("This device is signed in with a different account".into());
            }
        }
        let result = Self::bypass_account(&account, &mut portal, all).await;
        let result = match result {
            Ok(mut report) => {
                report.warning = report.warning.map(|warning| redact_err(warning, &secret));
                let mut data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
                data.logs.push("auth", &format!("bypass: removed {} target session(s)", report.kicked));
                if let Some(warning) = &report.warning {
                    data.logs.push("warning", warning);
                }
                Ok(report)
            }
            Err(error) => {
                let message = redact_err(error, &secret);
                self.0.data.lock().unwrap_or_else(|e| e.into_inner()).logs.push("error", &message);
                Err(message)
            }
        };
        self.publish(app);
        result
    }

    async fn self_service(&self) -> UiResult<(SelfServiceClient, String)> {
        let (account, password) = self.require_auth()?;
        let password = password.ok_or_else(|| "Missing account password".to_string())?;
        let net_opts = self.current_network_options();
        let mut client = SelfServiceClient::new_with_options(account.bind, net_opts)
            .map_err(|e| redact_err(e, &password))?;
        client
            .sso_login_with_password(&account.username, &password)
            .await
            .map_err(|e| redact_err(e, &password))?;
        Ok((client, password))
    }

    pub async fn sessions(&self) -> UiResult<Sessions> {
        let _operation = self.0.operation.lock().await;
        let (client, secret) = self.self_service().await?;
        let (sessions, macs) = tokio::try_join!(client.list_sessions(), client.list_mac_auth())
            .map_err(|e| redact_err(e, &secret))?;
        Ok(Sessions { sessions, macs })
    }

    pub async fn end_session(&self, app: &AppHandle, id: &str) -> UiResult {
        let _operation = self.0.operation.lock().await;
        let (client, secret) = self.self_service().await?;
        let session = client
            .list_sessions()
            .await
            .map_err(|e| redact_err(e, &secret))?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| "Session is no longer online".to_string())?;
        client
            .end_session(&session)
            .await
            .map_err(|e| redact_err(e, &secret))?;
        let cleared = {
            let mut data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
            let own = data
                .info
                .as_ref()
                .is_some_and(|info| !info.mac.is_empty() && mac_equal(&info.mac, &session.mac));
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
        if cleared {
            self.changed(app);
        } else {
            self.publish(app);
        }
        Ok(())
    }

    pub async fn end_all_sessions(&self, app: &AppHandle) -> UiResult {
        let _operation = self.0.operation.lock().await;
        let (client, secret) = self.self_service().await?;
        let count = client
            .end_all_sessions()
            .await
            .map_err(|e| redact_err(e, &secret))?;
        if count > 0 {
            let mut data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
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

    pub async fn end_other_sessions(&self, app: &AppHandle) -> UiResult<usize> {
        let _operation = self.0.operation.lock().await;
        let own_mac = {
            let data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
            data.info
                .as_ref()
                .map(|info| info.mac.trim().to_owned())
                .filter(|mac| !mac.is_empty())
        }
        .ok_or_else(|| "Local MAC unavailable; refresh connection status first".to_string())?;
        let (client, secret) = self.self_service().await?;
        let count = client
            .end_other_sessions(&own_mac)
            .await
            .map_err(|e| redact_err(e, &secret))?;
        if count > 0 {
            self.0
                .data
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .logs
                .push("auth", "sessions_other_ended");
        }
        self.publish(app);
        Ok(count)
    }

    pub async fn set_mac_auth(&self, app: &AppHandle, enabled: bool) -> UiResult {
        let _operation = self.0.operation.lock().await;
        let (account, password) = self.require_auth()?;
        let password = password.ok_or_else(|| "Missing account password".to_string())?;
        let device_name = default_device_remark();
        let (net_opts, remark) = {
            let data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
            let settings = &data.store.config().settings;
            (
                network_options(settings),
                settings.effective_mac_auth_remark(&device_name).to_owned(),
            )
        };
        let mut client = Self::portal(&account, Some(password.clone()), net_opts)
            .map_err(|e| redact_err(e, &password))?;
        let info = client
            .get_login_info()
            .await
            .map_err(|e| redact_err(e, &password))?;
        if info.username != account.username {
            return Err("This device is signed in with a different account".into());
        }
        if enabled {
            client.bind_mac_auth(&remark).await
        } else {
            client.unbind_mac_auth().await
        }
        .map_err(|e| redact_err(e, &password))?;
        self.0
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .logs
            .push("auth", if enabled { "mac_bound" } else { "mac_unbound" });
        self.publish(app);
        Ok(())
    }

    pub async fn unbind_mac_auth(&self, app: &AppHandle, mac: &str) -> UiResult {
        let _operation = self.0.operation.lock().await;
        let (client, secret) = self.self_service().await?;
        client
            .unbind_mac_auth(mac)
            .await
            .map_err(|e| redact_err(e, &secret))?;
        self.0
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .logs
            .push("auth", "mac_unbound");
        self.publish(app);
        Ok(())
    }

    pub async fn selfservice_home(&self) -> UiResult<HomeOverview> {
        let _operation = self.0.operation.lock().await;
        let (client, secret) = self.self_service().await?;
        client
            .home_overview()
            .await
            .map_err(|e| redact_err(e, &secret))
    }

    pub async fn selfservice_manual_open(&self, app: &AppHandle) -> UiResult<ManualOpenResult> {
        let _operation = self.0.operation.lock().await;
        let (client, secret) = self.self_service().await?;
        let mut res = client
            .manual_open()
            .await
            .map_err(|e| redact_err(e, &secret))?;
        res.message = logs::redact_with_secrets(&res.message, &[&secret]);
        if res.success {
            self.0
                .data
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .logs
                .push("auth", "account_reopened");
            self.publish(app);
        }
        Ok(res)
    }

    pub async fn mac_auth_toggle_global(&self, app: &AppHandle) -> UiResult<MacAuthOverview> {
        let _operation = self.0.operation.lock().await;
        let (client, secret) = self.self_service().await?;
        let overview = client
            .toggle_global_mac_auth()
            .await
            .map_err(|e| redact_err(e, &secret))?;
        self.0
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .logs
            .push("auth", "mac_auth_global_toggled");
        self.publish(app);
        Ok(overview)
    }

    pub async fn mac_auth_add(
        &self,
        app: &AppHandle,
        mac: &str,
        remark: &str,
    ) -> UiResult<MacAuthOverview> {
        let _operation = self.0.operation.lock().await;
        let (client, secret) = self.self_service().await?;
        let overview = client
            .add_mac_auth(mac, remark)
            .await
            .map_err(|e| redact_err(e, &secret))?;
        self.0
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .logs
            .push("auth", "mac_bound");
        self.publish(app);
        Ok(overview)
    }

    pub async fn mac_auth_update_remark(
        &self,
        app: &AppHandle,
        mac: &str,
        remark: &str,
        editable_key: Option<&str>,
        editable_index: Option<&str>,
    ) -> UiResult<MacAuthOverview> {
        let _operation = self.0.operation.lock().await;
        let (client, secret) = self.self_service().await?;
        let overview = client
            .update_mac_auth_remark(mac, remark, editable_key, editable_index)
            .await
            .map_err(|e| redact_err(e, &secret))?;
        self.0
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .logs
            .push("auth", "mac_remark_updated");
        self.publish(app);
        Ok(overview)
    }

    pub async fn selfservice_products(&self) -> UiResult<ProductTransferOverview> {
        let _operation = self.0.operation.lock().await;
        let (client, secret) = self.self_service().await?;
        client
            .fetch_product_transfer()
            .await
            .map_err(|e| redact_err(e, &secret))
    }

    pub async fn selfservice_product_targets(
        &self,
        src_id: &str,
    ) -> UiResult<ProductTransferTargets> {
        let _operation = self.0.operation.lock().await;
        let (client, secret) = self.self_service().await?;
        client
            .product_transfer_targets(src_id)
            .await
            .map_err(|e| redact_err(e, &secret))
    }

    pub async fn selfservice_change_product(
        &self,
        app: &AppHandle,
        src_id: &str,
        dst_id: &str,
        change_type: &str,
    ) -> UiResult {
        let _operation = self.0.operation.lock().await;
        let (client, secret) = self.self_service().await?;
        client
            .change_product(src_id, dst_id, change_type)
            .await
            .map_err(|e| redact_err(e, &secret))?;
        self.0
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .logs
            .push("auth", "product_changed");
        self.publish(app);
        Ok(())
    }

    pub async fn selfservice_usage(&self, days: u32) -> UiResult<UsageAnalytics> {
        let _operation = self.0.operation.lock().await;
        let (client, secret) = self.self_service().await?;
        client
            .fetch_usage_details(days)
            .await
            .map_err(|e| redact_err(e, &secret))
    }

    pub async fn selfservice_billing(&self) -> UiResult<BillingOverview> {
        let _operation = self.0.operation.lock().await;
        let (client, secret) = self.self_service().await?;
        client
            .fetch_billing()
            .await
            .map_err(|e| redact_err(e, &secret))
    }

    pub async fn update_account(
        &self,
        app: &AppHandle,
        update: impl FnOnce(&mut Store) -> UiResult,
    ) -> UiResult {
        let (sync_result, trigger) = {
            let mut data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
            update(&mut data.store)?;
            data.reset_account();
            let trigger = if data.store.config().settings.keep_alive {
                Trigger::Poll
            } else {
                Trigger::Manual
            };
            (Self::sync_cli(&data.store), trigger)
        };
        self.bump_cancel();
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
        let previous = self.settings();
        // Persist & validate first inside fast lock, then apply OS autostart outside lock.
        let (saved, keepalive_changed, network_changed, balance_cutoff_armed, currently_online) = {
            let mut data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
            data.store
                .save_settings(settings)
                .map_err(display_error)?;
            let saved = data.store.config().settings.clone();
            let keepalive_changed = previous.keep_alive != saved.keep_alive
                || previous.poll_secs != saved.poll_secs
                || previous.off_campus != saved.off_campus
                || previous.retries != saved.retries;
            let network_changed = previous.portal_url != saved.portal_url
                || previous.selfservice_url != saved.selfservice_url
                || previous.campus_dns != saved.campus_dns
                || previous.request_timeout_secs != saved.request_timeout_secs
                || previous.bypass_system_proxy != saved.bypass_system_proxy;
            let balance_cutoff_armed = saved.disconnect_on_low_balance
                && saved.low_balance.is_some()
                && (!previous.disconnect_on_low_balance || previous.low_balance != saved.low_balance);
            let balance_cutoff_relaxed = (!saved.disconnect_on_low_balance
                && previous.disconnect_on_low_balance)
                || (saved.low_balance.is_none() && previous.low_balance.is_some())
                || matches!(
                    (previous.low_balance, saved.low_balance),
                    (Some(prev), Some(next)) if next < prev
                );
            if !previous.keep_alive && saved.keep_alive {
                data.machine.resume();
            }
            if balance_cutoff_relaxed
                && data.error_feedback.as_ref().is_some_and(|fb| {
                    matches!(
                        fb.code.as_str(),
                        "LOW_BALANCE_DISCONNECTED" | "LOW_BALANCE_LOGOUT_FAILED"
                    )
                })
            {
                data.error = None;
                data.error_feedback = None;
            }
            if network_changed {
                data.client = None;
            }
            if keepalive_changed || network_changed {
                data.revision = data.revision.wrapping_add(1);
            }
            (
                saved,
                keepalive_changed,
                network_changed,
                balance_cutoff_armed,
                data.machine.state() == State::Online,
            )
        };
        if let Err(error) = crate::platform::set_autostart(app, &previous, &saved) {
            let mut data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
            let _ = data.store.save_settings(previous);
            if network_changed {
                data.client = None;
            }
            return Err(error);
        }
        if keepalive_changed || network_changed {
            self.bump_cancel();
        }
        self.changed(app);
        if previous.keep_alive != saved.keep_alive && saved.keep_alive {
            let runtime = self.clone();
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = runtime.trigger(&app, Trigger::Poll).await;
            });
        } else if balance_cutoff_armed && currently_online {
            let runtime = self.clone();
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = runtime.trigger(&app, Trigger::Manual).await;
            });
        }
        if !previous.auto_sync_cli && saved.auto_sync_cli {
            let result = Self::sync_cli(
                &self
                    .0
                    .data
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .store,
            );
            if let Err(error) = result {
                self.log_system_error(app, error);
            }
        }
        Ok(())
    }

    pub fn export_cli(&self) -> UiResult {
        self.0
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .store
            .export_cli()
            .map(|_| ())
            .map_err(display_error)
    }

    pub async fn diagnostics(&self) -> Vec<diagnostics::DiagnosticResult> {
        let (bind, net_opts) = {
            let data = self.0.data.lock().unwrap_or_else(|e| e.into_inner());
            let bind = data
                .store
                .active_account()
                .map(|account| account.bind.clone())
                .unwrap_or_else(BindOptions::default);
            let net_opts = network_options(&data.store.config().settings);
            (bind, net_opts)
        };
        diagnostics::run_with_options(&bind, &net_opts).await
    }

    pub fn proxy_rules(&self, client: &str) -> UiResult<String> {
        let net_opts = self.current_network_options();
        diagnostics::proxy_rules_for(client, &net_opts)
    }

    pub fn clear_logs(&self, app: &AppHandle) {
        self.0
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .logs
            .clear();
        self.publish(app);
    }

    #[cfg(target_os = "android")]
    pub fn service_stopped(&self, app: &AppHandle) {
        self.log_warning(app, "Android foreground service stopped by system");
    }
}

fn network_options(settings: &Settings) -> NetworkOptions {
    NetworkOptions {
        portal_url: settings.portal_url.clone(),
        selfservice_url: settings.selfservice_url.clone(),
        campus_dns: settings.campus_dns.clone(),
        timeout: Duration::from_secs(settings.request_timeout_secs.clamp(3, 60)),
        bypass_system_proxy: settings.bypass_system_proxy,
    }
}

fn redact_err(error: impl std::fmt::Display, secret: &str) -> String {
    logs::redact_with_secrets(&error.to_string(), &[secret])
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
    tauri::async_runtime::spawn(async move {
        let _ = runtime.trigger(&app, trigger).await;
    });
}

#[cfg(desktop)]
pub const NETWORK_DEBOUNCE: Duration = Duration::from_millis(2500);
