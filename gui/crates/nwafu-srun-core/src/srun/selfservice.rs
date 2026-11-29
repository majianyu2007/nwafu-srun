use std::collections::HashSet;
use std::sync::LazyLock;

use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::header::REFERER;
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use tokio::time::sleep;
use url::Url;

use super::bind::{build_http_client, BindOptions};
use super::client::TimingConfig;
use super::constants::{KICK_RETRY, SELF_SERVICE_DOMAIN, SELF_SERVICE_FALLBACK, SELF_SERVICE_TIMEOUT};
use super::crypto::md5_hex;
use super::dns::resolve_base_url;
use super::errors::SrunError;
use super::mac::{mac_equal, normalize_mac};
use super::redact::request_error_message;

static META: LazyLock<Selector> = LazyLock::new(|| Selector::parse("meta[name][content]").unwrap());
static INPUT: LazyLock<Selector> = LazyLock::new(|| Selector::parse("input[name]").unwrap());
static LINKS: LazyLock<Selector> = LazyLock::new(|| Selector::parse("a[href]").unwrap());
static HEADERS: LazyLock<Selector> = LazyLock::new(|| Selector::parse("thead th").unwrap());

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    pub ip: String,
    pub mac: String,
    pub started_at: String,
    pub device: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacAuthEntry {
    pub mac: String,
    pub remark: String,
    #[serde(skip)]
    pub raw: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct CsrfInfo {
    pub field_name: String,
    pub token: String,
}

fn csrf_from_document(document: &Html) -> Result<CsrfInfo, SrunError> {
    let mut token = None;
    let mut field_name = None;
    for meta in document.select(&META) {
        let name = meta.value().attr("name").unwrap_or_default();
        let value = meta.value().attr("content").unwrap_or_default();
        if value.is_empty() {
            continue;
        }
        if name.eq_ignore_ascii_case("csrf-token") {
            token = Some(value);
        } else if name.eq_ignore_ascii_case("csrf-param") {
            field_name = Some(value);
        }
    }
    let mut token = token.ok_or_else(|| SrunError::CsrfParseFailed("meta csrf-token missing".into()))?;
    if field_name.is_none() {
        if let Some(input) = document.select(&INPUT).find(|input| {
            input.value().attr("name").is_some_and(|name| name.starts_with("_csrf-"))
        }) {
            field_name = input.value().attr("name");
            if let Some(value) = input.value().attr("value").filter(|value| !value.is_empty()) {
                token = value;
            }
        }
    }
    Ok(CsrfInfo {
        field_name: field_name.ok_or_else(|| {
            SrunError::CsrfParseFailed("csrf-param meta and _csrf field not found".into())
        })?.to_string(),
        token: token.to_string(),
    })
}

/// Parses Yii CSRF fields, including entity decoding and reversed attribute order.
pub fn parse_csrf(html: &str) -> Result<CsrfInfo, SrunError> {
    csrf_from_document(&Html::parse_document(html))
}

// Only relative links to these authenticated pages are accepted. Remote or
// caller-supplied links are never used as mutation targets.
fn action_query<'a>(href: &'a str, path: &str) -> Option<&'a str> {
    let (actual, query) = href.split_once('?')?;
    (actual == path).then_some(query)
}

fn query_value(query: &str, name: &str) -> Option<String> {
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
}

fn cell_text(element: ElementRef<'_>) -> String {
    element.text().collect::<String>().trim().to_string()
}

// Read optional display fields by the server's table labels, not assumed
// column offsets. Pages without those columns still expose the real ID/MAC.
fn row_value(link: ElementRef<'_>, labels: &[&str]) -> String {
    let Some(row) = link.ancestors().filter_map(ElementRef::wrap)
        .find(|node| node.value().name() == "tr") else {
        return String::new();
    };
    let Some(table) = row.ancestors().filter_map(ElementRef::wrap)
        .find(|node| node.value().name() == "table") else {
        return String::new();
    };
    let Some(index) = table.select(&HEADERS).position(|header| {
        let text = cell_text(header);
        labels.iter().any(|label| text.eq_ignore_ascii_case(label))
    }) else {
        return String::new();
    };
    row.children().filter_map(ElementRef::wrap)
        .filter(|node| matches!(node.value().name(), "td" | "th"))
        .nth(index).map(cell_text).unwrap_or_default()
}

