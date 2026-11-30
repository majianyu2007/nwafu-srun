use std::sync::LazyLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use regex::Regex;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, ACCEPT_LANGUAGE, COOKIE, HOST, REFERER};
use serde::{Deserialize, Serialize};
use tokio::time::sleep;
use url::Url;

use crate::srun::bind::{build_http_client_with_options, BindOptions, NetworkOptions};
use crate::srun::constants::{
    BYPASS_VERIFY_DELAY, KICK_RETRY_GAP, LOGIN_INFO_RETRY, LOGIN_INFO_RETRY_GAP, LOGIN_SETTLE_DELAY,
    LOGOUT_SETTLE_DELAY, PORTAL_DOMAIN, PORTAL_FALLBACK,
};
use crate::srun::crypto::{build_chksum, build_info_string, hmac_md5_hex};
use crate::srun::dns::resolve_base_url_with_options;
use crate::srun::errors::SrunError;
use crate::srun::mac::normalize_mac;
use crate::srun::selfservice::SelfServiceClient;
use crate::srun::redact::{redact_sensitive, request_error_message};

static RE_IP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"ip\s*:\s*"(.*?)""#).expect("re_ip"));
static RE_CHALLENGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""challenge":"(.*?)""#).expect("re_challenge"));
static RE_RES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""res":"(.*?)""#).expect("re_res"));
static RE_ERROR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""error":"(.*?)""#).expect("re_error"));
static RE_ERROR_MSG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""error_msg":"(.*?)""#).expect("re_error_msg"));
static RE_USER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""user_name":"([^"]*)""#).expect("re_user"));
static RE_BALANCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""user_balance":(.*?),"#).expect("re_balance"));
static RE_SUM_BYTES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""sum_bytes":(\d+),"#).expect("re_sum_bytes"));
static RE_MAC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""user_mac":"(([0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2})""#).expect("re_mac")
});

static LOGIN_SUCCESS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(success|welcome|ok)\b").expect("login_success_re"));
static LOGIN_FAIL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(unsuccessful|fail|failed|invalid|incorrect|wrong|error)\b")
        .expect("login_fail_re")
});

/// Configurable protocol delays (production defaults vs zero delays in tests).
#[derive(Debug, Clone, Copy)]
pub struct TimingConfig {
    pub login_settle: Duration,
    pub logout_settle: Duration,
    pub login_info_retry_gap: Duration,
    pub kick_retry_gap: Duration,
    pub bypass_verify_gap: Duration,
}

impl Default for TimingConfig {
    fn default() -> Self {
        Self {
            login_settle: LOGIN_SETTLE_DELAY,
            logout_settle: LOGOUT_SETTLE_DELAY,
            login_info_retry_gap: LOGIN_INFO_RETRY_GAP,
            kick_retry_gap: KICK_RETRY_GAP,
            bypass_verify_gap: BYPASS_VERIFY_DELAY,
        }
    }
}

impl TimingConfig {
    pub fn zero() -> Self {
        Self {
            login_settle: Duration::ZERO,
            logout_settle: Duration::ZERO,
            login_info_retry_gap: Duration::ZERO,
            kick_retry_gap: Duration::ZERO,
            bypass_verify_gap: Duration::ZERO,
        }
    }
}

/// Parsed online portal user status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoginInfo {
    pub username: String,
    pub balance: String,
    pub used_mb: f64,
    pub mac: String,
    pub ip: String,
}

impl LoginInfo {
    pub fn balance_f64(&self) -> Option<f64> {
        self.balance.trim().parse::<f64>().ok()
    }
}

/// Recognizes Srun login success responses matching Go `loginSucceeded`.
pub fn login_succeeded(res: &str, err_str: &str, err_msg: &str) -> bool {
    if res == "ok" || err_str == "ok" {
        return true;
    }
    let combined = format!("{res} {err_str} {err_msg}");
    if LOGIN_FAIL_RE.is_match(&combined) {
        return false;
    }
    LOGIN_SUCCESS_RE.is_match(&combined)
}

fn parse_portal_error(body: &str, res: &str) -> String {
    if let Some(m) = RE_ERROR_MSG.captures(body).and_then(|c| c.get(1)) {
        return m.as_str().to_string();
    }
    if !res.is_empty() {
        return res.to_string();
    }
    "unknown error".to_string()
}

