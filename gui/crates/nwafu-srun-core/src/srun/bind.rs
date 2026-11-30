use std::net::IpAddr;
use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::srun::constants::{
    CAMPUS_DNS_SERVERS, DEFAULT_USER_AGENT, PORTAL_FALLBACK, PORTAL_TIMEOUT,
    SELF_SERVICE_FALLBACK,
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

fn matches_extra_target(url: &Url, targets: &[(String, Option<u16>)]) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    targets
        .iter()
        .any(|(target_host, target_port)| target_host.eq_ignore_ascii_case(host) && *target_port == url.port())
}

/// Advanced network transport & endpoint configuration for portal, self-service,
/// DNS resolution, and diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkOptions {
    pub portal_url: String,
    pub selfservice_url: String,
    pub campus_dns: Vec<String>,
    pub timeout: Duration,
    pub bypass_system_proxy: bool,
}

impl Default for NetworkOptions {
    fn default() -> Self {
        Self {
            portal_url: String::new(),
            selfservice_url: String::new(),
            campus_dns: Vec::new(),
            timeout: PORTAL_TIMEOUT,
            bypass_system_proxy: true,
        }
    }
}

impl NetworkOptions {
    pub fn normalized(&self) -> Self {
        let mut dns = Vec::new();
        for entry in &self.campus_dns {
            let trimmed = entry.trim();
            if !trimmed.is_empty() && !dns.iter().any(|existing| existing == trimmed) {
                dns.push(trimmed.to_string());
            }
        }
        Self {
            portal_url: self.portal_url.trim().trim_end_matches('/').to_string(),
            selfservice_url: self.selfservice_url.trim().trim_end_matches('/').to_string(),
            campus_dns: dns,
            timeout: if self.timeout.is_zero() {
                PORTAL_TIMEOUT
            } else {
                self.timeout
            },
            bypass_system_proxy: self.bypass_system_proxy,
        }
    }

    pub fn custom_portal_url(&self) -> Option<&str> {
        let trimmed = self.portal_url.trim().trim_end_matches('/');
        (!trimmed.is_empty()).then_some(trimmed)
    }

    pub fn custom_selfservice_url(&self) -> Option<&str> {
        let trimmed = self.selfservice_url.trim().trim_end_matches('/');
        (!trimmed.is_empty()).then_some(trimmed)
    }

    pub fn effective_dns_servers(&self) -> Vec<String> {
        let custom: Vec<String> = self
            .campus_dns
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        if !custom.is_empty() {
            custom
        } else {
            CAMPUS_DNS_SERVERS.iter().map(|s| (*s).to_string()).collect()
        }
    }

    fn redirect_targets(&self) -> Vec<(String, Option<u16>)> {
        let mut targets = Vec::new();
        for raw in [self.custom_portal_url(), self.custom_selfservice_url()]
            .into_iter()
            .flatten()
        {
            if let Ok(parsed) = Url::parse(raw) {
                if let Some(host) = parsed.host_str() {
                    let target = (host.to_string(), parsed.port());
                    if !targets.contains(&target) {
                        targets.push(target);
                    }
                }
            }
        }
        targets
    }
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

/// Builds a campus HTTP client honoring custom `NetworkOptions` (timeout, proxy
/// bypass, and custom campus redirect hosts) with self-signed/IP fallback TLS
/// allowed (matching Go `newInsecureTransport`).
pub fn build_http_client_with_options(
    cookie_store: bool,
    bind: &BindOptions,
    options: &NetworkOptions,
) -> Result<Client, SrunError> {
    let norm = bind.normalized();
    norm.validate()?;
    let opts = options.normalized();
    let extra_targets = opts.redirect_targets();

    let mut builder = Client::builder()
        .danger_accept_invalid_certs(true)
        .referer(false)
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 10 {
                return attempt.error("too many campus redirects");
            }
            if let Some(original) = attempt.previous().first() {
                let same_origin = original.origin() == attempt.url().origin();
                let both_campus = (is_campus_host(original.host_str())
                    || matches_extra_target(original, &extra_targets))
                    && (is_campus_host(attempt.url().host_str())
                        || matches_extra_target(attempt.url(), &extra_targets));
                if !same_origin && !both_campus {
                    return attempt.error("cross-origin campus redirect refused");
                }
            }
            attempt.follow()
        }))
        .timeout(opts.timeout)
        .user_agent(DEFAULT_USER_AGENT);

    if opts.bypass_system_proxy {
        builder = builder.no_proxy();
    }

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
        target_os = "ios"
    ))]
    if !norm.interface.is_empty() {
        builder = builder.interface(&norm.interface);
    }

    builder
        .build()
        .map_err(|e| SrunError::InvalidBind(format!("build HTTP client: {e}")))
}

/// Builds a campus HTTP client with system proxy explicitly disabled and
/// self-signed/IP fallback TLS allowed (matching Go `newInsecureTransport`).
pub fn build_http_client(
    timeout: Duration,
    cookie_store: bool,
    bind: &BindOptions,
) -> Result<Client, SrunError> {
    build_http_client_with_options(
        cookie_store,
        bind,
        &NetworkOptions {
            timeout,
            ..NetworkOptions::default()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_options_defaults_normalization_and_client_build() {
        let def = NetworkOptions::default();
        assert_eq!(def.portal_url, "");
        assert_eq!(def.selfservice_url, "");
        assert!(def.campus_dns.is_empty());
        assert_eq!(def.timeout, PORTAL_TIMEOUT);
        assert!(def.bypass_system_proxy);
        assert_eq!(def.effective_dns_servers(), vec!["210.27.82.101", "210.27.82.102"]);

        let custom = NetworkOptions {
            portal_url: "  https://portal.other.edu.cn/  ".into(),
            selfservice_url: "http://10.0.0.2:8080///".into(),
            campus_dns: vec![" 10.0.0.53 ".into(), "".into(), "10.0.0.53".into()],
            timeout: Duration::from_secs(7),
            bypass_system_proxy: false,
        };
        let norm = custom.normalized();
        assert_eq!(norm.custom_portal_url(), Some("https://portal.other.edu.cn"));
        assert_eq!(norm.custom_selfservice_url(), Some("http://10.0.0.2:8080"));
        assert_eq!(norm.effective_dns_servers(), vec!["10.0.0.53"]);

        assert!(build_http_client_with_options(true, &BindOptions::default(), &def).is_ok());
        assert!(build_http_client_with_options(true, &BindOptions::default(), &norm).is_ok());
    }
}
