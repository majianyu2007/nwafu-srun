use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::time::timeout;

use crate::srun::constants::{
    CAMPUS_DNS_SERVERS, PORTAL_DOMAIN, PORTAL_FALLBACK,
    SELF_SERVICE_DOMAIN, SELF_SERVICE_FALLBACK,
};
use crate::srun::dns::{is_fake_ip, query_a_records};
use crate::srun::BindOptions;

const DEADLINE: Duration = Duration::from_secs(3);
const PORTAL_HOST: &str = "portal.nwafu.edu.cn";
const SERVICE_HOST: &str = "service.nwafu.edu.cn";

#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticResult {
    pub name: String,
    pub ok: bool,
    pub ms: u64,
}

/// Fixed fan-out: four unauthenticated HTTPS probes, two campus DNS queries,
/// and two system DNS lookups. No request carries account credentials, follows
/// redirects, uses environment proxies, or disables certificate verification.
/// Row names are localization keys, and row ordering is deterministic.
pub async fn run(bind: &BindOptions) -> Vec<DiagnosticResult> {
    let portal_fallback_url = format!("http://{PORTAL_FALLBACK}");
    let service_fallback_url = format!("https://{SELF_SERVICE_FALLBACK}");
    let (portal, service, portal_direct, service_direct, dns1, dns2, system) = tokio::join!(
        timed("portal_https", http_probe(PORTAL_DOMAIN, PORTAL_HOST, None, false, bind)),
        timed("service_https", http_probe(SELF_SERVICE_DOMAIN, SERVICE_HOST, None, false, bind)),
        timed("portal_direct", http_probe(&portal_fallback_url, PORTAL_HOST, None, true, bind)),
        timed("service_direct", http_probe(&service_fallback_url, SERVICE_HOST, None, true, bind)),
        timed("campus_dns_primary", campus_dns(CAMPUS_DNS_SERVERS[0], bind)),
        timed("campus_dns_secondary", campus_dns(CAMPUS_DNS_SERVERS[1], bind)),
        system_dns(),
    );
    let mut rows = vec![portal, service, portal_direct, service_direct, dns1, dns2];
    rows.extend(system);
    rows
}

async fn timed(name: &str, future: impl Future<Output = bool>) -> DiagnosticResult {
    let start = Instant::now();
    let ok = timeout(DEADLINE, future).await.unwrap_or(false);
    DiagnosticResult { name: name.into(), ok, ms: elapsed_ms(start) }
}

async fn http_probe(
    base_url: &str,
    host: &str,
    pinned: Option<&str>,
    allow_invalid_cert: bool,
    bind: &BindOptions,
) -> bool {
    let bind = bind.normalized();
    if bind.validate().is_err() { return false; }
    let Ok(local) = bind.parse_local_ip() else { return false; };
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(DEADLINE)
        .timeout(DEADLINE);
    if allow_invalid_cert {
        builder = builder.danger_accept_invalid_certs(true);
    }
    if let Some(local) = local { builder = builder.local_address(local); }
    #[cfg(any(target_os = "android", target_os = "linux", target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "fuchsia"))]
    if !bind.interface.is_empty() { builder = builder.interface(&bind.interface); }
    if let Some(ip) = pinned {
        let Ok(ip) = ip.parse::<IpAddr>() else { return false; };
        builder = builder.resolve(host, SocketAddr::new(ip, 443));
    }
    let Ok(client) = builder.build() else { return false; };
    let path = if host == PORTAL_HOST { "/cgi-bin/rad_user_info" } else { "/" };
    match client.get(format!("{base_url}{path}")).send().await {
        Ok(response) => response.status().is_success() || response.status().is_redirection(),
        Err(_) => false,
    }
}

async fn campus_dns(server: &str, bind: &BindOptions) -> bool {
    let ips = query_a_records(PORTAL_HOST, server, DEADLINE, bind).await;
    !ips.is_empty() && ips.iter().all(|ip| !is_fake_ip(IpAddr::V4(*ip)))
}

