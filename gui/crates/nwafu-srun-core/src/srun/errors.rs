use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SrunError {
    #[error("not online: {0}")]
    NotOnline(String),

    #[error("portal unreachable: {0}")]
    PortalUnreachable(String),

    #[error("self-service unreachable: {0}")]
    SelfServiceUnreachable(String),

    #[error("SSO redirected to login: {0}")]
    SsoRedirectedToLogin(String),

    #[error("CSRF parse failed: {0}")]
    CsrfParseFailed(String),

    #[error("no session matched the given MAC: {0}")]
    NoMatchingSession(String),

    #[error("local MAC undetected: {0}")]
    MacUndetected(String),

    #[error("auth failed: {0}")]
    AuthFailed(String),

    #[error("kick session failed: {0}")]
    KickFailed(String),

    #[error("no online sessions to kick")]
    NoSessionsToKick,

    #[error("MAC-Auth update failed: {0}")]
    MacAuthFailed(String),

    #[error("invalid bind options: {0}")]
    InvalidBind(String),

    #[error("{0}")]
    Internal(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct ErrorFeedback {
    pub code: String,
    pub message: String,
    pub hint_zh: String,
    pub hint_en: String,
    pub is_proxy_conflict: bool,
}

/// Detects TUN / fake-IP proxy interference symptoms matching Go `pkg/srun/errors.go`.
pub fn is_proxy_conflict_text(text: &str) -> bool {
    let msg = text.to_ascii_lowercase();
    if msg.contains("198.18.")
        || msg.contains("forcibly closed")
        || msg.contains("connection reset")
    {
        return true;
    }
    let is_timeout = msg.contains("deadline exceeded") || msg.contains("timed out");
    let mentions_campus = msg.contains("service.nwafu")
        || msg.contains("portal.nwafu")
        || msg.contains("kick");
    is_timeout && mentions_campus
}

impl SrunError {
    pub fn code(&self) -> &'static str {
        if self.is_proxy_conflict() {
            return "PROXY_CONFLICT";
        }
        match self {
            SrunError::NotOnline(_) => "NOT_ONLINE",
            SrunError::PortalUnreachable(_) => "PORTAL_UNREACHABLE",
            SrunError::SelfServiceUnreachable(_) => "SELFSERVICE_UNREACHABLE",
            SrunError::SsoRedirectedToLogin(_) => "SSO_REJECTED",
            SrunError::CsrfParseFailed(_) => "CSRF_PARSE_FAILED",
            SrunError::NoMatchingSession(_) => "NO_MATCHING_SESSION",
            SrunError::MacUndetected(_) => "MAC_UNDETECTED",
            SrunError::AuthFailed(_) => "AUTH_FAILED",
            SrunError::KickFailed(_) => "KICK_FAILED",
            SrunError::NoSessionsToKick => "NO_SESSIONS_TO_KICK",
            SrunError::MacAuthFailed(_) => "MAC_AUTH_FAILED",
            SrunError::InvalidBind(_) => "INVALID_BIND",
            SrunError::Internal(_) => "INTERNAL",
        }
    }

    pub fn is_proxy_conflict(&self) -> bool {
        is_proxy_conflict_text(&self.to_string())
    }

    pub fn hint_zh(&self) -> &'static str {
        if self.is_proxy_conflict() {
            return "检测到校园网请求超时、被重置或路由至 198.18.x.x，通常是 Clash / Mihomo / Surge / v2rayN 等 TUN 或 Fake-IP 代理接管了校内流量。请将 portal.nwafu.edu.cn、service.nwafu.edu.cn 和 172.26.0.0/16 加入直连规则。";
        }
        match self {
            SrunError::NotOnline(_) => "当前设备尚未通过校园网认证，请先连接校园网再点击认证。",
            SrunError::PortalUnreachable(_) => "无法访问认证门户，请确认已连接西农校园网（Wi-Fi 或有线）并检查代理直连规则。",
            SrunError::SelfServiceUnreachable(_) => "无法连接自服务门户，请确认已将 service.nwafu.edu.cn 加入代理直连规则。",
            SrunError::SsoRedirectedToLogin(_) => "自服务门户拒绝了 SSO 登录，请核对密码或先在 Portal 完成一次登录。",
            SrunError::CsrfParseFailed(_) => "自服务页面解析失败，请先确认 Portal 已登录并重试。",
            SrunError::NoMatchingSession(_) => "自服务中未找到匹配的在线会话，请刷新本账号的会话列表。",
            SrunError::MacUndetected(_) => "未能从 Portal 读取到本机 MAC，请先完成登录，或指定出口网卡。",
            SrunError::AuthFailed(_) => "认证失败，请核对学号、密码及 ac_id 配置。",
            SrunError::KickFailed(_) => "下线请求失败，请稍后重试或查看诊断日志。",
            SrunError::NoSessionsToKick => "自服务中没有可下线的会话，当前可能未在线。",
            SrunError::MacAuthFailed(_) => "无感知认证更新未生效，请在「会话」页刷新列表确认。",
            SrunError::InvalidBind(_) => "出口源 IP 或接口绑定配置无效，请检查设置页中的高级网络配置。",
            SrunError::Internal(_) => "发生内部错误，请查看诊断日志了解详情。",
        }
    }

    pub fn hint_en(&self) -> &'static str {
        if self.is_proxy_conflict() {
            return "Campus request timed out, was reset, or routed to 198.18.x.x (likely TUN/Fake-IP proxy). Add portal.nwafu.edu.cn, service.nwafu.edu.cn, and 172.26.0.0/16 to direct/bypass rules.";
        }
        match self {
            SrunError::NotOnline(_) => "Device is not authenticated yet. Connect to campus network and sign in.",
            SrunError::PortalUnreachable(_) => "Cannot reach portal. Check campus Wi-Fi/Ethernet connection and proxy bypass rules.",
            SrunError::SelfServiceUnreachable(_) => "Cannot reach self-service portal. Add service.nwafu.edu.cn to your proxy direct rules.",
            SrunError::SsoRedirectedToLogin(_) => "Self-service SSO was rejected. Verify password or log in on portal first.",
            SrunError::CsrfParseFailed(_) => "Self-service page layout parsing failed. Ensure portal login succeeded and retry.",
            SrunError::NoMatchingSession(_) => "No matching online session was found. Refresh this account's session list.",
            SrunError::MacUndetected(_) => "Could not detect local MAC from portal. Sign in first or bind an interface.",
            SrunError::AuthFailed(_) => "Authentication failed. Check username, password, and ac_id.",
            SrunError::KickFailed(_) => "Session kick failed. Retry or inspect diagnostic logs.",
            SrunError::NoSessionsToKick => "No online sessions are listed on self-service.",
            SrunError::MacAuthFailed(_) => "MAC-Auth change did not take effect. Refresh the list to verify.",
            SrunError::InvalidBind(_) => "Invalid source IP or interface binding in Advanced Network settings.",
            SrunError::Internal(_) => "Unexpected internal error. Check diagnostic logs for details.",
        }
    }

    pub fn to_feedback(&self) -> ErrorFeedback {
        ErrorFeedback {
            code: self.code().to_string(),
            message: super::redact::redact_sensitive(&self.to_string()),
            hint_zh: self.hint_zh().to_string(),
            hint_en: self.hint_en().to_string(),
            is_proxy_conflict: self.is_proxy_conflict(),
        }
    }
}