/// Parses `rad_user_info` JSONP body matching Go `parseLoginInfo`.
pub fn parse_login_info(body: &str, ip: &str) -> Result<LoginInfo, SrunError> {
    let err_val = RE_ERROR
        .captures(body)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
        .unwrap_or("unknown");

    if err_val != "ok" {
        return Err(SrunError::NotOnline(redact_sensitive(err_val)));
    }

    let username = RE_USER
        .captures(body)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .unwrap_or_default();

    let balance = RE_BALANCE
        .captures(body)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().trim_matches('"').to_string())
        .unwrap_or_else(|| "0.00".to_string());

    let used_mb = RE_SUM_BYTES
        .captures(body)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<f64>().ok())
        .map(|v| v / 1_000_000.0)
        .unwrap_or(0.0);

    let mac = RE_MAC
        .captures(body)
        .and_then(|c| c.get(1))
        .map(|m| normalize_mac(m.as_str()))
        .unwrap_or_default();

    Ok(LoginInfo {
        username,
        balance,
        used_mb,
        mac,
        ip: ip.to_string(),
    })
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub struct SrunClient {
    pub username: String,
    pub password: String,
    pub ip: String,
    pub mac: String,
    pub acid: String,
    pub base_url: String,
    pub logout_mode: String,
    pub bind: BindOptions,
    pub timing: TimingConfig,
    network: NetworkOptions,
    base_url_resolved: bool,
    http: reqwest::Client,
}

impl SrunClient {
    pub fn new(
        username: impl Into<String>,
        password: impl Into<String>,
        acid: impl Into<String>,
        bind: BindOptions,
    ) -> Result<Self, SrunError> {
        Self::new_with_options(username, password, acid, bind, NetworkOptions::default())
    }

    pub fn new_with_options(
        username: impl Into<String>,
        password: impl Into<String>,
        acid: impl Into<String>,
        bind: BindOptions,
        network: NetworkOptions,
    ) -> Result<Self, SrunError> {
        let norm_bind = bind.normalized();
        let network = network.normalized();
        let http = build_http_client_with_options(true, &norm_bind, &network)?;
        let acid_str = acid.into();
        let initial_base = network
            .custom_portal_url()
            .unwrap_or(PORTAL_DOMAIN)
            .to_string();
        Ok(Self {
            username: username.into(),
            password: password.into(),
            ip: String::new(),
            mac: String::new(),
            acid: if acid_str.is_empty() {
                "1".to_string()
            } else {
                acid_str
            },
            base_url: initial_base,
            logout_mode: "portal".to_string(),
            bind: norm_bind,
            timing: TimingConfig::default(),
            network,
            base_url_resolved: false,
            http,
        })
    }

    pub fn network_options(&self) -> &NetworkOptions {
        &self.network
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_string();
        self.base_url_resolved = true;
        self
    }

    pub fn with_timing(mut self, timing: TimingConfig) -> Self {
        self.timing = timing;
        self
    }

    async fn probe_and_set_base_url(&mut self) {
        if self.base_url_resolved {
            return;
        }
        let configured = self.network.custom_portal_url().unwrap_or(PORTAL_DOMAIN);
        if !self.base_url.is_empty() && self.base_url != configured {
            self.base_url_resolved = true;
            return;
        }
        let path = format!("/srun_portal_pc?ac_id={}&theme=pro", self.acid);
        self.base_url = resolve_base_url_with_options(
            self.network.custom_portal_url().unwrap_or(""),
            PORTAL_DOMAIN,
            PORTAL_FALLBACK,
            &path,
            "http",
            &self.bind,
            &self.network,
        )
        .await;
        self.base_url_resolved = true;
    }

    fn login_page_url(&self) -> String {
        format!("{}/srun_portal_pc?ac_id={}&theme=pro", self.base_url, self.acid)
    }

    fn portal_host(&self) -> String {
        if let Ok(url) = Url::parse(&self.base_url) {
            if let Some(host) = url.host_str() {
                return match url.port() {
                    Some(port) => format!("{host}:{port}"),
                    None => host.to_string(),
                };
            }
        }
        self.base_url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .to_string()
    }

    async fn get_text(&self, url: &str, headers: Option<HeaderMap>, op: &str) -> Result<String, SrunError> {
        let host = self.portal_host();
        let mut req = self.http.get(url);
        if let Some(h) = headers {
            req = req.headers(h);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| SrunError::PortalUnreachable(format!("{host} {op}: {}", request_error_message(e))))?;
        resp.text()
            .await
            .map_err(|e| SrunError::PortalUnreachable(format!("{host} {op} read body: {}", request_error_message(e))))
    }

    /// Fetches the current client IP from the portal login page.
    pub async fn get_ip(&mut self) -> Result<String, SrunError> {
        self.probe_and_set_base_url().await;
        let url = self.login_page_url();
        let body = self.get_text(&url, None, "get IP").await?;
        if let Some(m) = RE_IP.captures(&body).and_then(|c| c.get(1)) {
            self.ip = m.as_str().to_string();
            return Ok(self.ip.clone());
        }
        Err(SrunError::PortalUnreachable(
            "IP not found on login page".to_string(),
        ))
    }