pub fn parse_home_page(html: &str) -> Result<(CsrfInfo, Vec<SessionInfo>), SrunError> {
    let document = Html::parse_document(html);
    let csrf = csrf_from_document(&document)?;
    let mut sessions = Vec::new();
    let mut seen = HashSet::new();
    for link in document.select(&LINKS) {
        let Some(query) = action_query(link.value().attr("href").unwrap_or_default(), "/home/delete") else {
            continue;
        };
        let (Some(id), Some(mac)) = (query_value(query, "id"), query_value(query, "user_mac")) else {
            continue;
        };
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) || !valid_mac(&mac) || !seen.insert(id.clone()) {
            continue;
        }
        sessions.push(SessionInfo {
            id,
            mac,
            ip: row_value(link, &["IP", "IP地址", "IP 地址", "IPv4地址", "IP address"]),
            started_at: row_value(link, &["上线时间", "登录时间", "开始时间", "Login time", "Start time"]),
            device: row_value(link, &["设备", "设备名称", "终端类型", "Device", "Device name"]),
        });
    }
    Ok((csrf, sessions))
}

pub fn parse_mac_auth_page(html: &str) -> Result<(CsrfInfo, Vec<MacAuthEntry>), SrunError> {
    let document = Html::parse_document(html);
    let csrf = csrf_from_document(&document)?;
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    for link in document.select(&LINKS) {
        let Some(query) = action_query(link.value().attr("href").unwrap_or_default(), "/user/delete-mac-auth") else {
            continue;
        };
        let Some(raw) = query_value(query, "mac") else { continue };
        if !valid_mac(&raw) {
            continue;
        }
        let mac = normalize_mac(&raw);
        if seen.insert(mac.clone()) {
            entries.push(MacAuthEntry {
                mac,
                raw,
                remark: row_value(link, &["备注", "备注信息", "Remark", "Description"]),
            });
        }
    }
    Ok((csrf, entries))
}

fn valid_mac(mac: &str) -> bool {
    let bytes = mac.as_bytes();
    bytes.len() == 17 && bytes.iter().enumerate().all(|(i, b)| {
        if i % 3 == 2 { matches!(*b, b':' | b'-') } else { b.is_ascii_hexdigit() }
    })
}

fn response_rejected(body: &str) -> bool {
    let body = body.to_ascii_lowercase();
    body.contains("alert-danger") || body.contains("error-summary")
}

pub struct SelfServiceClient {
    base_url: String,
    bind: BindOptions,
    timing: TimingConfig,
    http: reqwest::Client,
    authenticated: bool,
}

impl SelfServiceClient {
    pub fn new(bind: BindOptions) -> Result<Self, SrunError> {
        let bind = bind.normalized();
        Ok(Self {
            http: build_http_client(SELF_SERVICE_TIMEOUT, true, &bind)?,
            base_url: SELF_SERVICE_DOMAIN.to_string(),
            timing: TimingConfig::default(),
            bind,
            authenticated: false,
        })
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_string();
        self.authenticated = false;
        self
    }

    pub fn with_timing(mut self, timing: TimingConfig) -> Self {
        self.timing = timing;
        self
    }

    fn url(&self, path: &str) -> Result<Url, SrunError> {
        Url::parse(&format!("{}{path}", self.base_url))
            .map_err(|_| SrunError::SelfServiceUnreachable("invalid self-service URL".into()))
    }

    fn require_login(&self) -> Result<(), SrunError> {
        if self.authenticated { Ok(()) } else {
            Err(SrunError::SsoRedirectedToLogin("authenticate before accessing account sessions".into()))
        }
    }

