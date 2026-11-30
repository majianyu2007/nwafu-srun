use std::net::IpAddr;
use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::srun::constants::{
    DEFAULT_USER_AGENT, PORTAL_FALLBACK, SELF_SERVICE_FALLBACK,
};
use crate::srun::errors::SrunError;

fn is_campus_host(host: Option<&str>) -> bool {
    matches!(
        host,
        Some("portal.nwafu.edu.cn" | "service.nwafu.edu.cn")
            | Some(PORTAL_FALLBACK)
            | Some(SELF_SERVICE_FALLBACK)
    )
}

/// Controls which local source IP and/or interface outbound portal/self-service
/// HTTP requests bind to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindOptions {
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub interface: String,
}

impl BindOptions {
    pub fn normalized(&self) -> Self {
        Self {
            ip: self.ip.trim().to_string(),
            interface: self.interface.trim().to_string(),
        }
    }

    pub fn parse_local_ip(&self) -> Result<Option<IpAddr>, SrunError> {
        let trimmed = self.ip.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        trimmed
            .parse::<IpAddr>()
            .map(Some)
            .map_err(|_| SrunError::InvalidBind(format!("invalid bind IP {:?}", self.ip)))
    }

    pub fn validate(&self) -> Result<(), SrunError> {
        let norm = self.normalized();
        let _ = norm.parse_local_ip()?;
        #[cfg(target_os = "windows")]
        if !norm.interface.is_empty() {
            return Err(SrunError::InvalidBind(
                "interface binding (--bind-iface) is not supported on Windows".to_string(),
            ));
        }
        Ok(())
    }
}

/// Builds a campus HTTP client with system proxy explicitly disabled and
/// self-signed/IP fallback TLS allowed (matching Go `newInsecureTransport`).
pub fn build_http_client(
    timeout: Duration,
    cookie_store: bool,
    bind: &BindOptions,
) -> Result<Client, SrunError> {
    let norm = bind.normalized();
    norm.validate()?;

    let mut builder = Client::builder()
        .no_proxy()
        .danger_accept_invalid_certs(true)
        .referer(false)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 {
                return attempt.error("too many campus redirects");
            }
            if let Some(original) = attempt.previous().first() {
                let same_origin = original.origin() == attempt.url().origin();
                let both_campus =
                    is_campus_host(original.host_str()) && is_campus_host(attempt.url().host_str());
                if !same_origin && !both_campus {
                    return attempt.error("cross-origin campus redirect refused");
                }
            }
            attempt.follow()
        }))
        .timeout(timeout)
        .user_agent(DEFAULT_USER_AGENT);

    if cookie_store {
        builder = builder.cookie_store(true);
    }

    if let Some(ip) = norm.parse_local_ip()? {
        builder = builder.local_address(ip);
    }

    #[cfg(any(
        target_os = "android",
        target_os = "fuchsia",
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd"
    ))]
    if !norm.interface.is_empty() {
        builder = builder.interface(&norm.interface);
    }

    builder
        .build()
        .map_err(|e| SrunError::InvalidBind(format!("build HTTP client: {e}")))
}