    /// Fetches authentication challenge token from portal.
    pub async fn get_challenge(&self) -> Result<String, SrunError> {
        let mut url = Url::parse(&format!("{}/cgi-bin/get_challenge", self.base_url))
            .map_err(|e| SrunError::Internal(e.to_string()))?;
        let ts = now_ms().to_string();
        url.query_pairs_mut()
            .append_pair("callback", &format!("jQuery11277455887669735664_{ts}"))
            .append_pair("username", &self.username)
            .append_pair("ip", &self.ip)
            .append_pair("_", &ts);

        let body = self.get_text(url.as_str(), None, "get challenge").await?;
        if let Some(m) = RE_CHALLENGE.captures(&body).and_then(|c| c.get(1)) {
            return Ok(m.as_str().to_string());
        }
        Err(SrunError::PortalUnreachable(
            "challenge token not in response".to_string(),
        ))
    }

    /// Queries current online status from `rad_user_info`.
    pub async fn get_login_info(&mut self) -> Result<LoginInfo, SrunError> {
        if self.ip.is_empty() {
            self.get_ip().await?;
        }
        let mut url = Url::parse(&format!("{}/cgi-bin/rad_user_info", self.base_url))
            .map_err(|e| SrunError::Internal(e.to_string()))?;
        url.query_pairs_mut()
            .append_pair("callback", "jQuery112402812915")
            .append_pair("_", &now_secs().to_string());

        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("*/*"));
        if let Ok(ref_val) = HeaderValue::from_str(&self.login_page_url()) {
            headers.insert(REFERER, ref_val);
        }

