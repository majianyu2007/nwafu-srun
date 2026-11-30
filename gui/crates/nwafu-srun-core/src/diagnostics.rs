use std::future::Future;
use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::task::JoinSet;
use tokio::time::timeout;
use url::{Host, Url};

use crate::srun::bind::NetworkOptions;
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

fn parse_probe_target(base_url: &str, default_host: &str) -> (String, u16, bool) {
    if let Ok(parsed) = Url::parse(base_url) {
        let port = parsed.port_or_known_default().unwrap_or(443);
        match parsed.host() {
            Some(Host::Domain(domain)) => return (domain.to_string(), port, false),
            Some(Host::Ipv4(ip)) => return (ip.to_string(), port, true),
            Some(Host::Ipv6(ip)) => return (ip.to_string(), port, true),
            None => {}
        }
    }
    (default_host.to_string(), 443, false)
}

/// Fixed fan-out: unauthenticated HTTP(S) probes, campus DNS queries, and
/// system DNS lookups using default NWAFU network options.
pub async fn run(bind: &BindOptions) -> Vec<DiagnosticResult> {
    run_with_options(bind, &NetworkOptions::default()).await
}

/// Runs network diagnostics honoring custom `NetworkOptions` (custom portal /
/// self-service URLs, custom DNS servers, proxy bypass flag, and timeout).
/// No request carries account credentials or follows redirects.
pub async fn run_with_options(
    bind: &BindOptions,
    options: &NetworkOptions,
) -> Vec<DiagnosticResult> {
    let opts = options.normalized();
    let deadline = if opts.timeout.is_zero() {
        DEADLINE
    } else {
        DEADLINE.min(opts.timeout)
    };
    let custom_portal = opts.custom_portal_url();
    let custom_service = opts.custom_selfservice_url();
    let portal_base = custom_portal.unwrap_or(PORTAL_DOMAIN);
    let service_base = custom_service.unwrap_or(SELF_SERVICE_DOMAIN);
    let (portal_host, portal_port, portal_is_ip) = parse_probe_target(portal_base, PORTAL_HOST);
    let (service_host, service_port, service_is_ip) =
        parse_probe_target(service_base, SERVICE_HOST);
    let dns_query_host = if !portal_is_ip {
        portal_host.clone()
    } else if !service_is_ip {
        service_host.clone()
    } else {
        PORTAL_HOST.to_string()
    };

    let portal_fallback_url = format!("http://{PORTAL_FALLBACK}");
    let service_fallback_url = format!("https://{SELF_SERVICE_FALLBACK}");
    let bypass_proxy = opts.bypass_system_proxy;

    let dns_targets: Vec<(String, String)> = if opts.campus_dns.is_empty() {
        vec![
            ("campus_dns_primary".into(), CAMPUS_DNS_SERVERS[0].into()),
            ("campus_dns_secondary".into(), CAMPUS_DNS_SERVERS[1].into()),
        ]
    } else {
        opts.campus_dns
            .iter()
            .map(|server| (format!("DNS ({server})"), server.clone()))
            .collect()
    };

    let (portal, service, portal_direct, service_direct, dns_rows, system) = tokio::join!(
        timed_with(
            "portal_https",
            deadline,
            http_probe(portal_base, "/cgi-bin/rad_user_info", portal_is_ip, bypass_proxy, deadline, bind),
        ),
        timed_with(
            "service_https",
            deadline,
            http_probe(service_base, "/", service_is_ip, bypass_proxy, deadline, bind),
        ),
        async {
            if custom_portal.is_none() {
                Some(
                    timed_with(
                        "portal_direct",
                        deadline,
                        http_probe(
                            &portal_fallback_url,
                            "/cgi-bin/rad_user_info",
                            true,
                            bypass_proxy,
                            deadline,
                            bind,
                        ),
                    )
                    .await,
                )
            } else {
                None
            }
        },
        async {
            if custom_service.is_none() {
                Some(
                    timed_with(
                        "service_direct",
                        deadline,
                        http_probe(
                            &service_fallback_url,
                            "/",
                            true,
                            bypass_proxy,
                            deadline,
                            bind,
                        ),
                    )
                    .await,
                )
            } else {
                None
            }
        },
        run_dns_probes(dns_targets, &dns_query_host, deadline, bind),
        system_dns(&portal_host, portal_port, &service_host, service_port, deadline),
    );

    let mut rows = vec![portal, service];
    if let Some(row) = portal_direct {
        rows.push(row);
    }
    if let Some(row) = service_direct {
        rows.push(row);
    }
    rows.extend(dns_rows);
    rows.extend(system);
    rows
}

