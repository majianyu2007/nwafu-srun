use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::STANDARD, Engine};
use rand::{rngs::OsRng, RngCore};
use regex::Regex;
use reqwest::header::{HeaderValue, REFERER};
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use tokio::time::sleep;
use url::Url;

use super::bind::{build_http_client_with_options, BindOptions, NetworkOptions};
use super::client::TimingConfig;
use super::constants::{KICK_RETRY, SELF_SERVICE_DOMAIN, SELF_SERVICE_FALLBACK};
use super::crypto::md5_hex;
use super::dns::resolve_base_url_with_options;
use super::errors::SrunError;
use super::mac::{mac_equal, normalize_mac};
use super::redact::{redact_sensitive, request_error_message};

static META: LazyLock<Selector> = LazyLock::new(|| Selector::parse("meta[name][content]").unwrap());
static INPUT: LazyLock<Selector> = LazyLock::new(|| Selector::parse("input[name]").unwrap());
static LINKS: LazyLock<Selector> = LazyLock::new(|| Selector::parse("a[href]").unwrap());
static HEADERS: LazyLock<Selector> = LazyLock::new(|| Selector::parse("thead th").unwrap());
static EDITABLE_VALUE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".kv-editable-value").unwrap());
static TABLES: LazyLock<Selector> = LazyLock::new(|| Selector::parse("table").unwrap());
static TBODY_ROWS: LazyLock<Selector> = LazyLock::new(|| Selector::parse("tbody tr").unwrap());
static LIST_ITEMS: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("li.list-group-item").unwrap());
static MANUAL_OPEN: LazyLock<Selector> = LazyLock::new(|| Selector::parse("#manualOpen").unwrap());
static KV_PANEL_BEFORE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".kv-panel-before").unwrap());
static SUMMARY: LazyLock<Selector> = LazyLock::new(|| Selector::parse(".summary").unwrap());
static DETAIL_ROWS: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("table.detail-view tr").unwrap());
static PRODUCT_SRC_INPUT: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(r#"input[name="ChangeProductForm[src]"]"#).unwrap());
static PRODUCT_SRC_OPTION: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(r#"select[name="ChangeProductForm[src]"] option"#).unwrap());
static OPEN_LINK: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(r#"a[href="/user/open"]"#).unwrap());
static FEES_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"var\s+fees\s*=\s*(\{[^;]*\})").expect("fees regex"));
static SUMMARY_TOTAL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:共|of)\s*([\d,]+)\s*(?:条|items?)?").expect("summary total regex"));

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    pub ip: String,
    pub mac: String,
    pub started_at: String,
    pub device: String,
    #[serde(default)]
    pub in_bytes_text: String,
    #[serde(default)]
    pub out_bytes_text: String,
    #[serde(default)]
    pub product_name: String,
    #[serde(default)]
    pub billing_policy: String,
}