    fn check_response(response: &reqwest::Response) -> Result<(), SrunError> {
        if response.url().path().contains("/login") || matches!(response.status().as_u16(), 401 | 403) {
            return Err(SrunError::SsoRedirectedToLogin("self-service login required".into()));
        }
        if !response.status().is_success() {
            return Err(SrunError::SelfServiceUnreachable(format!("HTTP {}", response.status().as_u16())));
        }
        Ok(())
    }

    async fn text(response: reqwest::Response) -> Result<String, SrunError> {
        response.text().await.map_err(|error| {
            SrunError::SelfServiceUnreachable(format!("service.nwafu read response: {}", request_error_message(error)))
        })
    }

    pub async fn sso_login_with_password(&mut self, username: &str, password: &str) -> Result<(), SrunError> {
        self.authenticated = false;
        // A fresh cookie jar prevents a failed account switch from retaining
        // another account's authenticated session.
        self.http = build_http_client(SELF_SERVICE_TIMEOUT, true, &self.bind)?;
        if self.base_url == SELF_SERVICE_DOMAIN {
            self.base_url = resolve_base_url(SELF_SERVICE_DOMAIN, SELF_SERVICE_FALLBACK, "/site/sso", "https", &self.bind).await;
        }
        let payload = if password.is_empty() {
            format!("zh-CN:{username}")
        } else {
            format!("zh-CN:{username}:{}", md5_hex(password))
        };
        let mut url = self.url("/site/sso")?;
        url.query_pairs_mut().append_pair("data", &STANDARD.encode(payload));
        let response = self.http.get(url).send().await.map_err(|error| {
            SrunError::SelfServiceUnreachable(format!("service.nwafu SSO: {}", request_error_message(error)))
        })?;
        Self::check_response(&response)?;
        if response_rejected(&Self::text(response).await?) {
            return Err(SrunError::SsoRedirectedToLogin("server rejected SSO".into()));
        }
        self.authenticated = true;
        Ok(())
    }

    async fn get_page(&self, path: &str) -> Result<String, SrunError> {
        self.require_login()?;
        let response = self.http.get(self.url(path)?).send().await.map_err(|error| {
            SrunError::SelfServiceUnreachable(format!("service.nwafu fetch page: {}", request_error_message(error)))
        })?;
        Self::check_response(&response)?;
        Self::text(response).await
    }

    async fn home(&self) -> Result<(CsrfInfo, Vec<SessionInfo>), SrunError> {
        parse_home_page(&self.get_page("/home").await?)
    }

    async fn mac_auth_page(&self) -> Result<(CsrfInfo, Vec<MacAuthEntry>), SrunError> {
        parse_mac_auth_page(&self.get_page("/user/mac-auth").await?)
    }

    pub async fn list_sessions(&self) -> Result<Vec<SessionInfo>, SrunError> {
        self.home().await.map(|(_, sessions)| sessions)
    }

    pub async fn list_mac_auth(&self) -> Result<Vec<MacAuthEntry>, SrunError> {
        self.mac_auth_page().await.map(|(_, entries)| entries)
    }

    /// Disconnects an authenticated account's real session. The caller's MAC
    /// must match a fresh account listing; only the server's spelling is sent.
    pub async fn end_session(&self, requested: &SessionInfo) -> Result<(), SrunError> {
        for attempt in 0..=KICK_RETRY {
            let (csrf, sessions) = self.home().await?;
            let Some(session) = sessions.iter().find(|s| s.id == requested.id) else {
                return if attempt > 0 { Ok(()) } else {
                    Err(SrunError::NoMatchingSession("session is no longer listed for this account".into()))
                };
            };
            if !mac_equal(&session.mac, &requested.mac) {
                return Err(SrunError::NoMatchingSession("session MAC changed; refresh the account list".into()));
            }
            let mut url = self.url("/home/delete")?;
            url.query_pairs_mut().append_pair("id", &session.id).append_pair("user_mac", &session.mac);
            let response = self.http.post(url)
                .header(REFERER, format!("{}/home", self.base_url))
                .form(&[(csrf.field_name.as_str(), csrf.token.as_str()), ("id", &session.id), ("user_mac", &session.mac)])
                .send().await;
            let response = match response {
                Ok(response) => response,
                Err(_) if attempt < KICK_RETRY => {
                    sleep(self.timing.kick_retry_gap).await;
                    continue;
                }
                Err(error) => return Err(SrunError::SelfServiceUnreachable(format!("service.nwafu disconnect: {}", request_error_message(error)))),
            };
            Self::check_response(&response)?;
            if response_rejected(&Self::text(response).await?) {
                return Err(SrunError::KickFailed("server rejected disconnect".into()));
            }
            if self.list_sessions().await?.iter().any(|s| s.id == session.id) {
                return Err(SrunError::KickFailed("session remains online after disconnect".into()));
            }
            return Ok(());
        }
        unreachable!("bounded disconnect attempts return on the final attempt")
    }