async fn run_dns_probes(
    targets: Vec<(String, String)>,
    query_host: &str,
    deadline: Duration,
    bind: &BindOptions,
) -> Vec<DiagnosticResult> {
    let mut set = JoinSet::new();
    for (idx, (label, server)) in targets.into_iter().enumerate() {
        let host = query_host.to_string();
        let bind = bind.clone();
        set.spawn(async move {
            let res = timed_with(&label, deadline, campus_dns(&host, &server, deadline, &bind)).await;
            (idx, res)
        });
    }
    let mut indexed = Vec::new();
    while let Some(joined) = set.join_next().await {
        if let Ok(item) = joined {
            indexed.push(item);
        }
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    indexed.into_iter().map(|(_, res)| res).collect()
}

#[cfg(test)]
async fn timed(name: &str, future: impl Future<Output = bool>) -> DiagnosticResult {
    timed_with(name, DEADLINE, future).await
}

async fn timed_with(
    name: &str,
    deadline: Duration,
    future: impl Future<Output = bool>,
) -> DiagnosticResult {
    let start = Instant::now();
    let ok = timeout(deadline, future).await.unwrap_or(false);
    DiagnosticResult { name: name.into(), ok, ms: elapsed_ms(start) }
}

async fn http_probe(
    base_url: &str,
    path: &str,
    allow_invalid_cert: bool,
    bypass_system_proxy: bool,
    deadline: Duration,
    bind: &BindOptions,
) -> bool {
    let bind = bind.normalized();
    if bind.validate().is_err() { return false; }
    let Ok(local) = bind.parse_local_ip() else { return false; };
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(deadline)
        .timeout(deadline);
    if bypass_system_proxy {
        builder = builder.no_proxy();
    }
    if allow_invalid_cert {
        builder = builder.danger_accept_invalid_certs(true);
    }
    if let Some(local) = local { builder = builder.local_address(local); }
    #[cfg(any(target_os = "android", target_os = "linux", target_os = "macos", target_os = "ios", target_os = "fuchsia"))]
    if !bind.interface.is_empty() { builder = builder.interface(&bind.interface); }
    let Ok(client) = builder.build() else { return false; };
    match client.get(format!("{base_url}{path}")).send().await {
        Ok(response) => response.status().is_success() || response.status().is_redirection(),
        Err(_) => false,
    }
}

async fn campus_dns(host: &str, server: &str, deadline: Duration, bind: &BindOptions) -> bool {
    let ips = query_a_records(host, server, deadline, bind).await;
    !ips.is_empty() && ips.iter().all(|ip| !is_fake_ip(IpAddr::V4(*ip)))
}

async fn system_dns(
    portal_host: &str,
    portal_port: u16,
    service_host: &str,
    service_port: u16,
    deadline: Duration,
) -> [DiagnosticResult; 2] {
    let start = Instant::now();
    let resolved = timeout(deadline, async {
        tokio::join!(
            tokio::net::lookup_host((portal_host, portal_port)),
            tokio::net::lookup_host((service_host, service_port)),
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

fn push_unique(list: &mut Vec<String>, value: String) {
    if !value.is_empty() && !list.iter().any(|existing| existing.eq_ignore_ascii_case(&value)) {
        list.push(value);
    }
}

fn collect_proxy_targets(options: &NetworkOptions) -> (Vec<String>, Vec<String>) {
    let opts = options.normalized();
    let mut domains = vec![PORTAL_HOST.to_string(), SERVICE_HOST.to_string()];
    let mut ip_cidrs = vec![
        format!("{PORTAL_FALLBACK}/32"),
        format!("{SELF_SERVICE_FALLBACK}/32"),
        format!("{}/32", CAMPUS_DNS_SERVERS[0]),
        format!("{}/32", CAMPUS_DNS_SERVERS[1]),
    ];

    for raw in [opts.custom_portal_url(), opts.custom_selfservice_url()]
        .into_iter()
        .flatten()
    {
        if let Ok(parsed) = Url::parse(raw) {
            match parsed.host() {
                Some(Host::Domain(domain)) => {
                    if !domain
                        .chars()
                        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '\'' | '"' | ','))
                    {
                        push_unique(&mut domains, domain.to_string());
                    }
                }
                Some(Host::Ipv4(ip)) => push_unique(&mut ip_cidrs, format!("{ip}/32")),
                Some(Host::Ipv6(ip)) => push_unique(&mut ip_cidrs, format!("{ip}/128")),
                None => {}
            }
        }
    }

    for dns in &opts.campus_dns {
        if let Ok(ip) = dns.parse::<Ipv4Addr>() {
            push_unique(&mut ip_cidrs, format!("{ip}/32"));
        }
    }

    (domains, ip_cidrs)
}

/// Produces a mergeable snippet, never changes the user's proxy configuration.
/// Rules only cover the authentication hosts and campus addresses.
pub fn proxy_rules(client: &str) -> Result<String, String> {
    proxy_rules_for(client, &NetworkOptions::default())
}

/// Produces a mergeable direct-rule snippet for Clash, Surge, or sing-box,
/// automatically including any custom portal/self-service hostnames/IPs and
/// custom campus DNS servers configured in `options`.
pub fn proxy_rules_for(client: &str, options: &NetworkOptions) -> Result<String, String> {
    let (domains, ip_cidrs) = collect_proxy_targets(options);
    match client {
        "clash" => {
            let mut text = String::from("dns:\n  fake-ip-filter:\n");
            for domain in &domains {
                text.push_str(&format!("    - '{domain}'\n"));
            }
            text.push_str("rules:\n");
            for domain in &domains {
                text.push_str(&format!("  - DOMAIN,{domain},DIRECT\n"));
            }
            for cidr in &ip_cidrs {
                let rule_type = if cidr.contains(':') { "IP-CIDR6" } else { "IP-CIDR" };
                text.push_str(&format!("  - {rule_type},{cidr},DIRECT,no-resolve\n"));
            }
            Ok(text)
        }
        "surge" => {
            let mut text = String::from("[Rule]\n");
            for domain in &domains {
                text.push_str(&format!("DOMAIN,{domain},DIRECT\n"));
            }
            for cidr in &ip_cidrs {
                let rule_type = if cidr.contains(':') { "IP-CIDR6" } else { "IP-CIDR" };
                text.push_str(&format!("{rule_type},{cidr},DIRECT,no-resolve\n"));
            }
            Ok(text)
        }
        "sing-box" => {
            let value = serde_json::json!({
                "outbounds": [{"type": "direct", "tag": "campus-direct"}],
                "route": {"rules": [
                    {"domain": domains, "action": "route", "outbound": "campus-direct"},
                    {"ip_cidr": ip_cidrs, "action": "route", "outbound": "campus-direct"}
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

    #[test]
    fn proxy_rules_for_includes_custom_hosts_ips_and_dns() {
        let opts = NetworkOptions {
            portal_url: "https://auth.custom.edu.cn:8443/".into(),
            selfservice_url: "http://10.20.30.40:8080".into(),
            campus_dns: vec!["10.20.0.53".into(), "210.27.82.101".into()],
            ..NetworkOptions::default()
        };
        for client in ["clash", "surge", "sing-box"] {
            let rules = proxy_rules_for(client, &opts).unwrap();
            assert!(rules.contains("auth.custom.edu.cn"), "{client}: {rules}");
            assert!(rules.contains("10.20.30.40/32"), "{client}: {rules}");
            assert!(rules.contains("10.20.0.53/32"), "{client}: {rules}");
            assert!(rules.contains(PORTAL_HOST), "{client}: {rules}");
            assert!(rules.contains(SERVICE_HOST), "{client}: {rules}");
            assert!(!rules.contains("MATCH"));
            assert!(!rules.contains("0.0.0.0/0"));
        }
        let json: serde_json::Value =
            serde_json::from_str(&proxy_rules_for("sing-box", &opts).unwrap()).unwrap();
        let domains = json["route"]["rules"][0]["domain"].as_array().unwrap();
        assert!(domains.iter().any(|v| v == "auth.custom.edu.cn"));
        let cidrs = json["route"]["rules"][1]["ip_cidr"].as_array().unwrap();
        assert!(cidrs.iter().any(|v| v == "10.20.30.40/32"));
        assert!(cidrs.iter().any(|v| v == "10.20.0.53/32"));
        // Deduplication: 210.27.82.101/32 appears once even when listed in campus_dns.
        assert_eq!(
            cidrs.iter().filter(|v| *v == "210.27.82.101/32").count(),
            1
        );
    }

    #[tokio::test]
    async fn run_with_options_probes_custom_loopback_endpoints_and_custom_dns_labels() {
        use std::io::{Read, Write};
        use std::net::{Shutdown, TcpListener};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = listener.accept() {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    // Drain request headers before replying so Linux does not send TCP RST on close.
                    let mut req = [0u8; 2048];
                    let _ = stream.read(&mut req);
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    );
                    let _ = stream.flush();
                    let _ = stream.shutdown(Shutdown::Write);
                }
            }
        });

        let opts = NetworkOptions {
            portal_url: format!("http://{addr}"),
            selfservice_url: format!("http://{addr}"),
            campus_dns: vec!["127.0.0.1".into()],
            timeout: Duration::from_secs(2),
            bypass_system_proxy: true,
        };
        let results = run_with_options(&BindOptions::default(), &opts).await;
        let _ = handle.join();

        let portal = results.iter().find(|r| r.name == "portal_https").unwrap();
        let service = results.iter().find(|r| r.name == "service_https").unwrap();
        assert!(portal.ok, "portal probe failed: {portal:?}");
        assert!(service.ok, "service probe failed: {service:?}");
        // Custom URLs skip hardcoded NWAFU fallback IPs and label custom DNS explicitly.
        assert!(!results.iter().any(|r| r.name == "portal_direct"));
        assert!(!results.iter().any(|r| r.name == "service_direct"));
        assert!(results.iter().any(|r| r.name == "DNS (127.0.0.1)"));
        assert!(results.iter().any(|r| r.name == "system_dns" && r.ok));
        assert!(results.iter().any(|r| r.name == "no_fake_ip" && r.ok));
    }
}