        let body = self
            .get_text(url.as_str(), Some(headers), "get status")
            .await?;
        let mut info = parse_login_info(&body, &self.ip)?;
        if !info.mac.is_empty() {
            self.mac = normalize_mac(&info.mac);
            info.mac = self.mac.clone();
        }
        Ok(info)
    }

    /// Executes portal login and refreshes online info with transient retry.
    pub async fn log_in(&mut self) -> Result<LoginInfo, SrunError> {
        if self.ip.is_empty() {
            self.get_ip().await?;
        }
        let challenge = self.get_challenge().await?;
        let md5_hex = hmac_md5_hex(&self.password, &challenge);
        let md5_str = format!("{{MD5}}{md5_hex}");
        let info_str = build_info_string(
            &self.username,
            &self.password,
            &self.ip,
            &self.acid,
            &challenge,
        )
        .map_err(|e| SrunError::Internal(e.to_string()))?;
        let chksum_str = build_chksum(
            &challenge,
            &self.username,
            &md5_hex,
            &self.acid,
            &self.ip,
            &info_str,
        );

        let mut url = Url::parse(&format!("{}/cgi-bin/srun_portal", self.base_url))
            .map_err(|e| SrunError::Internal(e.to_string()))?;
        url.query_pairs_mut()
            .append_pair("callback", "jQuery1124064")
            .append_pair("action", "login")
            .append_pair("username", &self.username)
            .append_pair("password", &md5_str)
            .append_pair("ac_id", &self.acid)
            .append_pair("ip", &self.ip)
            .append_pair("info", &info_str)
            .append_pair("chksum", &chksum_str)
            .append_pair("n", "200")
            .append_pair("type", "1")
            .append_pair("_", &now_ms().to_string());

        let mut headers = HeaderMap::new();
        headers.insert(
            ACCEPT,
            HeaderValue::from_static(
                "text/javascript, application/javascript, application/ecmascript, application/x-ecmascript, */*; q=0.01",
            ),
        );
        headers.insert(
            ACCEPT_LANGUAGE,
            HeaderValue::from_static("zh-CN,zh;q=0.9,en;q=0.8"),
        );
        headers.insert(COOKIE, HeaderValue::from_static("lang=zh-CN"));
        if let Ok(h) = HeaderValue::from_str(&self.portal_host()) {
            headers.insert(HOST, h);
        }
        if let Ok(r) = HeaderValue::from_str(&self.login_page_url()) {
            headers.insert(REFERER, r);
        }
        headers.insert(
            "X-Requested-With",
            HeaderValue::from_static("XMLHttpRequest"),
        );

        let body = self.get_text(url.as_str(), Some(headers), "login").await?;
        let res = RE_RES
            .captures(&body)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
            .unwrap_or("");
        let err_str = RE_ERROR
            .captures(&body)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
            .unwrap_or("");
        let err_msg = RE_ERROR_MSG
            .captures(&body)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
            .unwrap_or("");

        if login_succeeded(res, err_str, err_msg) {
            if !self.timing.login_settle.is_zero() {
                sleep(self.timing.login_settle).await;
            }
            let mut last_err: Option<SrunError> = None;
            for _ in 0..LOGIN_INFO_RETRY {
                match self.get_login_info().await {
                    Ok(info) => return Ok(info),
                    Err(e @ SrunError::NotOnline(_)) => {
                        last_err = Some(e);
                        if !self.timing.login_info_retry_gap.is_zero() {
                            sleep(self.timing.login_info_retry_gap).await;
                        }
                    }
                    Err(other) => return Err(other),
                }
            }
            if matches!(last_err, Some(SrunError::NotOnline(_))) {
                return Ok(LoginInfo {
                    username: self.username.clone(),
                    ip: self.ip.clone(),
                    balance: String::new(),
                    used_mb: 0.0,
                    mac: self.mac.clone(),
                });
            }
            return Err(last_err.unwrap_or_else(|| {
                SrunError::Internal("login info refresh failed".to_string())
            }));
        }

        let msg = if err_msg.is_empty() {
            parse_portal_error(&body, res)
        } else {
            err_msg.to_string()
        };
        let mut msg = redact_sensitive(&msg);
        for secret in [&self.password, &md5_str, &md5_hex, &info_str, &chksum_str, &challenge] {
            if !secret.is_empty() {
                msg = msg.replace(secret, "<REDACTED>");
            }
        }
        Err(SrunError::AuthFailed(msg))
    }

    /// Resolves local device MAC from cached state or `get_login_info`.
    pub async fn ensure_mac(&mut self) -> Option<String> {
        if !self.mac.is_empty() {
            return Some(self.mac.clone());
        }
        if let Ok(info) = self.get_login_info().await {
            if !info.mac.is_empty() {
                self.mac = normalize_mac(&info.mac);
                return Some(self.mac.clone());
            }
        }
        None
    }

    async fn selfservice_log_out(&mut self) -> Result<(), SrunError> {
        let mac = self.ensure_mac().await.ok_or_else(|| {
            SrunError::MacUndetected("cannot kick sessions without device MAC".to_string())
        })?;
        let mut ss = SelfServiceClient::new_with_options(self.bind.clone(), self.network.clone())?
            .with_timing(self.timing);
        ss.sso_login_with_password(&self.username, &self.password)
            .await?;
        let kicked = ss.kick_all_by_mac(&mac).await?;
        if kicked == 0 {
            return Err(SrunError::Internal(
                "failed to log out: no sessions kicked".to_string(),
            ));
        }
        Ok(())
    }

    /// Attempts portal logout (falling back to self-service unless `quiet`),
    /// or directly uses self-service when `logout_mode == "selfservice"`.
    pub async fn log_out(&mut self, quiet: bool) -> Result<(), SrunError> {
        if self.ip.is_empty() {
            self.get_ip().await?;
        }
        if self.logout_mode == "selfservice" {
            return self.selfservice_log_out().await;
        }

        let mut url = Url::parse(&format!("{}/cgi-bin/srun_portal", self.base_url))
            .map_err(|e| SrunError::Internal(e.to_string()))?;
        url.query_pairs_mut()
            .append_pair("callback", "jQuery11240579338170130")
            .append_pair("action", "logout")
            .append_pair("ac_id", &self.acid)
            .append_pair("ip", &self.ip)
            .append_pair("username", &self.username)
            .append_pair("_", &now_ms().to_string());

        let body = self.get_text(url.as_str(), None, "logout").await?;
        let res = RE_RES
            .captures(&body)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
            .unwrap_or("");
        if res == "ok" {
            return Ok(());
        }
        if quiet {
            return Err(SrunError::Internal("portal logout failed".to_string()));
        }
        self.selfservice_log_out().await
    }

    pub async fn bind_mac_auth(&mut self, remark: &str) -> Result<(), SrunError> {
        let mac = self.ensure_mac().await.ok_or_else(|| {
            SrunError::MacUndetected("cannot bind without device MAC".to_string())
        })?;
        let mut ss = SelfServiceClient::new_with_options(self.bind.clone(), self.network.clone())?
            .with_timing(self.timing);
        ss.sso_login_with_password(&self.username, &self.password)
            .await?;
        ss.bind_mac_auth(&mac, remark).await
    }

    pub async fn unbind_mac_auth(&mut self) -> Result<(), SrunError> {
        let mac = self.ensure_mac().await.ok_or_else(|| {
            SrunError::MacUndetected("cannot unbind without device MAC".to_string())
        })?;
        let mut ss = SelfServiceClient::new_with_options(self.bind.clone(), self.network.clone())?
            .with_timing(self.timing);
        ss.sso_login_with_password(&self.username, &self.password)
            .await?;
        ss.unbind_mac_auth(&mac).await
    }
}
