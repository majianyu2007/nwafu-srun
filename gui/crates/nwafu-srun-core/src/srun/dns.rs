use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::time::timeout;

use crate::srun::bind::{build_http_client, BindOptions};
use crate::srun::constants::{CAMPUS_DNS_SERVERS, DNS_TIMEOUT, PROBE_TIMEOUT};

/// Checks if an IP falls inside the RFC 2544 / proxy fake-IP range `198.18.0.0/15`.
pub fn is_fake_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, _, _] = v4.octets();
            a == 198 && (b == 18 || b == 19)
        }
        IpAddr::V6(_) => false,
    }
}

/// Sends a minimal RFC 1035 UDP DNS A-record query directly to `dns_server:53`.
pub async fn query_a_records(
    host: &str,
    dns_server: &str,
    dur: Duration,
    bind: &BindOptions,
) -> Vec<Ipv4Addr> {
    let Ok(server_ip) = dns_server.parse::<IpAddr>() else {
        return Vec::new();
    };
    let local_ip = bind.normalized().parse_local_ip().ok().flatten();
    let bind_addr: SocketAddr = match (local_ip, server_ip) {
        (Some(IpAddr::V4(v4)), IpAddr::V4(_)) => SocketAddr::new(IpAddr::V4(v4), 0),
        (Some(IpAddr::V6(v6)), IpAddr::V6(_)) => SocketAddr::new(IpAddr::V6(v6), 0),
        (_, IpAddr::V4(_)) => SocketAddr::from(([0, 0, 0, 0], 0)),
        (_, IpAddr::V6(_)) => SocketAddr::from(([0u16; 8], 0)),
    };
    let Ok(socket) = UdpSocket::bind(bind_addr).await else {
        return Vec::new();
    };
    let target = SocketAddr::new(server_ip, 53);
    let tx_id: u16 = rand::random();
    let packet = build_dns_a_query(host, tx_id);

    let fut = async {
        socket.send_to(&packet, target).await.ok()?;
        let mut buf = [0u8; 512];
        loop {
            let (len, peer) = socket.recv_from(&mut buf).await.ok()?;
            if peer != target {
                continue;
            }
            let ips = parse_dns_a_response(&buf[..len], tx_id);
            if !ips.is_empty() {
                return Some(ips);
            }
            return Some(Vec::new());
        }
    };

    match timeout(dur, fut).await {
        Ok(Some(ips)) => ips,
        _ => Vec::new(),
    }
}

fn build_dns_a_query(host: &str, tx_id: u16) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(64);
    pkt.extend_from_slice(&tx_id.to_be_bytes());
    pkt.extend_from_slice(&[0x01, 0x00]); // standard query, RD=1
    pkt.extend_from_slice(&[0x00, 0x01]); // QDCOUNT=1
    pkt.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x00]); // AN/NS/AR=0

    for label in host.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            continue;
        }
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0x00); // root terminator
    pkt.extend_from_slice(&[0x00, 0x01]); // QTYPE=A
    pkt.extend_from_slice(&[0x00, 0x01]); // QCLASS=IN
    pkt
}

fn skip_dns_name(buf: &[u8], mut offset: usize) -> Option<usize> {
    let mut jumps = 0;
    while offset < buf.len() {
        let len = buf[offset];
        if len == 0 {
            return Some(offset + 1);
        }
        if (len & 0xC0) == 0xC0 {
            if offset + 1 >= buf.len() {
                return None;
            }
            return Some(offset + 2);
        }
        offset += 1 + (len as usize);
        jumps += 1;
        if jumps > 64 {
            return None;
        }
    }
    None
}

fn parse_dns_a_response(buf: &[u8], expected_tx: u16) -> Vec<Ipv4Addr> {
    let mut ips = Vec::new();
    if buf.len() < 12 {
        return ips;
    }
    let tx = u16::from_be_bytes([buf[0], buf[1]]);
    if tx != expected_tx {
        return ips;
    }
    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;

    let mut offset = 12;
    for _ in 0..qdcount {
        let Some(next) = skip_dns_name(buf, offset) else {
            return ips;
        };
        offset = next + 4; // QTYPE + QCLASS
        if offset > buf.len() {
            return ips;
        }
    }

    for _ in 0..ancount {
        let Some(next) = skip_dns_name(buf, offset) else {
            break;
        };
        if next + 10 > buf.len() {
            break;
        }
        let rtype = u16::from_be_bytes([buf[next], buf[next + 1]]);
        let rdlen = u16::from_be_bytes([buf[next + 8], buf[next + 9]]) as usize;
        let rdata_start = next + 10;
        let rdata_end = rdata_start + rdlen;
        if rdata_end > buf.len() {
            break;
        }
        if rtype == 1 && rdlen == 4 {
            ips.push(Ipv4Addr::new(
                buf[rdata_start],
                buf[rdata_start + 1],
                buf[rdata_start + 2],
                buf[rdata_start + 3],
            ));
        }
        offset = rdata_end;
    }

    ips
}

pub async fn probe_url(client: &reqwest::Client, url: &str) -> bool {
    match client.get(url).send().await {
        Ok(resp) => resp.status().as_u16() < 400,
        Err(_) => false,
    }
}

/// Three-layer DNS fallback matching Go `resolveBaseURL`:
/// 1) Direct domain probe
/// 2) Campus DNS UDP query + IP probe
/// 3) Static campus fallback IP
pub async fn resolve_base_url(
    domain_url: &str,
    fallback_ip: &str,
    test_path: &str,
    fallback_scheme: &str,
    bind: &BindOptions,
) -> String {
    let Ok(probe) = build_http_client(PROBE_TIMEOUT, false, bind) else {
        return format!("{fallback_scheme}://{fallback_ip}");
    };

    let test_url = format!("{domain_url}{test_path}");
    if probe_url(&probe, &test_url).await {
        return domain_url.to_string();
    }

    let host = domain_url
        .trim_start_matches("https://")
        .trim_start_matches("http://");

    for dns in CAMPUS_DNS_SERVERS {
        let ips = query_a_records(host, dns, DNS_TIMEOUT, bind).await;
        for ip in ips {
            if is_fake_ip(IpAddr::V4(ip)) {
                continue;
            }
            let ip_url = format!("{fallback_scheme}://{ip}{test_path}");
            if probe_url(&probe, &ip_url).await {
                return format!("{fallback_scheme}://{ip}");
            }
        }
    }

    format!("{fallback_scheme}://{fallback_ip}")
}