async fn system_dns() -> [DiagnosticResult; 2] {
    let start = Instant::now();
    let resolved = timeout(DEADLINE, async {
        tokio::join!(
            tokio::net::lookup_host((PORTAL_HOST, 443)),
            tokio::net::lookup_host((SERVICE_HOST, 443)),
        )
    }).await;
    let (ok, no_fake) = match resolved {
        Ok((Ok(portal), Ok(service))) => {
            let portal: Vec<_> = portal.collect();
            let service: Vec<_> = service.collect();
            let populated = !portal.is_empty() && !service.is_empty();
            (populated, populated && portal.iter().chain(&service).all(|a| !is_fake_ip(a.ip())))
        }
        _ => (false, false),
    };
    let ms = elapsed_ms(start);
    [
        DiagnosticResult { name: "system_dns".into(), ok, ms },
        DiagnosticResult { name: "no_fake_ip".into(), ok: no_fake, ms },
    ]
}

fn elapsed_ms(start: Instant) -> u64 {
    start.elapsed().as_millis().min(u64::MAX as u128) as u64
}

/// Produces a mergeable snippet, never changes the user's proxy configuration.
/// Rules only cover the two authentication hosts and the four campus addresses.
pub fn proxy_rules(client: &str) -> Result<String, String> {
    let ips = [PORTAL_FALLBACK, SELF_SERVICE_FALLBACK, CAMPUS_DNS_SERVERS[0], CAMPUS_DNS_SERVERS[1]];
    match client {
        "clash" => {
            let mut text = format!("dns:\n  fake-ip-filter:\n    - '{PORTAL_HOST}'\n    - '{SERVICE_HOST}'\nrules:\n  - DOMAIN,{PORTAL_HOST},DIRECT\n  - DOMAIN,{SERVICE_HOST},DIRECT\n");
            for ip in ips { text.push_str(&format!("  - IP-CIDR,{ip}/32,DIRECT,no-resolve\n")); }
            Ok(text)
        }
        "surge" => {
            let mut text = format!("[Rule]\nDOMAIN,{PORTAL_HOST},DIRECT\nDOMAIN,{SERVICE_HOST},DIRECT\n");
            for ip in ips { text.push_str(&format!("IP-CIDR,{ip}/32,DIRECT,no-resolve\n")); }
            Ok(text)
        }
        "sing-box" => {
            let value = serde_json::json!({
                "outbounds": [{"type": "direct", "tag": "campus-direct"}],
                "route": {"rules": [
                    {"domain": [PORTAL_HOST, SERVICE_HOST], "action": "route", "outbound": "campus-direct"},
                    {"ip_cidr": ips.map(|ip| format!("{ip}/32")), "action": "route", "outbound": "campus-direct"}
                ]}
            });
            serde_json::to_string_pretty(&value).map_err(|_| "proxy rule serialization failed".into())
        }
        _ => Err("unsupported proxy client".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_are_direct_only_and_scoped() {
        for client in ["clash", "surge", "sing-box"] {
            let rules = proxy_rules(client).unwrap();
            assert!(rules.contains(PORTAL_HOST));
            assert!(rules.contains(SERVICE_HOST));
            for ip in [PORTAL_FALLBACK, SELF_SERVICE_FALLBACK, CAMPUS_DNS_SERVERS[0], CAMPUS_DNS_SERVERS[1]] {
                assert!(rules.contains(&format!("{ip}/32")));
            }
            assert!(!rules.contains("MATCH"));
            assert!(!rules.contains("0.0.0.0/0"));
        }
        let json: serde_json::Value = serde_json::from_str(&proxy_rules("sing-box").unwrap()).unwrap();
        assert_eq!(json["outbounds"][0]["type"], "direct");
        assert!(proxy_rules("unknown").is_err());
    }

    #[tokio::test]
    async fn timing_records_failure_without_panicking() {
        let result = timed("test", async { false }).await;
        assert_eq!(result.name, "test");
        assert!(!result.ok);
    }

    #[test]
    fn fake_ip_range_edges() {
        for ip in ["198.18.0.0", "198.19.255.255"] {
            assert!(is_fake_ip(ip.parse().unwrap()));
        }
        for ip in ["198.17.255.255", "198.20.0.0", "172.26.8.11", "::1"] {
            assert!(!is_fake_ip(ip.parse().unwrap()));
        }
    }
}