    pub async fn end_all_sessions(&self) -> Result<usize, SrunError> {
        let sessions = self.list_sessions().await?;
        let mut count = 0;
        for session in sessions {
            self.end_session(&session).await?;
            count += 1;
        }
        Ok(count)
    }

    pub async fn kick_all_by_mac(&self, mac: &str) -> Result<usize, SrunError> {
        if mac.is_empty() {
            return Err(SrunError::MacUndetected("device MAC is required for logout".into()));
        }
        let sessions = self.list_sessions().await?;
        let mut count = 0;
        for session in sessions.iter().filter(|session| mac_equal(&session.mac, mac)) {
            self.end_session(session).await?;
            count += 1;
        }
        Ok(count)
    }

    async fn post_mac_auth(&self, url: Url, form: &[(&str, &str)]) -> Result<(), SrunError> {
        self.require_login()?;
        let response = self.http.post(url)
            .header(REFERER, format!("{}/user/mac-auth", self.base_url))
            .form(form).send().await.map_err(|error| {
                SrunError::SelfServiceUnreachable(format!("service.nwafu MAC-Auth: {}", request_error_message(error)))
            })?;
        Self::check_response(&response)?;
        if response_rejected(&Self::text(response).await?) {
            return Err(SrunError::MacAuthFailed("server rejected MAC-Auth change".into()));
        }
        Ok(())
    }

    pub async fn bind_mac_auth(&self, mac: &str, remark: &str) -> Result<(), SrunError> {
        let mac = normalize_mac(mac);
        if !valid_mac(&mac) {
            return Err(SrunError::MacAuthFailed("invalid device MAC".into()));
        }
        let (csrf, entries) = self.mac_auth_page().await?;
        if entries.iter().any(|entry| entry.mac == mac) {
            return Ok(());
        }
        let remark = if remark.is_empty() { "nwafu-srun" } else { remark };
        self.post_mac_auth(self.url("/user/mac-auth")?, &[
            (&csrf.field_name, &csrf.token), ("MacAuth[mac]", &mac), ("MacAuth[remark]", remark),
        ]).await?;
        if !self.list_mac_auth().await?.iter().any(|entry| entry.mac == mac) {
            return Err(SrunError::MacAuthFailed("MAC is not listed after bind".into()));
        }
        Ok(())
    }

    pub async fn unbind_mac_auth(&self, mac: &str) -> Result<(), SrunError> {
        let mac = normalize_mac(mac);
        if !valid_mac(&mac) {
            return Err(SrunError::MacAuthFailed("invalid device MAC".into()));
        }
        let (csrf, entries) = self.mac_auth_page().await?;
        let Some(entry) = entries.iter().find(|entry| entry.mac == mac) else { return Ok(()) };
        let mut url = self.url("/user/delete-mac-auth")?;
        url.query_pairs_mut().append_pair("mac", &entry.raw);
        self.post_mac_auth(url, &[(&csrf.field_name, &csrf.token)]).await?;
        if self.list_mac_auth().await?.iter().any(|entry| entry.mac == mac) {
            return Err(SrunError::MacAuthFailed("MAC remains listed after unbind".into()));
        }
        Ok(())
    }
}