#[derive(Debug, Serialize)]
pub struct BypassReport {
    pub kicked: usize,
    pub sessions: Vec<SessionInfo>,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacAuthEntry {
    pub mac: String,
    pub remark: String,
    #[serde(default)]
    pub editable_key: String,
    #[serde(default)]
    pub editable_index: String,
    #[serde(skip)]
    pub raw: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacAuthOverview {
    pub global_enabled: Option<bool>,
    pub entries: Vec<MacAuthEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserProfile {
    pub username: String,
    pub real_name: String,
    pub user_group: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveProduct {
    pub id: String,
    pub name: String,
    pub billing_policy: String,
    pub used_traffic: String,
    pub used_duration: String,
    pub spend: String,
    pub balance: String,
    pub started_at: String,
    pub checkout_date: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeOverview {
    pub profile: UserProfile,
    pub user_status: String,
    pub can_manual_open: bool,
    pub active_products: Vec<ActiveProduct>,
    pub sessions: Vec<SessionInfo>,
    pub mac_auth: MacAuthOverview,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualOpenResult {
    pub success: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductOption {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextProductLog {
    pub from_product: String,
    pub to_product: String,
    pub effective_date: String,
    pub applied_at: String,
    pub status: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductTransferOverview {
    pub products: Vec<ProductOption>,
    pub fees: BTreeMap<String, String>,
    pub next_product_logs: Vec<NextProductLog>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductTransferTargets {
    pub src_id: String,
    pub transferable: bool,
    pub targets: Vec<ProductOption>,
    pub change_types: Vec<ProductOption>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageEntry {
    pub started_at: String,
    pub ended_at: String,
    pub mac: String,
    pub ip: String,
    pub product_name: String,
    pub balance: String,
    pub bytes: u64,
    pub bytes_text: String,
    pub seconds: u64,
    pub duration_text: String,
    pub cost: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageDailyBucket {
    pub date: String,
    pub bytes: u64,
    pub seconds: u64,
    pub sessions: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageDeviceBucket {
    pub mac: String,
    pub bytes: u64,
    pub seconds: u64,
    pub sessions: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageAnalytics {
    pub days: u32,
    pub total_count: usize,
    pub fetched_count: usize,
    pub truncated: bool,
    pub total_bytes: u64,
    pub total_seconds: u64,
    pub total_cost: f64,
    pub entries: Vec<UsageEntry>,
    pub daily_buckets: Vec<UsageDailyBucket>,
    pub device_buckets: Vec<UsageDeviceBucket>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckoutEntry {
    pub id: String,
    pub fee: String,
    pub realtime_fee: String,
    pub product_name: String,
    pub bytes: u64,
    pub bytes_text: String,
    pub seconds: u64,
    pub duration_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentEntry {
    pub amount: String,
    pub product_name: String,
    pub paid_at: String,
    pub operator: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BillingOverview {
    pub checkouts: Vec<CheckoutEntry>,
    pub payments: Vec<PaymentEntry>,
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
fn row_cell<'a>(link: ElementRef<'a>, labels: &[&str]) -> Option<ElementRef<'a>> {
    let row = link.ancestors().filter_map(ElementRef::wrap)
        .find(|node| node.value().name() == "tr")?;
    let table = row.ancestors().filter_map(ElementRef::wrap)
        .find(|node| node.value().name() == "table")?;
    let index = table.select(&HEADERS).position(|header| {
        let text = cell_text(header);
        labels.iter().any(|label| text.eq_ignore_ascii_case(label))
    })?;
    row.children().filter_map(ElementRef::wrap)
        .filter(|node| matches!(node.value().name(), "td" | "th"))
        .nth(index)
}

fn row_value(link: ElementRef<'_>, labels: &[&str]) -> String {
    row_cell(link, labels).map(cell_text).unwrap_or_default()
}

fn is_remark_chrome_token(token: &str) -> bool {
    matches!(
        token.to_ascii_lowercase().as_str(),
        "×" | "✕" | "✖"
            | "编辑"
            | "备注"
            | "备注信息"
            | "保存"
            | "取消"
            | "重置"
            | "提交"
            | "关闭"
            | "edit"
            | "remark"
            | "description"
            | "save"
            | "cancel"
            | "reset"
            | "submit"
            | "close"
    )
}

fn is_only_remark_chrome(tail: &str) -> bool {
    const TOKENS: &[&str] = &[
        "备注信息", "编辑", "备注", "保存", "取消", "重置", "提交", "关闭",
        "description", "remark", "cancel", "submit", "reset", "close", "edit", "save",
        "×", "✕", "✖",
    ];
    let mut rest = tail.trim();
    while !rest.is_empty() {
        let Some(len) = TOKENS.iter().find_map(|token| {
            if token.is_ascii() {
                (rest.len() >= token.len()
                    && rest.is_char_boundary(token.len())
                    && rest[..token.len()].eq_ignore_ascii_case(token))
                    .then_some(token.len())
            } else {
                rest.starts_with(token).then_some(token.len())
            }
        }) else {
            return false;
        };
        rest = rest[len..].trim_start();
    }
    true
}

/// Strips Yii2/Kartik x-editable inline popover chrome (`× 编辑 备注` etc.) and
/// normalizes unset placeholders (`(未设置)`, `未设置`, `(not set)`) to `""`.
pub fn sanitize_mac_auth_remark(raw: &str) -> String {
    let mut text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    while let Some(idx) = text.rfind(['×', '✕', '✖']) {
        let ch_len = text[idx..].chars().next().map_or(0, char::len_utf8);
        let after = &text[idx + ch_len..];
        if is_only_remark_chrome(after) {
            text.truncate(idx);
            text = text.trim_end().to_string();
        } else {
            break;
        }
    }
    let mut parts: Vec<&str> = text.split_whitespace().collect();
    while parts.last().is_some_and(|tok| is_remark_chrome_token(tok)) {
        parts.pop();
    }
    let cleaned = parts.join(" ");
    match cleaned.to_ascii_lowercase().as_str() {
        "" | "-" | "—" | "(未设置)" | "（未设置）" | "未设置" | "(not set)" | "not set" => String::new(),
        _ => cleaned,
    }
}

fn row_value_seq_or_label(link: ElementRef<'_>, col_seq: &str, labels: &[&str]) -> String {
    if let Some(row) = link
        .ancestors()
        .filter_map(ElementRef::wrap)
        .find(|node| node.value().name() == "tr")
    {
        if let Some(cell) = row
            .children()
            .filter_map(ElementRef::wrap)
            .find(|node| {
                matches!(node.value().name(), "td" | "th")
                    && node.value().attr("data-col-seq") == Some(col_seq)
            })
        {
            return cell_text(cell);
        }
    }
    row_value(link, labels)
}

fn table_headers(table: ElementRef<'_>) -> Vec<String> {
    table.select(&HEADERS).map(cell_text).collect()
}

fn td_by_seq_or_header(
    row: ElementRef<'_>,
    headers: &[String],
    col_seq: &str,
    labels: &[&str],
) -> String {
    let cells: Vec<ElementRef<'_>> = row
        .children()
        .filter_map(ElementRef::wrap)
        .filter(|node| matches!(node.value().name(), "td" | "th"))
        .collect();
    if let Some(cell) = cells
        .iter()
        .copied()
        .find(|node| node.value().attr("data-col-seq") == Some(col_seq))
    {
        return cell_text(cell);
    }
    if let Some(idx) = headers
        .iter()
        .position(|header| labels.iter().any(|label| header.eq_ignore_ascii_case(label)))
    {
        if let Some(cell) = cells.get(idx).copied() {
            return cell_text(cell);
        }
    }
    String::new()
}

fn extract_list_item_kv(item: ElementRef<'_>) -> Option<(String, String)> {
    let children: Vec<ElementRef<'_>> = item.children().filter_map(ElementRef::wrap).collect();
    if children.len() >= 2 {
        let key = cell_text(children[0]);
        let val = cell_text(*children.last()?);
        if !key.is_empty() {
            return Some((key, val));
        }
    }
    let full = cell_text(item);
    for sep in ['：', ':'] {
        if let Some((k, v)) = full.split_once(sep) {
            return Some((k.trim().to_string(), v.trim().to_string()));
        }
    }
    None
}

fn parse_summary_total(document: &Html) -> Option<usize> {
    for summary in document.select(&SUMMARY) {
        let text = cell_text(summary);
        if let Some(cap) = SUMMARY_TOTAL_RE.captures(&text).and_then(|c| c.get(1)) {
            let digits: String = cap.as_str().chars().filter(|c| c.is_ascii_digit()).collect();
            if let Ok(total) = digits.parse::<usize>() {
                return Some(total);
            }
        }
    }
    None
}

fn parse_u64_clean(raw: &str) -> Option<u64> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !matches!(c, ',' | '_' | ' '))
        .collect();
    cleaned.parse::<u64>().ok()
}

fn parse_f64_clean(raw: &str) -> f64 {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !matches!(c, ',' | '_' | ' ' | '¥' | '￥' | '元'))
        .collect();
    cleaned
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

fn parse_human_bytes(raw: &str) -> u64 {
    let cleaned: String = raw.trim().replace(',', "");
    if let Ok(exact) = cleaned.parse::<u64>() {
        return exact;
    }
    let lower = cleaned.to_ascii_lowercase();
    let num_end = lower
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(lower.len());
    let Ok(val) = lower[..num_end].parse::<f64>() else {
        return 0;
    };
    if !val.is_finite() || val < 0.0 {
        return 0;
    }
    let unit = lower[num_end..].trim();
    let mult = match unit {
        "tb" | "t" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        "gb" | "g" => 1024.0 * 1024.0 * 1024.0,
        "mb" | "m" => 1024.0 * 1024.0,
        "kb" | "k" => 1024.0,
        _ => 1.0,
    };
    (val * mult).round() as u64
}

fn parse_human_duration(raw: &str) -> u64 {
    let trimmed = raw.trim();
    if let Ok(exact) = trimmed.parse::<u64>() {
        return exact;
    }
    let mut total = 0u64;
    let mut num = String::new();
    let mut matched = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_digit() {
            num.push(ch);
            continue;
        }
        if !num.is_empty() {
            let n = num.parse::<u64>().unwrap_or(0);
            num.clear();
            match ch {
                '天' | '日' => {
                    total = total.saturating_add(n.saturating_mul(86_400));
                    matched = true;
                }
                '时' | 'h' | 'H' => {
                    total = total.saturating_add(n.saturating_mul(3600));
                    matched = true;
                }
                '分' | 'm' | 'M' => {
                    total = total.saturating_add(n.saturating_mul(60));
                    matched = true;
                }
                '秒' | 's' | 'S' => {
                    total = total.saturating_add(n);
                    matched = true;
                }
                _ => {}
            }
        }
    }
    if matched {
        return total;
    }
    let parts: Vec<&str> = trimmed.split(':').collect();
    if parts.len() == 3 {
        if let (Ok(h), Ok(m), Ok(s)) = (
            parts[0].trim().parse::<u64>(),
            parts[1].trim().parse::<u64>(),
            parts[2].trim().parse::<u64>(),
        ) {
            return h.saturating_mul(3600) + m.saturating_mul(60) + s;
        }
    }
    0
}

fn date_prefix(ts: &str) -> Option<String> {
    let trimmed = ts.trim();
    let prefix = trimmed.get(..10)?;
    let bytes = prefix.as_bytes();
    if bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        Some(prefix.to_string())
    } else {
        None
    }
}

/// Converts days since 1970-01-01 to proleptic Gregorian `(year, month, day)`.
fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year as i32, m as u32, d as u32)
}

fn shanghai_day_window(days: u32) -> (String, String) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let today = (secs + 8 * 3600).div_euclid(86_400);
    let start_day = today - i64::from(days.saturating_sub(1));
    let end_day = today + 1;
    let (sy, sm, sd) = civil_from_days(start_day);
    let (ey, em, ed) = civil_from_days(end_day);
    (
        format!("{sy:04}-{sm:02}-{sd:02} 00:00"),
        format!("{ey:04}-{em:02}-{ed:02} 00:00"),
    )
}

fn sort_numeric_options(options: &mut [ProductOption]) {
    options.sort_by(|a, b| {
        match (a.id.parse::<i64>(), b.id.parse::<i64>()) {
            (Ok(na), Ok(nb)) => na.cmp(&nb),
            _ => a.id.cmp(&b.id),
        }
    });
}

#[derive(Debug, Clone, Default)]
struct ParsedHome {
    profile_username: String,
    profile_real_name: String,
    user_status: String,
    can_manual_open: bool,
    sessions: Vec<SessionInfo>,
    active_products: Vec<ActiveProduct>,
}

fn parse_home_document(document: &Html) -> Result<(CsrfInfo, ParsedHome), SrunError> {
    let csrf = csrf_from_document(document)?;
    let mut parsed = ParsedHome {
        can_manual_open: document.select(&MANUAL_OPEN).next().is_some(),
        ..ParsedHome::default()
    };

    for item in document.select(&LIST_ITEMS) {
        if let Some((key, val)) = extract_list_item_kv(item) {
            let key_lower = key.to_ascii_lowercase();
            if key == "状态" || key_lower == "status" {
                if !val.is_empty() && parsed.user_status.is_empty() {
                    parsed.user_status = val;
                }
            } else if key == "用户名" || key_lower == "username" {
                if !val.is_empty() && parsed.profile_username.is_empty() {
                    parsed.profile_username = val;
                }
            } else if key == "姓名" || key_lower == "name" || key_lower == "real name" {
                if !val.is_empty() && parsed.profile_real_name.is_empty() {
                    parsed.profile_real_name = val;
                }
            }
        }
    }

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
        parsed.sessions.push(SessionInfo {
            id,
            mac,
            ip: row_value(link, &["IP", "IP地址", "IP 地址", "IPv4地址", "IP address"]),
            started_at: row_value(link, &["上线时间", "登录时间", "开始时间", "Login time", "Start time"]),
            device: row_value(link, &["设备", "设备名称", "终端类型", "Device", "Device name"]),
            in_bytes_text: row_value_seq_or_label(link, "5", &["v4入流量", "入流量", "下行流量", "In traffic"]),
            out_bytes_text: row_value_seq_or_label(link, "6", &["v4出流量", "出流量", "上行流量", "Out traffic"]),
            product_name: row_value_seq_or_label(link, "10", &["产品名称", "Product", "Product name"]),
            billing_policy: row_value_seq_or_label(link, "11", &["计费策略", "Billing policy", "Policy"]),
        });
    }

    for table in document.select(&TABLES) {
        let headers = table_headers(table);
        let has_product_name = headers
            .iter()
            .any(|h| h == "产品名称" || h.eq_ignore_ascii_case("product") || h.eq_ignore_ascii_case("product name"));
        let has_product_metrics = headers.iter().any(|h| {
            matches!(
                h.as_str(),
                "已用流量" | "已用时长" | "结算日期" | "产品余额" | "消费额" | "产品开始时间"
            )
        });
        let has_session_kick = table
            .select(&LINKS)
            .any(|l| l.value().attr("href").is_some_and(|h| h.starts_with("/home/delete")));
        if !has_product_name || !has_product_metrics || has_session_kick {
            continue;
        }
        for row in table.select(&TBODY_ROWS) {
            let td_count = row
                .children()
                .filter_map(ElementRef::wrap)
                .filter(|n| n.value().name() == "td")
                .count();
            if td_count < 2 {
                continue;
            }
            let name = td_by_seq_or_header(row, &headers, "1", &["产品名称", "Product", "Product name"]);
            if name.is_empty() {
                continue;
            }
            let id = row.value().attr("data-key").unwrap_or_default().trim().to_string();
            parsed.active_products.push(ActiveProduct {
                id,
                name,
                billing_policy: td_by_seq_or_header(row, &headers, "2", &["计费策略", "Billing policy"]),
                used_traffic: td_by_seq_or_header(row, &headers, "3", &["已用流量", "Used traffic"]),
                used_duration: td_by_seq_or_header(row, &headers, "4", &["已用时长", "Used duration"]),
                spend: td_by_seq_or_header(row, &headers, "6", &["消费额", "Spend", "Cost"]),
                balance: td_by_seq_or_header(row, &headers, "7", &["产品余额", "Product balance"]),
                started_at: td_by_seq_or_header(row, &headers, "10", &["产品开始时间", "Start date"]),
                checkout_date: td_by_seq_or_header(row, &headers, "11", &["结算日期", "Checkout date"]),
            });
        }
        if !parsed.active_products.is_empty() {
            break;
        }
    }

    Ok((csrf, parsed))
}

pub fn parse_home_page(html: &str) -> Result<(CsrfInfo, Vec<SessionInfo>), SrunError> {
    let document = Html::parse_document(html);
    let (csrf, parsed) = parse_home_document(&document)?;
    Ok((csrf, parsed.sessions))
}

pub fn parse_user_profile(html: &str) -> UserProfile {
    let document = Html::parse_document(html);
    let mut profile = UserProfile::default();
    for row in document.select(&DETAIL_ROWS) {
        let mut th_text = None;
        let mut td_text = None;
        for child in row.children().filter_map(ElementRef::wrap) {
            match child.value().name() {
                "th" if th_text.is_none() => th_text = Some(cell_text(child)),
                "td" if td_text.is_none() => td_text = Some(cell_text(child)),
                _ => {}
            }
        }
        let (Some(key), Some(val)) = (th_text, td_text) else {
            continue;
        };
        let lower = key.to_ascii_lowercase();
        if key == "用户名" || lower == "username" {
            profile.username = val;
        } else if key == "姓名" || lower == "name" || lower == "real name" {
            profile.real_name = val;
        } else if key == "用户组" || lower == "user group" || lower == "group" {
            profile.user_group = val;
        }
    }
    profile
}

fn parse_global_mac_auth_enabled(document: &Html) -> Option<bool> {
    if let Some(link) = document.select(&OPEN_LINK).next() {
        let title = link.value().attr("title").unwrap_or_default().to_ascii_lowercase();
        let text = cell_text(link).to_ascii_lowercase();
        let combined = format!("{title} {text}");
        if combined.contains("关闭") || combined.contains("disable") || combined.contains("close") {
            return Some(true);
        }
        if combined.contains("开启") || combined.contains("enable") || combined.contains("open") {
            return Some(false);
        }
    }
    for panel in document.select(&KV_PANEL_BEFORE) {
        let text = cell_text(panel);
        if text.contains("无感知认证") || text.to_ascii_lowercase().contains("mac") {
            if let Some(span) = panel
                .children()
                .filter_map(ElementRef::wrap)
                .find(|n| n.value().name() == "span")
            {
                let span_text = cell_text(span).to_ascii_lowercase();
                if span_text.contains("开启") || span_text.contains("enabled") || span_text == "on" {
                    return Some(true);
                }
                if span_text.contains("关闭") || span_text.contains("disabled") || span_text == "off" {
                    return Some(false);
                }
            }
        }
    }
    None
}

pub fn parse_mac_auth_overview(html: &str) -> Result<(CsrfInfo, MacAuthOverview), SrunError> {
    let document = Html::parse_document(html);
    let csrf = csrf_from_document(&document)?;
    let global_enabled = parse_global_mac_auth_enabled(&document);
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
            let remark = row_cell(link, &["备注", "备注信息", "Remark", "Description"])
                .map(|cell| {
                    let raw_text = cell
                        .select(&EDITABLE_VALUE)
                        .next()
                        .map(cell_text)
                        .unwrap_or_else(|| cell_text(cell));
                    sanitize_mac_auth_remark(&raw_text)
                })
                .unwrap_or_default();
            let mut editable_key = String::new();
            let mut editable_index = String::new();
            if let Some(row) = link
                .ancestors()
                .filter_map(ElementRef::wrap)
                .find(|node| node.value().name() == "tr")
            {
                for input in row.select(&INPUT) {
                    let name = input.value().attr("name").unwrap_or_default();
                    let val = input.value().attr("value").unwrap_or_default().trim();
                    if name == "editableKey" && !val.is_empty() {
                        editable_key = val.to_string();
                    } else if name == "editableIndex" && !val.is_empty() {
                        editable_index = val.to_string();
                    }
                }
                if editable_key.is_empty() {
                    if let Some(data_key) = row.value().attr("data-key").map(str::trim).filter(|s| !s.is_empty()) {
                        editable_key = data_key.to_string();
                    }
                }
            }
            entries.push(MacAuthEntry {
                mac,
                raw,
                remark,
                editable_key,
                editable_index,
            });
        }
    }
    Ok((csrf, MacAuthOverview { global_enabled, entries }))
}

pub fn parse_mac_auth_page(html: &str) -> Result<(CsrfInfo, Vec<MacAuthEntry>), SrunError> {
    let (csrf, overview) = parse_mac_auth_overview(html)?;
    Ok((csrf, overview.entries))
}

pub fn parse_product_transfer_page(
    html: &str,
) -> Result<(CsrfInfo, ProductTransferOverview), SrunError> {
    let document = Html::parse_document(html);
    let csrf = csrf_from_document(&document)?;
    let mut products = Vec::new();
    let mut seen_ids = HashSet::new();

    for input in document.select(&PRODUCT_SRC_INPUT) {
        let id = input.value().attr("value").unwrap_or_default().trim().to_string();
        if id.is_empty() || !seen_ids.insert(id.clone()) {
            continue;
        }
        let name = input
            .ancestors()
            .filter_map(ElementRef::wrap)
            .find(|node| node.value().name() == "label")
            .map(cell_text)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                input.parent().and_then(ElementRef::wrap).map(cell_text).filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| id.clone());
        products.push(ProductOption { id, name });
    }
    if products.is_empty() {
        for opt in document.select(&PRODUCT_SRC_OPTION) {
            let id = opt.value().attr("value").unwrap_or_default().trim().to_string();
            let name = cell_text(opt);
            if !id.is_empty() && !name.is_empty() && seen_ids.insert(id.clone()) {
                products.push(ProductOption { id, name });
            }
        }
    }

    let mut fees = BTreeMap::new();
    if let Some(cap) = FEES_RE.captures(html).and_then(|c| c.get(1)) {
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(cap.as_str()) {
            for (k, v) in map {
                let fee_str = match v {
                    serde_json::Value::String(s) => s,
                    serde_json::Value::Number(n) => n.to_string(),
                    _ => continue,
                };
                fees.insert(k, fee_str);
            }
        }
    }

    let mut next_product_logs = Vec::new();
    for table in document.select(&TABLES) {
        let headers = table_headers(table);
        let is_next_log = headers
            .iter()
            .any(|h| h == "转移前产品" || h == "转移后产品")
            || table.value().attr("class").is_some_and(|c| c.contains("detail-view") && !headers.is_empty());
        if !is_next_log {
            continue;
        }
        for row in table.select(&TBODY_ROWS) {
            let cells: Vec<ElementRef<'_>> = row
                .children()
                .filter_map(ElementRef::wrap)
                .filter(|n| n.value().name() == "td")
                .collect();
            if cells.len() < 5 {
                continue;
            }
            let get = |idx: usize, labels: &[&str]| {
                if let Some(h_idx) = headers
                    .iter()
                    .position(|h| labels.iter().any(|l| h.eq_ignore_ascii_case(l)))
                {
                    cells.get(h_idx).copied().map(cell_text).unwrap_or_default()
                } else {
                    cells.get(idx).copied().map(cell_text).unwrap_or_default()
                }
            };
            let from_product = get(0, &["转移前产品", "From product"]);
            let to_product = get(1, &["转移后产品", "To product"]);
            if from_product.is_empty() && to_product.is_empty() {
                continue;
            }
            next_product_logs.push(NextProductLog {
                from_product,
                to_product,
                effective_date: get(2, &["转移日期", "Effective date"]),
                applied_at: get(3, &["申请时间", "Applied at"]),
                status: get(4, &["转移状态", "Status"]),
            });
        }
    }

    Ok((
        csrf,
        ProductTransferOverview {
            products,
            fees,
            next_product_logs,
        },
    ))
}

pub fn parse_product_transfer_targets(
    src_id: &str,
    body: &str,
) -> Result<ProductTransferTargets, SrunError> {
    let value: serde_json::Value = serde_json::from_str(body)
        .map_err(|_| SrunError::SelfServiceUnreachable("invalid product-info response".into()))?;
    let mut targets = Vec::new();
    if let Some(serde_json::Value::Object(map)) = value.get("products") {
        for (id, name_val) in map {
            let name = name_val.as_str().unwrap_or_default().trim().to_string();
            if !id.trim().is_empty() && !name.is_empty() {
                targets.push(ProductOption {
                    id: id.trim().to_string(),
                    name,
                });
            }
        }
    }
    sort_numeric_options(&mut targets);

    let mut change_types = Vec::new();
    if let Some(serde_json::Value::Object(map)) = value.get("type") {
        for (id, name_val) in map {
            let name = name_val.as_str().unwrap_or_default().trim().to_string();
            if !id.trim().is_empty() && !name.is_empty() {
                change_types.push(ProductOption {
                    id: id.trim().to_string(),
                    name,
                });
            }
        }
    }
    sort_numeric_options(&mut change_types);

    Ok(ProductTransferTargets {
        src_id: src_id.trim().to_string(),
        transferable: !targets.is_empty(),
        targets,
        change_types,
    })
}

pub fn parse_usage_detail_page(html: &str) -> (usize, Vec<UsageEntry>) {
    let document = Html::parse_document(html);
    let summary_total = parse_summary_total(&document);
    let mut entries = Vec::new();
    for table in document.select(&TABLES) {
        let headers = table_headers(table);
        let is_detail = headers.iter().any(|h| h == "下线时间" || h == "上线时间")
            && headers.iter().any(|h| h == "总流量" || h == "时长");
        if !is_detail {
            continue;
        }
        for row in table.select(&TBODY_ROWS) {
            let cells: Vec<ElementRef<'_>> = row
                .children()
                .filter_map(ElementRef::wrap)
                .filter(|n| n.value().name() == "td")
                .collect();
            if cells.len() < 4 {
                continue;
            }
            let started_at = td_by_seq_or_header(row, &headers, "1", &["上线时间", "Start time"]);
            let ended_at = td_by_seq_or_header(row, &headers, "2", &["下线时间", "End time"]);
            let raw_mac = td_by_seq_or_header(row, &headers, "3", &["mac地址", "MAC地址", "MAC"]);
            let mac = if valid_mac(&raw_mac) {
                normalize_mac(&raw_mac)
            } else {
                raw_mac.trim().to_ascii_lowercase()
            };
            let ip = td_by_seq_or_header(row, &headers, "5", &["IP地址", "IP"]);
            let product_name = td_by_seq_or_header(row, &headers, "10", &["产品名称", "产品", "Product"]);
            let balance = td_by_seq_or_header(row, &headers, "12", &["当前余额", "余额", "Balance"]);
            let raw_bytes_str = td_by_seq_or_header(row, &headers, "14", &[]);
            let bytes_text = td_by_seq_or_header(row, &headers, "15", &["总流量", "Traffic"]);
            let bytes = parse_u64_clean(&raw_bytes_str).unwrap_or_else(|| parse_human_bytes(&bytes_text));
            let raw_secs_str = td_by_seq_or_header(row, &headers, "16", &[]);
            let duration_text = td_by_seq_or_header(row, &headers, "17", &["时长", "Duration"]);
            let seconds =
                parse_u64_clean(&raw_secs_str).unwrap_or_else(|| parse_human_duration(&duration_text));
            let cost_str = td_by_seq_or_header(row, &headers, "18", &["消费额", "Cost"]);
            let cost = parse_f64_clean(&cost_str);

            if started_at.is_empty() && ended_at.is_empty() && ip.is_empty() && bytes == 0 && seconds == 0 {
                continue;
            }
            entries.push(UsageEntry {
                started_at,
                ended_at,
                mac,
                ip,
                product_name,
                balance,
                bytes,
                bytes_text,
                seconds,
                duration_text,
                cost,
            });
        }
        break;
    }
    let total = summary_total.unwrap_or(entries.len());
    (total, entries)
}

pub fn aggregate_usage_analytics(
    days: u32,
    total_count: usize,
    entries: Vec<UsageEntry>,
) -> UsageAnalytics {
    let fetched_count = entries.len();
    let total_count = total_count.max(fetched_count);
    let mut total_bytes = 0u64;
    let mut total_seconds = 0u64;
    let mut total_cost = 0.0f64;
    let mut daily_map: BTreeMap<String, UsageDailyBucket> = BTreeMap::new();
    let mut device_map: BTreeMap<String, UsageDeviceBucket> = BTreeMap::new();

    for entry in &entries {
        total_bytes = total_bytes.saturating_add(entry.bytes);
        total_seconds = total_seconds.saturating_add(entry.seconds);
        total_cost += entry.cost;

        if let Some(date) = date_prefix(&entry.ended_at).or_else(|| date_prefix(&entry.started_at)) {
            let bucket = daily_map.entry(date.clone()).or_insert(UsageDailyBucket {
                date,
                bytes: 0,
                seconds: 0,
                sessions: 0,
            });
            bucket.bytes = bucket.bytes.saturating_add(entry.bytes);
            bucket.seconds = bucket.seconds.saturating_add(entry.seconds);
            bucket.sessions += 1;
        }

        let mac_key = if entry.mac.is_empty() {
            "unknown".to_string()
        } else {
            entry.mac.clone()
        };
        let dev = device_map.entry(mac_key.clone()).or_insert(UsageDeviceBucket {
            mac: mac_key,
            bytes: 0,
            seconds: 0,
            sessions: 0,
        });
        dev.bytes = dev.bytes.saturating_add(entry.bytes);
        dev.seconds = dev.seconds.saturating_add(entry.seconds);
        dev.sessions += 1;
    }

    let daily_buckets: Vec<UsageDailyBucket> = daily_map.into_values().collect();
    let mut device_buckets: Vec<UsageDeviceBucket> = device_map.into_values().collect();
    device_buckets.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.mac.cmp(&b.mac)));
    let total_cost = (total_cost * 100.0).round() / 100.0;

    UsageAnalytics {
        days,
        total_count,
        fetched_count,
        truncated: total_count > fetched_count,
        total_bytes,
        total_seconds,
        total_cost,
        entries,
        daily_buckets,
        device_buckets,
    }
}

pub fn parse_checkout_page(html: &str) -> (usize, Vec<CheckoutEntry>) {
    let document = Html::parse_document(html);
    let summary_total = parse_summary_total(&document);
    let mut entries = Vec::new();
    for table in document.select(&TABLES) {
        let headers = table_headers(table);
        let is_checkout = headers.iter().any(|h| h == "实时费用" || h == "费用")
            && headers.iter().any(|h| h == "总流量" || h == "时长");
        if !is_checkout {
            continue;
        }
        for (idx, row) in table.select(&TBODY_ROWS).enumerate() {
            let cells: Vec<ElementRef<'_>> = row
                .children()
                .filter_map(ElementRef::wrap)
                .filter(|n| n.value().name() == "td")
                .collect();
            if cells.len() < 4 {
                continue;
            }
            let id = row
                .value()
                .attr("data-key")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| (idx + 1).to_string());
            let fee = td_by_seq_or_header(row, &headers, "2", &["费用", "Fee"]);
            let realtime_fee = td_by_seq_or_header(row, &headers, "3", &["实时费用", "Realtime fee"]);
            let product_name = td_by_seq_or_header(row, &headers, "4", &["产品", "产品名称", "Product"]);
            let raw_bytes_str = td_by_seq_or_header(row, &headers, "6", &[]);
            let bytes_text = td_by_seq_or_header(row, &headers, "7", &["总流量", "Traffic"]);
            let bytes = parse_u64_clean(&raw_bytes_str).unwrap_or_else(|| parse_human_bytes(&bytes_text));
            let raw_secs_str = td_by_seq_or_header(row, &headers, "8", &[]);
            let duration_text = td_by_seq_or_header(row, &headers, "9", &["时长", "Duration"]);
            let seconds =
                parse_u64_clean(&raw_secs_str).unwrap_or_else(|| parse_human_duration(&duration_text));
            if product_name.is_empty() && bytes == 0 && seconds == 0 && fee.is_empty() {
                continue;
            }
            entries.push(CheckoutEntry {
                id,
                fee,
                realtime_fee,
                product_name,
                bytes,
                bytes_text,
                seconds,
                duration_text,
            });
        }
        break;
    }
    let total = summary_total.unwrap_or(entries.len());
    (total, entries)
}

pub fn parse_pay_page(html: &str) -> (usize, Vec<PaymentEntry>) {
    let document = Html::parse_document(html);
    let summary_total = parse_summary_total(&document);
    let mut entries = Vec::new();
    for table in document.select(&TABLES) {
        let headers = table_headers(table);
        let is_pay = headers.iter().any(|h| h == "缴费金额" || h == "缴费时间");
        if !is_pay {
            continue;
        }
        for row in table.select(&TBODY_ROWS) {
            let cells: Vec<ElementRef<'_>> = row
                .children()
                .filter_map(ElementRef::wrap)
                .filter(|n| n.value().name() == "td")
                .collect();
            if cells.len() < 3 {
                continue;
            }
            let amount = td_by_seq_or_header(row, &headers, "2", &["缴费金额", "Amount"]);
            let product_name = td_by_seq_or_header(row, &headers, "5", &["产品", "产品名称", "Product"]);
            let paid_at = td_by_seq_or_header(row, &headers, "6", &["缴费时间", "Paid at", "Time"]);
            let operator = td_by_seq_or_header(row, &headers, "7", &["管理员", "Operator", "Admin"]);
            if amount.is_empty() && paid_at.is_empty() {
                continue;
            }
            entries.push(PaymentEntry {
                amount,
                product_name,
                paid_at,
                operator,
            });
        }
        break;
    }
    let total = summary_total.unwrap_or(entries.len());
    (total, entries)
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
    network: NetworkOptions,
    base_url_pinned: bool,
    timing: TimingConfig,
    http: reqwest::Client,
    authenticated: bool,
}

impl SelfServiceClient {
    pub fn new(bind: BindOptions) -> Result<Self, SrunError> {
        Self::new_with_options(bind, NetworkOptions::default())
    }

    pub fn new_with_options(bind: BindOptions, network: NetworkOptions) -> Result<Self, SrunError> {
        let bind = bind.normalized();
        let network = network.normalized();
        let base_url = network
            .custom_selfservice_url()
            .unwrap_or(SELF_SERVICE_DOMAIN)
            .to_string();
        Ok(Self {
            http: build_http_client_with_options(true, &bind, &network)?,
            base_url,
            timing: TimingConfig::default(),
            bind,
            network,
            base_url_pinned: false,
            authenticated: false,
        })
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_string();
        self.base_url_pinned = true;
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
        self.http = build_http_client_with_options(true, &self.bind, &self.network)?;
        if !self.base_url_pinned {
            self.base_url = resolve_base_url_with_options(
                self.network.custom_selfservice_url().unwrap_or(""),
                SELF_SERVICE_DOMAIN,
                SELF_SERVICE_FALLBACK,
                "/site/sso",
                "https",
                &self.bind,
                &self.network,
            )
            .await;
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

    /// Mirrors CLI bypass: remove the numerically middle session of each
    /// matching multi-session MAC, verify removal, then unbind the local MAC.
    /// An empty filter explicitly selects every device on this account.
    pub async fn bypass(&self, mac_filter: &str, max_retries: u32) -> Result<BypassReport, SrunError> {
        let filter = normalize_mac(mac_filter);
        if !mac_filter.is_empty() && !valid_mac(&filter) {
            return Err(SrunError::MacUndetected("a valid device MAC is required for bypass".into()));
        }
        let (mut csrf, mut sessions) = self.home().await?;
        if sessions.is_empty() {
            return Err(SrunError::NoSessionsToKick);
        }
        let mut groups: BTreeMap<String, Vec<&SessionInfo>> = BTreeMap::new();
        for session in &sessions {
            let mac = normalize_mac(&session.mac);
            if filter.is_empty() || mac == filter {
                groups.entry(mac).or_default().push(session);
            }
        }
        if groups.is_empty() {
            return Err(SrunError::NoMatchingSession("device is not listed for this account".into()));
        }
        let mut targets = Vec::new();
        for mut group in groups.into_values() {
            if group.len() <= 1 {
                continue;
            }
            group.sort_unstable_by(|a, b| {
                let a = a.id.trim_start_matches('0');
                let b = b.id.trim_start_matches('0');
                a.len().cmp(&b.len()).then_with(|| a.cmp(b))
            });
            let middle = group[group.len() / 2];
            targets.push((middle.id.clone(), middle.mac.clone()));
        }
        let max_retries = if max_retries == 0 { 3 } else { max_retries };
        let mut kicked = 0;
        for (id, mac) in targets {
            for attempt in 0..max_retries {
                let Some(current) = sessions.iter().find(|session| session.id == id) else { break };
                if !mac_equal(&current.mac, &mac) {
                    return Err(SrunError::NoMatchingSession("session MAC changed during bypass".into()));
                }
                let fake_mac = loop {
                    let mut bytes = [0u8; 6];
                    OsRng.try_fill_bytes(&mut bytes)
                        .map_err(|_| SrunError::Internal("cannot generate random bypass MAC".into()))?;
                    bytes[0] = (bytes[0] | 0x02) & 0xfe;
                    let candidate = format!("{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
                        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]);
                    if !mac_equal(&candidate, &mac) { break candidate; }
                };
                let request = async {
                    let mut url = self.url("/home/delete")?;
                    url.query_pairs_mut().append_pair("id", &id).append_pair("user_mac", &fake_mac);
                    let response = self.http.post(url)
                        .header(REFERER, format!("{}/home", self.base_url))
                        .form(&[(&*csrf.field_name, &*csrf.token), ("id", &id), ("user_mac", &fake_mac)])
                        .send().await.map_err(|error| SrunError::SelfServiceUnreachable(
                            format!("service.nwafu bypass: {}", request_error_message(error))))?;
                    Self::check_response(&response)?;
                    if response_rejected(&Self::text(response).await?) {
                        return Err(SrunError::KickFailed("server rejected bypass request".into()));
                    }
                    Ok(())
                }.await;
                if matches!(&request, Err(SrunError::SsoRedirectedToLogin(_))) {
                    return Err(request.unwrap_err());
                }
                sleep(self.timing.bypass_verify_gap).await;
                (csrf, sessions) = self.home().await?;
                if !sessions.iter().any(|session| session.id == id) {
                    kicked += 1;
                    break;
                }
                if attempt + 1 == max_retries {
                    return Err(request.err().unwrap_or_else(|| SrunError::KickFailed(
                        format!("bypass session {id} remains online after {max_retries} attempts"))));
                }
                sleep(self.timing.kick_retry_gap).await;
            }
        }
        let warning = if filter.is_empty() {
            None
        } else {
            self.unbind_mac_auth(&filter).await.err()
                .map(|error| super::redact::redact_sensitive(&error.to_string()))
        };
        Ok(BypassReport { kicked, sessions, warning })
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

    /// Disconnects every online session whose MAC differs from `own_mac`.
    pub async fn end_other_sessions(&self, own_mac: &str) -> Result<usize, SrunError> {
        let own = normalize_mac(own_mac);
        if !valid_mac(&own) {
            return Err(SrunError::MacUndetected(
                "Local MAC unavailable; refresh connection status first".into(),
            ));
        }
        let sessions = self.list_sessions().await?;
        let mut count = 0;
        for session in sessions
            .into_iter()
            .filter(|session| !mac_equal(&session.mac, &own))
        {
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

    pub async fn mac_auth_overview(&self) -> Result<MacAuthOverview, SrunError> {
        parse_mac_auth_overview(&self.get_page("/user/mac-auth").await?).map(|(_, overview)| overview)
    }

    pub async fn home_overview(&self) -> Result<HomeOverview, SrunError> {
        self.require_login()?;
        let (home_html, users_html, mac_html) = tokio::try_join!(
            self.get_page("/home"),
            self.get_page("/users"),
            self.get_page("/user/mac-auth"),
        )?;
        let (_, parsed_home) = parse_home_document(&Html::parse_document(&home_html))?;
        let mut profile = parse_user_profile(&users_html);
        if profile.username.is_empty() {
            profile.username = parsed_home.profile_username;
        }
        if profile.real_name.is_empty() {
            profile.real_name = parsed_home.profile_real_name;
        }
        let (_, mac_auth) = parse_mac_auth_overview(&mac_html)?;
        Ok(HomeOverview {
            profile,
            user_status: parsed_home.user_status,
            can_manual_open: parsed_home.can_manual_open,
            active_products: parsed_home.active_products,
            sessions: parsed_home.sessions,
            mac_auth,
        })
    }

    pub async fn manual_open(&self) -> Result<ManualOpenResult, SrunError> {
        let home_html = self.get_page("/home").await?;
        let csrf = parse_csrf(&home_html)?;
        let mut req = self
            .http
            .post(self.url("/home/manual-open")?)
            .header(REFERER, format!("{}/home", self.base_url))
            .header("X-Requested-With", "XMLHttpRequest");
        if let Ok(token) = HeaderValue::from_str(&csrf.token) {
            req = req.header("X-CSRF-Token", token);
        }
        let response = req
            .form(&[(csrf.field_name.as_str(), csrf.token.as_str())])
            .send()
            .await
            .map_err(|error| {
                SrunError::SelfServiceUnreachable(format!(
                    "service.nwafu manual-open: {}",
                    request_error_message(error)
                ))
            })?;
        Self::check_response(&response)?;
        let body = Self::text(response).await?;
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) {
            let success = json.get("success").and_then(|v| v.as_bool()).unwrap_or(false);
            let message = json
                .get("message")
                .and_then(|v| v.as_str())
                .map(redact_sensitive)
                .unwrap_or_default();
            return Ok(ManualOpenResult { success, message });
        }
        if response_rejected(&body) {
            return Err(SrunError::Internal("server rejected account reopen request".into()));
        }
        Ok(ManualOpenResult {
            success: true,
            message: String::new(),
        })
    }

    pub async fn toggle_global_mac_auth(&self) -> Result<MacAuthOverview, SrunError> {
        self.require_login()?;
        let response = self
            .http
            .get(self.url("/user/open")?)
            .header(REFERER, format!("{}/user/mac-auth", self.base_url))
            .send()
            .await
            .map_err(|error| {
                SrunError::SelfServiceUnreachable(format!(
                    "service.nwafu toggle MAC-Auth: {}",
                    request_error_message(error)
                ))
            })?;
        Self::check_response(&response)?;
        if response_rejected(&Self::text(response).await?) {
            return Err(SrunError::MacAuthFailed(
                "server rejected global MAC-Auth toggle".into(),
            ));
        }
        self.mac_auth_overview().await
    }

    pub async fn add_mac_auth(&self, mac: &str, remark: &str) -> Result<MacAuthOverview, SrunError> {
        let mac = normalize_mac(mac);
        if !valid_mac(&mac) {
            return Err(SrunError::MacAuthFailed("invalid device MAC".into()));
        }
        let remark = remark.trim();
        if remark.is_empty() {
            return Err(SrunError::MacAuthFailed(
                "device remark is required for MAC-Auth".into(),
            ));
        }
        if remark.chars().count() > 128 {
            return Err(SrunError::MacAuthFailed(
                "device remark must be at most 128 characters".into(),
            ));
        }
        self.bind_mac_auth(&mac, remark).await?;
        self.mac_auth_overview().await
    }

    pub async fn update_mac_auth_remark(
        &self,
        mac: &str,
        remark: &str,
        editable_key: Option<&str>,
        editable_index: Option<&str>,
    ) -> Result<MacAuthOverview, SrunError> {
        let mac = normalize_mac(mac);
        if !valid_mac(&mac) {
            return Err(SrunError::MacAuthFailed("invalid device MAC".into()));
        }
        let remark = remark.trim();
        if remark.chars().count() > 128 {
            return Err(SrunError::MacAuthFailed(
                "device remark must be at most 128 characters".into(),
            ));
        }
        // Srun4k's Yii2 Kartik editable endpoint enforces a `required` validator
        // on `remark`; send "-" to clear cleanly (read back as "" by sanitize_mac_auth_remark).
        let wire_remark = if remark.is_empty() { "-" } else { remark };
        let (csrf, overview) = parse_mac_auth_overview(&self.get_page("/user/mac-auth").await?)?;
        let entry = overview
            .entries
            .iter()
            .find(|entry| entry.mac == mac)
            .ok_or_else(|| SrunError::MacAuthFailed("MAC is not listed on self-service".into()))?;
        let key = if !entry.editable_key.is_empty() {
            entry.editable_key.as_str()
        } else {
            editable_key.unwrap_or_default().trim()
        };
        let index = if !entry.editable_index.is_empty() {
            entry.editable_index.as_str()
        } else {
            editable_index.unwrap_or_default().trim()
        };
        if key.is_empty() || index.is_empty() {
            return Err(SrunError::MacAuthFailed(
                "missing editable row metadata for MAC-Auth remark update".into(),
            ));
        }
        let response = self
            .http
            .post(self.url("/user/mac-auth")?)
            .header(REFERER, format!("{}/user/mac-auth", self.base_url))
            .header("X-Requested-With", "XMLHttpRequest")
            .form(&[
                (csrf.field_name.as_str(), csrf.token.as_str()),
                ("hasEditable", "1"),
                ("editableIndex", index),
                ("editableKey", key),
                ("editableAttribute", "remark"),
                ("mac", entry.mac.as_str()),
                ("remark", wire_remark),
            ])
            .send()
            .await
            .map_err(|error| {
                SrunError::SelfServiceUnreachable(format!(
                    "service.nwafu update MAC remark: {}",
                    request_error_message(error)
                ))
            })?;
        Self::check_response(&response)?;
        let body = Self::text(response).await?;
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) {
            if let Some(msg) = json
                .get("message")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Err(SrunError::MacAuthFailed(redact_sensitive(msg)));
            }
        } else if response_rejected(&body) {
            return Err(SrunError::MacAuthFailed(
                "server rejected MAC-Auth remark update".into(),
            ));
        }
        self.mac_auth_overview().await
    }

    pub async fn fetch_product_transfer(&self) -> Result<ProductTransferOverview, SrunError> {
        let html = self.get_page("/product/change-product").await?;
        parse_product_transfer_page(&html).map(|(_, overview)| overview)
    }

    pub async fn product_transfer_targets(
        &self,
        src_id: &str,
    ) -> Result<ProductTransferTargets, SrunError> {
        self.require_login()?;
        let src_id = src_id.trim();
        if src_id.is_empty() || !src_id.bytes().all(|b| b.is_ascii_digit()) {
            return Err(SrunError::Internal("invalid source product ID".into()));
        }
        let mut url = self.url("/product/product-info")?;
        url.query_pairs_mut().append_pair("id", src_id);
        let response = self
            .http
            .get(url)
            .header(REFERER, format!("{}/product/change-product", self.base_url))
            .header("X-Requested-With", "XMLHttpRequest")
            .send()
            .await
            .map_err(|error| {
                SrunError::SelfServiceUnreachable(format!(
                    "service.nwafu product-info: {}",
                    request_error_message(error)
                ))
            })?;
        Self::check_response(&response)?;
        let body = Self::text(response).await?;
        parse_product_transfer_targets(src_id, &body)
    }

    pub async fn change_product(
        &self,
        src_id: &str,
        dst_id: &str,
        change_type: &str,
    ) -> Result<(), SrunError> {
        let src_id = src_id.trim();
        let dst_id = dst_id.trim();
        let change_type = change_type.trim();
        if src_id.is_empty()
            || !src_id.bytes().all(|b| b.is_ascii_digit())
            || dst_id.is_empty()
            || !dst_id.bytes().all(|b| b.is_ascii_digit())
            || change_type.is_empty()
            || !change_type.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(SrunError::Internal("invalid product transfer parameters".into()));
        }
        if src_id == dst_id {
            return Err(SrunError::Internal(
                "target product must differ from current product".into(),
            ));
        }
        let html = self.get_page("/product/change-product").await?;
        let csrf = parse_csrf(&html)?;
        let response = self
            .http
            .post(self.url("/product/change-product")?)
            .header(REFERER, format!("{}/product/change-product", self.base_url))
            .form(&[
                (csrf.field_name.as_str(), csrf.token.as_str()),
                ("ChangeProductForm[src]", src_id),
                ("ChangeProductForm[dst]", dst_id),
                ("ChangeProductForm[type]", change_type),
            ])
            .send()
            .await
            .map_err(|error| {
                SrunError::SelfServiceUnreachable(format!(
                    "service.nwafu change-product: {}",
                    request_error_message(error)
                ))
            })?;
        Self::check_response(&response)?;
        if response_rejected(&Self::text(response).await?) {
            return Err(SrunError::Internal(
                "server rejected product transfer request".into(),
            ));
        }
        Ok(())
    }

    pub async fn fetch_usage_details(&self, days: u32) -> Result<UsageAnalytics, SrunError> {
        self.require_login()?;
        let days = if days == 0 { 7 } else { days.clamp(1, 90) };
        let (add_time, drop_time) = shanghai_day_window(days);
        let fetch_page = |page: usize| {
            let add_time = add_time.clone();
            let drop_time = drop_time.clone();
            async move {
                let mut url = self.url("/log/detail")?;
                url.query_pairs_mut()
                    .append_pair("add_time", &add_time)
                    .append_pair("drop_time", &drop_time)
                    .append_pair("page", &page.to_string())
                    .append_pair("per-page", "10");
                let response = self.http.get(url).send().await.map_err(|error| {
                    SrunError::SelfServiceUnreachable(format!(
                        "service.nwafu usage detail: {}",
                        request_error_message(error)
                    ))
                })?;
                Self::check_response(&response)?;
                Self::text(response).await
            }
        };

        let first_html = fetch_page(1).await?;
        let (total_count, mut all_entries) = parse_usage_detail_page(&first_html);
        let page_size = all_entries.len().max(10);
        let total_pages = total_count.div_ceil(page_size).clamp(1, 15);
        for page in 2..=total_pages {
            let html = fetch_page(page).await?;
            let (_, entries) = parse_usage_detail_page(&html);
            if entries.is_empty() {
                break;
            }
            all_entries.extend(entries);
        }
        Ok(aggregate_usage_analytics(days, total_count, all_entries))
    }

    async fn fetch_paginated_list<T>(
        &self,
        path: &str,
        max_pages: usize,
        parse: fn(&str) -> (usize, Vec<T>),
    ) -> Result<Vec<T>, SrunError> {
        let first_html = self.get_page(path).await?;
        let (total, mut items) = parse(&first_html);
        if items.is_empty() || total <= items.len() {
            return Ok(items);
        }
        let page_size = items.len().max(10);
        let total_pages = total.div_ceil(page_size).clamp(1, max_pages);
        for page in 2..=total_pages {
            let mut url = self.url(path)?;
            url.query_pairs_mut().append_pair("page", &page.to_string());
            let response = self.http.get(url).send().await.map_err(|error| {
                SrunError::SelfServiceUnreachable(format!(
                    "service.nwafu fetch page: {}",
                    request_error_message(error)
                ))
            })?;
            Self::check_response(&response)?;
            let html = Self::text(response).await?;
            let (_, page_items) = parse(&html);
            if page_items.is_empty() {
                break;
            }
            items.extend(page_items);
        }
        Ok(items)
    }

    pub async fn fetch_billing(&self) -> Result<BillingOverview, SrunError> {
        self.require_login()?;
        let (checkouts, payments) = tokio::try_join!(
            self.fetch_paginated_list("/log/check-out", 5, parse_checkout_page),
            self.fetch_paginated_list("/log/pay", 5, parse_pay_page),
        )?;
        Ok(BillingOverview { checkouts, payments })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSRF_HEAD: &str =
        "<meta name='csrf-param' content='_csrf-8800'><meta name='csrf-token' content='tok123'>";

    #[test]
    fn sanitize_mac_auth_remark_strips_xeditable_chrome_and_unset_placeholders() {
        assert_eq!(sanitize_mac_auth_remark("(未设置) × 编辑 备注"), "");
        assert_eq!(sanitize_mac_auth_remark("（未设置） × 编辑 备注"), "");
        assert_eq!(sanitize_mac_auth_remark("未设置 × 编辑 备注"), "");
        assert_eq!(sanitize_mac_auth_remark("(not set) × Edit Remark"), "");
        assert_eq!(sanitize_mac_auth_remark("(未设置)×编辑备注"), "");
        assert_eq!(sanitize_mac_auth_remark("宿舍电脑 × 编辑 备注"), "宿舍电脑");
        assert_eq!(sanitize_mac_auth_remark("宿舍电脑×编辑备注"), "宿舍电脑");
        assert_eq!(sanitize_mac_auth_remark("My Laptop × Edit Remark Save Cancel"), "My Laptop");
        assert_eq!(sanitize_mac_auth_remark("2×2 教室 × 编辑 备注"), "2×2 教室");
        assert_eq!(sanitize_mac_auth_remark("宿舍电脑 编辑 备注"), "宿舍电脑");
        assert_eq!(sanitize_mac_auth_remark("My device"), "My device");
        assert_eq!(sanitize_mac_auth_remark("-"), "");
        assert_eq!(sanitize_mac_auth_remark("—"), "");
        assert_eq!(sanitize_mac_auth_remark("- × 编辑 备注"), "");
        assert_eq!(sanitize_mac_auth_remark("   "), "");
    }

    #[test]
    fn parse_mac_auth_page_sanitizes_yii2_xeditable_markup() {
        let html = format!(
            "<html><head>{CSRF_HEAD}</head><body><table>\
            <thead><tr><th>MAC</th><th>备注</th><th>操作</th></tr></thead>\
            <tbody>\
              <tr>\
                <td>AA:BB:CC:DD:EE:01</td>\
                <td>(未设置) × 编辑 备注</td>\
                <td><a href='/user/delete-mac-auth?mac=AA-BB-CC-DD-EE-01'>删除</a></td>\
              </tr>\
              <tr>\
                <td>AA:BB:CC:DD:EE:02</td>\
                <td>宿舍电脑 × 编辑 备注</td>\
                <td><a href='/user/delete-mac-auth?mac=AA-BB-CC-DD-EE-02'>删除</a></td>\
              </tr>\
              <tr>\
                <td>AA:BB:CC:DD:EE:03</td>\
                <td><div class='kv-editable'><button class='kv-editable-value'>(未设置)</button><div class='popover'><button class='close'>&times;</button><div>编辑 备注</div></div></div></td>\
                <td><a href='/user/delete-mac-auth?mac=AA-BB-CC-DD-EE-03'>删除</a></td>\
              </tr>\
              <tr>\
                <td>AA:BB:CC:DD:EE:04</td>\
                <td><div class='kv-editable'><button class='kv-editable-value'>实验室主机</button><div class='popover'><button class='close'>&times;</button><div>编辑 备注</div></div></div></td>\
                <td><a href='/user/delete-mac-auth?mac=AA-BB-CC-DD-EE-04'>删除</a></td>\
              </tr>\
            </tbody></table></body></html>"
        );
        let (_, entries) = parse_mac_auth_page(&html).unwrap();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].mac, "aa:bb:cc:dd:ee:01");
        assert_eq!(entries[0].remark, "");
        assert_eq!(entries[1].mac, "aa:bb:cc:dd:ee:02");
        assert_eq!(entries[1].remark, "宿舍电脑");
        assert_eq!(entries[2].mac, "aa:bb:cc:dd:ee:03");
        assert_eq!(entries[2].remark, "");
        assert_eq!(entries[3].mac, "aa:bb:cc:dd:ee:04");
        assert_eq!(entries[3].remark, "实验室主机");
    }
}
