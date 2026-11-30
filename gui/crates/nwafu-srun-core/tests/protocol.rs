use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::STANDARD, Engine};
use nwafu_srun_core::srun::client::{login_succeeded, parse_login_info};
use nwafu_srun_core::srun::crypto::{build_chksum, build_info_string, hmac_md5_hex, md5_hex, sha1_hex};
use nwafu_srun_core::srun::dns::is_fake_ip;
use nwafu_srun_core::srun::errors::is_proxy_conflict_text;
use nwafu_srun_core::srun::selfservice::{parse_csrf, parse_home_page, parse_mac_auth_page};
use nwafu_srun_core::srun::{normalize_mac, redact_sensitive, BindOptions, SelfServiceClient, SrunClient, SrunError, TimingConfig};
use serde_json::Value;

fn vectors() -> Value {
    serde_json::from_str(include_str!("../../../../testdata/srun_vectors.json")).unwrap()
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

#[test]
fn crypto_and_portal_match_go_vectors() {
    let vectors = vectors();
    for v in vectors["hmac_md5"].as_array().unwrap() {
        assert_eq!(hmac_md5_hex(text(v, "password"), text(v, "token")), text(v, "expected"));
    }
    for v in vectors["sha1"].as_array().unwrap() {
        assert_eq!(sha1_hex(text(v, "input")), text(v, "expected"));
    }
    for v in vectors["info_and_chksum"].as_array().unwrap() {
        let md5 = hmac_md5_hex(text(v, "password"), text(v, "challenge"));
        let info = build_info_string(text(v, "username"), text(v, "password"), text(v, "ip"), text(v, "acid"), text(v, "challenge")).unwrap();
        assert_eq!(md5, text(v, "expected_md5"));
        assert_eq!(info, text(v, "expected_info"));
        assert_eq!(build_chksum(text(v, "challenge"), text(v, "username"), &md5, text(v, "acid"), text(v, "ip"), &info), text(v, "expected_chksum"));
    }
    for v in vectors["login_succeeded"].as_array().unwrap() {
        assert_eq!(login_succeeded(text(v, "res"), text(v, "err"), text(v, "err_msg")), v["expected"].as_bool().unwrap());
    }
    for v in vectors["parse_login_info"].as_array().unwrap() {
        let info = parse_login_info(text(v, "body"), text(v, "ip"));
        if v["expect_online"].as_bool().unwrap() {
            let info = info.unwrap();
            assert_eq!(info.username, text(v, "username"));
            assert_eq!(info.balance, text(v, "balance"));
            assert_eq!(info.ip, text(v, "ip"));
            assert_eq!(info.mac, text(v, "mac"));
            assert!((info.used_mb - v["used_mb"].as_f64().unwrap_or(0.0)).abs() < 1e-9);
        } else {
            assert!(matches!(info, Err(SrunError::NotOnline(_))));
        }
    }
}

#[test]
fn selfservice_mac_errors_and_redaction_match_go_vectors() {
    let vectors = vectors();
    for v in vectors["parse_home_page"].as_array().unwrap() {
        let (csrf, sessions) = parse_home_page(text(v, "html")).unwrap();
        assert_eq!(csrf.field_name, text(v, "expected_field_name"));
        assert_eq!(csrf.token, text(v, "expected_token"));
        let expected = v["expected_sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), expected.len());
        for (session, expected) in sessions.iter().zip(expected) {
            assert_eq!(session.id, text(expected, "id"));
            assert_eq!(session.mac, text(expected, "mac"));
        }
    }
    for v in vectors["parse_mac_auth"].as_array().unwrap() {
        let (csrf, entries) = parse_mac_auth_page(text(v, "html")).unwrap();
        assert_eq!(csrf.field_name, text(v, "expected_field_name"));
        assert_eq!(csrf.token, text(v, "expected_token"));
        let expected = v["expected_entries"].as_array().unwrap();
        assert_eq!(entries.len(), expected.len());
        for (entry, expected) in entries.iter().zip(expected) {
            assert_eq!(entry.mac, text(expected, "mac"));
            assert_eq!(entry.raw, text(expected, "raw"));
        }
    }
    for v in vectors["normalize_mac"].as_array().unwrap() {
        assert_eq!(normalize_mac(text(v, "input")), text(v, "expected"));
    }
    for v in vectors["redact"].as_array().unwrap() {
        assert_eq!(redact_sensitive(text(v, "input")), text(v, "expected"));
    }
    for v in vectors["proxy_conflict"].as_array().unwrap() {
        assert_eq!(is_proxy_conflict_text(text(v, "error_text")), v["expected"].as_bool().unwrap());
    }
    assert!(is_fake_ip("198.18.0.1".parse().unwrap()));
    assert!(is_fake_ip("198.19.255.255".parse().unwrap()));
    assert!(!is_fake_ip("198.20.0.1".parse().unwrap()));
    assert!(!is_fake_ip("::1".parse().unwrap()));
}

const CSRF: &str = "<meta name='csrf-param' content='_csrf-8800'><meta name='csrf-token' content='tok&amp;+='>";
const SESSION: &str = "<a href='/home/delete?id=101&amp;user_mac=AA-BB-CC-DD-EE-01'>Disconnect</a>";
const MAC: &str = "<a href='/user/delete-mac-auth?mac=AA-BB-CC-DD-EE-01'>Delete</a>";

fn page(content: &str) -> String {
    format!("<html><head>{CSRF}</head><body>{content}</body></html>")
}

#[test]
fn html_entities_optional_columns_and_missing_csrf() {
    let csrf = parse_csrf(CSRF).unwrap();
    assert_eq!(csrf.token, "tok&+=");
    assert!(matches!(parse_csrf("<html></html>"), Err(SrunError::CsrfParseFailed(_))));
    let html = page(&format!("<table><thead><tr><th>设备</th><th>IP地址</th><th>上线时间</th><th>操作</th></tr></thead><tbody><tr><td>Mac &amp; Phone</td><td>10.1.2.3</td><td>2026-11-30 10:00</td><td>{SESSION}</td></tr></tbody></table>"));
    let (_, sessions) = parse_home_page(&html).unwrap();
    assert_eq!(sessions[0].device, "Mac & Phone");
    assert_eq!(sessions[0].ip, "10.1.2.3");
    assert_eq!(sessions[0].started_at, "2026-11-30 10:00");
    let (_, entries) = parse_mac_auth_page(&page(&format!("<table><thead><tr><th>备注</th><th>操作</th></tr></thead><tbody><tr><td>My device</td><td>{MAC}</td></tr></tbody></table>"))).unwrap();
    assert_eq!(entries[0].remark, "My device");
    assert!(serde_json::to_value(&entries[0]).unwrap().get("raw").is_none());
    let (_, sessions) = parse_home_page(&page("<a href='https://other.example/home/delete?id=1&amp;user_mac=AA:BB:CC:DD:EE:01'>No</a>")).unwrap();
    assert!(sessions.is_empty());
}

#[test]
fn credential_fields_are_redacted_including_sso_and_escaped_json() {
    let input = r#"SSO https://service.nwafu.edu.cn/site/sso?data=c2VjcmV0&token=secret password=secret {"password":"secret\"tail","data":"secret","challenge":"secret"}"#;
    let redacted = redact_sensitive(input);
    assert!(!redacted.contains("c2VjcmV0"));
    assert!(!redacted.contains("secret"));
    let feedback = SrunError::Internal("GET /site/sso?data=c2VjcmV0".into()).to_feedback();
    assert!(!feedback.message.contains("c2VjcmV0"));
}

struct Reply {
    body: String,
    status: u16,
    headers: String,
}

impl Reply {
    fn ok(body: impl Into<String>) -> Self {
        Self { body: body.into(), status: 200, headers: String::new() }
    }

    fn redirect(location: &str) -> Self {
        Self { body: String::new(), status: 302, headers: format!("Location: {location}\r\n") }
    }
}

struct LocalServer {
    url: String,
    thread: thread::JoinHandle<Vec<String>>,
}

// Scripted loopback-only protocol server. No campus traffic, fixture changes,
// third-party credentials, or extra test dependencies are involved.
impl LocalServer {
    fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let thread = thread::spawn(move || {
            let mut requests = Vec::new();
            for reply in replies {
                let deadline = Instant::now() + Duration::from_secs(3);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            stream.set_nonblocking(false).unwrap();
                            break stream;
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(Instant::now() < deadline, "missing scripted request");
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(error) => panic!("loopback server: {error}"),
                    }
                };
                requests.push(read_request(&mut stream));
                write!(stream, "HTTP/1.1 {} Test\r\nContent-Length: {}\r\nContent-Type: text/html\r\nConnection: close\r\n{}\r\n{}", reply.status, reply.body.len(), reply.headers, reply.body).unwrap();
            }
            requests
        });
        Self { url, thread }
    }

    fn finish(self) -> Vec<String> {
        self.thread.join().unwrap()
    }
}

fn read_request(stream: &mut TcpStream) -> String {
    stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut bytes = Vec::new();
    let mut chunk = [0; 1024];
    loop {
        let count = stream.read(&mut chunk).unwrap();
        assert_ne!(count, 0, "request ended prematurely");
        bytes.extend_from_slice(&chunk[..count]);
        if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&bytes[..end]);
            let length = headers.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().unwrap())
            }).unwrap_or(0);
            if bytes.len() >= end + 4 + length {
                return String::from_utf8(bytes).unwrap();
            }
        }
    }
}

fn query(request: &str) -> Vec<(String, String)> {
    let target = request.split_whitespace().nth(1).unwrap();
    url::form_urlencoded::parse(target.split_once('?').map(|(_, q)| q).unwrap_or_default().as_bytes())
        .into_owned().collect()
}

fn form(request: &str) -> Vec<(String, String)> {
    url::form_urlencoded::parse(request.split_once("\r\n\r\n").unwrap().1.as_bytes()).into_owned().collect()
}

fn field<'a>(pairs: &'a [(String, String)], name: &str) -> &'a str {
    &pairs.iter().find(|(key, _)| key == name).unwrap().1
}

fn client(url: &str) -> SelfServiceClient {
    SelfServiceClient::new(BindOptions::default()).unwrap().with_base_url(url).with_timing(TimingConfig::zero())
}

#[tokio::test]
async fn password_sso_real_disconnect_and_verified_mac_auth() {
    let mut sso = Reply::ok("authenticated");
    sso.headers = "Set-Cookie: session=account-one; Path=/; HttpOnly\r\n".into();
    let server = LocalServer::start(vec![
        sso, Reply::ok(page(SESSION)), Reply::ok(page(SESSION)), Reply::ok("success"), Reply::ok(page("")),
        Reply::ok(page(MAC)), Reply::ok(page(MAC)), Reply::ok("success"), Reply::ok(page("")),
        Reply::ok(page("")), Reply::ok("success"), Reply::ok(page(MAC)),
    ]);
    let mut ss = client(&server.url);
    ss.sso_login_with_password("student", "private-password").await.unwrap();
    let sessions = ss.list_sessions().await.unwrap();
    ss.end_session(&sessions[0]).await.unwrap();
    assert_eq!(ss.list_mac_auth().await.unwrap().len(), 1);
    ss.unbind_mac_auth("aa:bb:cc:dd:ee:01").await.unwrap();
    ss.bind_mac_auth("aa:bb:cc:dd:ee:01", "My device").await.unwrap();
    let requests = server.finish();
    let sso_query = query(&requests[0]);
    assert_eq!(STANDARD.decode(field(&sso_query, "data")).unwrap(), format!("zh-CN:student:{}", md5_hex("private-password")).as_bytes());
    assert!(requests[1].to_ascii_lowercase().contains("cookie: session=account-one"));
    assert!(requests[3].starts_with("POST /home/delete?"));
    assert_eq!(field(&query(&requests[3]), "user_mac"), "AA-BB-CC-DD-EE-01");
    assert_eq!(field(&form(&requests[3]), "user_mac"), "AA-BB-CC-DD-EE-01");
    assert_eq!(field(&form(&requests[3]), "_csrf-8800"), "tok&+=");
    assert!(requests[7].starts_with("POST /user/delete-mac-auth?"));
    assert_eq!(field(&query(&requests[7]), "mac"), "AA-BB-CC-DD-EE-01");
    assert_eq!(field(&form(&requests[10]), "MacAuth[mac]"), "aa:bb:cc:dd:ee:01");
    assert_eq!(field(&form(&requests[10]), "MacAuth[remark]"), "My device");
    assert!(requests.iter().all(|request| !request.contains("private-password")));
}

#[tokio::test]
async fn session_mutation_rejects_unlisted_id_or_substituted_mac() {
    let server = LocalServer::start(vec![Reply::ok("authenticated"), Reply::ok(page(SESSION)), Reply::ok(page(SESSION)), Reply::ok(page(SESSION))]);
    let mut ss = client(&server.url);
    assert!(matches!(ss.list_sessions().await, Err(SrunError::SsoRedirectedToLogin(_))));
    ss.sso_login_with_password("student", "private-password").await.unwrap();
    let mut requested = ss.list_sessions().await.unwrap().remove(0);
    requested.mac = "12:34:56:78:90:ab".into();
    assert!(matches!(ss.end_session(&requested).await, Err(SrunError::NoMatchingSession(_))));
    requested.id = "999".into();
    assert!(matches!(ss.end_session(&requested).await, Err(SrunError::NoMatchingSession(_))));
    assert!(server.finish().iter().all(|request| request.starts_with("GET ")));
}

#[tokio::test]
async fn changes_are_not_reported_successful_without_verification() {
    let server = LocalServer::start(vec![Reply::ok("authenticated"), Reply::ok(page("")), Reply::ok("success"), Reply::ok(page("")), Reply::ok(page(MAC)), Reply::ok("success"), Reply::ok(page(MAC)), Reply::ok(page(SESSION)), Reply::ok(page(SESSION)), Reply::ok("success"), Reply::ok(page(SESSION))]);
    let mut ss = client(&server.url);
    ss.sso_login_with_password("student", "private-password").await.unwrap();
    assert!(matches!(ss.bind_mac_auth("aa:bb:cc:dd:ee:01", "").await, Err(SrunError::MacAuthFailed(_))));
    assert!(matches!(ss.unbind_mac_auth("aa:bb:cc:dd:ee:01").await, Err(SrunError::MacAuthFailed(_))));
    let session = ss.list_sessions().await.unwrap().remove(0);
    assert!(matches!(ss.end_session(&session).await, Err(SrunError::KickFailed(_))));
    server.finish();
}

#[tokio::test]
async fn login_redirects_fail_without_exposing_tokens_or_referers() {
    let server = LocalServer::start(vec![Reply::redirect("/login?data=secret-token"), Reply::ok("login")]);
    let mut ss = client(&server.url);
    let error = ss.sso_login_with_password("student", "private-password").await.unwrap_err();
    assert!(matches!(error, SrunError::SsoRedirectedToLogin(_)));
    assert!(!error.to_string().contains("secret-token"));
    assert!(matches!(ss.list_sessions().await, Err(SrunError::SsoRedirectedToLogin(_))));
    let requests = server.finish();
    assert!(!requests[1].to_ascii_lowercase().contains("referer:"));
}

#[tokio::test]
async fn cross_origin_redirect_errors_strip_credential_urls() {
    let server = LocalServer::start(vec![Reply::redirect("http://127.0.0.1:1/site/sso?data=redirect-secret")]);
    let mut ss = client(&server.url);
    let error = ss.sso_login_with_password("student", "private-password").await.unwrap_err();
    let message = error.to_string();
    assert!(!message.contains("redirect-secret"));
    assert!(!message.contains("private-password"));
    assert!(!message.contains(&md5_hex("private-password")));
    assert!(!message.contains("?data="));
    assert_eq!(server.finish().len(), 1);

    let server = LocalServer::start(vec![Reply::ok(r#"ip : "10.1.2.3""#), Reply::ok(r#"{"challenge":"challenge-secret"}"#), Reply::redirect("http://127.0.0.1:1/login?password=redirect-secret")]);
    let mut portal = SrunClient::new("student", "private-password", "1", BindOptions::default()).unwrap()
        .with_base_url(&server.url).with_timing(TimingConfig::zero());
    let error = portal.log_in().await.unwrap_err().to_string();
    assert!(!error.contains("redirect-secret"));
    assert!(!error.contains("private-password"));
    assert!(!error.contains("password="));
    assert!(!error.contains("info="));
    assert!(!error.contains("chksum="));
    assert_eq!(server.finish().len(), 3);
}

#[tokio::test]
async fn switching_account_discards_previous_cookie_jar() {
    let mut first = Reply::ok("authenticated");
    first.headers = "Set-Cookie: session=first-account; Path=/\r\n".into();
    let server = LocalServer::start(vec![first, Reply::redirect("/login"), Reply::ok("login")]);
    let mut ss = client(&server.url);
    ss.sso_login_with_password("first", "password-one").await.unwrap();
    assert!(ss.sso_login_with_password("second", "password-two").await.is_err());
    assert!(matches!(ss.list_sessions().await, Err(SrunError::SsoRedirectedToLogin(_))));
    let requests = server.finish();
    assert!(!requests[1].contains("first-account"));
}

#[tokio::test]
async fn end_all_only_disconnects_account_list_and_mac_updates_are_idempotent() {
    let server = LocalServer::start(vec![
        Reply::ok("authenticated"), Reply::ok(page(SESSION)), Reply::ok(page(SESSION)),
        Reply::ok("success"), Reply::ok(page("")), Reply::ok(page("")),
        Reply::ok(page(MAC)), Reply::ok(page("")),
    ]);
    let mut ss = client(&server.url);
    ss.sso_login_with_password("student", "private-password").await.unwrap();
    assert_eq!(ss.end_all_sessions().await.unwrap(), 1);
    assert_eq!(ss.end_all_sessions().await.unwrap(), 0);
    ss.bind_mac_auth("aa:bb:cc:dd:ee:01", "").await.unwrap();
    ss.unbind_mac_auth("aa:bb:cc:dd:ee:01").await.unwrap();
    let requests = server.finish();
    assert_eq!(requests.iter().filter(|request| request.starts_with("POST ")).count(), 1);
}

#[test]
fn off_campus_fallback_timeout_is_not_proxy_conflict() {
    let off_campus = SrunError::PortalUnreachable("172.26.8.11 get IP: request timed out".into());
    assert!(!off_campus.is_proxy_conflict());

    let fake_ip = SrunError::PortalUnreachable("portal.nwafu.edu.cn get IP: connection to fake-IP 198.18.x.x failed".into());
    assert!(fake_ip.is_proxy_conflict());

    let domain_timeout = SrunError::PortalUnreachable("portal.nwafu.edu.cn login: request timed out".into());
    assert!(domain_timeout.is_proxy_conflict());
}

fn session_link(id: &str, mac: &str) -> String {
    format!("<a href='/home/delete?id={id}&amp;user_mac={mac}'>Disconnect</a>")
}

#[tokio::test]
async fn bypass_filters_device_sorts_ids_retries_with_fresh_csrf_and_unbinds() {
    let own = ["2", "100", "10"].map(|id| session_link(id, "AA-BB-CC-DD-EE-01")).join("");
    let other = ["7", "9"].map(|id| session_link(id, "AA-BB-CC-DD-EE-02")).join("");
    let initial = page(&format!("{own}{other}"));
    let rotated = initial.replace("tok&amp;+=", "new-token");
    let remaining = page(&format!("{}{other}", ["2", "100"].map(|id| session_link(id, "AA-BB-CC-DD-EE-01")).join("")));
    let server = LocalServer::start(vec![
        Reply::ok("authenticated"), Reply::ok(&initial), Reply::ok("success"),
        Reply::ok(rotated), Reply::ok("success"), Reply::ok(remaining),
        Reply::ok(page(MAC)), Reply::ok("success"), Reply::ok(page("")),
    ]);
    let mut ss = client(&server.url);
    ss.sso_login_with_password("student", "private-password").await.unwrap();
    let report = ss.bypass("aa:bb:cc:dd:ee:01", 2).await.unwrap();
    assert_eq!(report.kicked, 1);
    assert!(report.warning.is_none());
    assert_eq!(report.sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["2", "100", "7", "9"]);
    let requests = server.finish();
    for index in [2, 4] {
        let pairs = query(&requests[index]);
        assert_eq!(field(&pairs, "id"), "10");
        let fake_mac = field(&pairs, "user_mac");
        assert_ne!(normalize_mac(fake_mac), "aa:bb:cc:dd:ee:01");
        assert_eq!(u8::from_str_radix(&fake_mac[..2], 16).unwrap() & 3, 2);
        assert_eq!(field(&form(&requests[index]), "user_mac"), fake_mac);
    }
    assert_eq!(field(&form(&requests[4]), "_csrf-8800"), "new-token");
    assert_eq!(field(&query(&requests[7]), "mac"), "AA-BB-CC-DD-EE-01");
}

#[tokio::test]
async fn bypass_all_leaves_single_sessions_and_mac_auth_untouched() {
    let first = ["2", "100", "10"].map(|id| session_link(id, "AA-BB-CC-DD-EE-01")).join("");
    let second = ["7", "9"].map(|id| session_link(id, "AA-BB-CC-DD-EE-02")).join("");
    let single = session_link("55", "AA-BB-CC-DD-EE-03");
    let first_remaining = ["2", "100"].map(|id| session_link(id, "AA-BB-CC-DD-EE-01")).join("");
    let remaining = format!("{first_remaining}{}{single}", session_link("7", "AA-BB-CC-DD-EE-02"));
    let server = LocalServer::start(vec![
        Reply::ok("authenticated"), Reply::ok(page(&format!("{first}{second}{single}"))),
        Reply::ok("success"), Reply::ok(page(&format!("{first_remaining}{second}{single}"))),
        Reply::ok("success"), Reply::ok(page(&remaining)),
    ]);
    let mut ss = client(&server.url);
    ss.sso_login_with_password("student", "private-password").await.unwrap();
    let report = ss.bypass("", 1).await.unwrap();
    assert_eq!(report.kicked, 2);
    assert!(report.warning.is_none());
    assert_eq!(report.sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["2", "100", "7", "55"]);
    let requests = server.finish();
    assert_eq!(field(&query(&requests[2]), "id"), "10");
    assert_eq!(field(&query(&requests[4]), "id"), "9");
}

#[tokio::test]
async fn bypass_does_not_claim_removal_or_unbind_when_session_remains() {
    let sessions = page(&format!("{SESSION}{}", session_link("102", "AA-BB-CC-DD-EE-01")));
    let server = LocalServer::start(vec![
        Reply::ok("authenticated"), Reply::ok(&sessions), Reply::ok("success"), Reply::ok(sessions),
    ]);
    let mut ss = client(&server.url);
    ss.sso_login_with_password("student", "private-password").await.unwrap();
    assert!(matches!(ss.bypass("aa:bb:cc:dd:ee:01", 1).await, Err(SrunError::KickFailed(_))));
    let requests = server.finish();
    assert!(requests.iter().all(|request| !request.contains("/user/")));
}

#[tokio::test]
async fn bypass_single_session_reports_mac_auth_failure_without_claiming_removal() {
    let server = LocalServer::start(vec![
        Reply::ok("authenticated"), Reply::ok(page(SESSION)), Reply::ok(page(MAC)),
        Reply::ok("<div class='alert-danger'>Cannot unbind</div>"),
    ]);
    let mut ss = client(&server.url);
    ss.sso_login_with_password("student", "private-password").await.unwrap();
    let report = ss.bypass("aa:bb:cc:dd:ee:01", 1).await.unwrap();
    assert_eq!(report.kicked, 0);
    assert_eq!(report.sessions[0].id, "101");
    assert!(report.warning.unwrap().contains("server rejected MAC-Auth"));
    assert!(server.finish().iter().all(|request| !request.starts_with("POST /home/delete")));
}

struct RoutingServer {
    url: String,
    thread: thread::JoinHandle<Vec<String>>,
}

impl RoutingServer {
    fn start(expected: usize, handler: impl Fn(&str) -> Reply + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let thread = thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..expected {
                let deadline = Instant::now() + Duration::from_secs(3);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            stream.set_nonblocking(false).unwrap();
                            break stream;
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(Instant::now() < deadline, "missing routed request");
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(error) => panic!("loopback router: {error}"),
                    }
                };
                let req = read_request(&mut stream);
                let reply = handler(&req);
                requests.push(req);
                write!(
                    stream,
                    "HTTP/1.1 {} Test\r\nContent-Length: {}\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n{}\r\n{}",
                    reply.status, reply.body.len(), reply.headers, reply.body
                )
                .unwrap();
            }
            requests
        });
        Self { url, thread }
    }

    fn finish(self) -> Vec<String> {
        self.thread.join().unwrap()
    }
}

#[tokio::test]
async fn selfservice_home_profile_products_and_manual_open() {
    let home_html = page(
        r#"
        <ul class="list-group">
          <li class="list-group-item"><b>用户名</b><a class="pull-right">2024010001</a></li>
          <li class="list-group-item"><b>状态</b><a class="btn btn-xs btn-warning">暂停</a></li>
        </ul>
        <button id="manualOpen">自助复通</button>
        <table id="w1" class="kv-grid-table">
          <thead><tr>
            <th>用户名</th><th>IP地址</th><th>上线时间</th><th>v4入流量</th><th>v4出流量</th>
            <th>产品名称</th><th>计费策略</th><th>MAC地址</th><th>当前余额</th><th>操作</th>
          </tr></thead>
          <tbody>
            <tr data-key="101">
              <td data-col-seq="0">2024010001</td>
              <td data-col-seq="1">10.10.1.2</td>
              <td data-col-seq="3">2026-11-30 09:00:00</td>
              <td data-col-seq="5">1.25G</td>
              <td data-col-seq="6">240M</td>
              <td data-col-seq="10">联通代拨测试</td>
              <td data-col-seq="11">中国联通校园用户</td>
              <td data-col-seq="13">aa:bb:cc:dd:ee:01</td>
              <td data-col-seq="19">(未设置)</td>
              <td data-col-seq="23"><a href="/home/delete?id=101&amp;user_mac=AA-BB-CC-DD-EE-01">断开</a></td>
            </tr>
          </tbody>
        </table>
        <table id="w3" class="kv-grid-table">
          <thead><tr>
            <th>产品名称</th><th>计费策略</th><th>已用流量</th><th>已用时长</th>
            <th>消费额</th><th>产品余额</th><th>产品开始时间</th><th>结算日期</th><th>套餐详情</th>
          </tr></thead>
          <tbody>
            <tr data-key="24">
              <td data-col-seq="1">联通代拨测试</td>
              <td data-col-seq="2">中国联通校园用户</td>
              <td data-col-seq="3">128.45G</td>
              <td data-col-seq="4">142时10分5秒</td>
              <td data-col-seq="6">0.00</td>
              <td data-col-seq="7">0.00</td>
              <td data-col-seq="10">2026-11-01</td>
              <td data-col-seq="11">2026-12-01</td>
              <td data-col-seq="12"></td>
            </tr>
          </tbody>
        </table>
        "#,
    );
    let users_html = page(
        r#"
        <table id="w0" class="table table-bordered detail-view">
          <tbody>
            <tr><th>用户名</th><td>2024010001</td></tr>
            <tr><th>姓名</th><td>测试用户</td></tr>
            <tr><th>用户组</th><td>本科生</td></tr>
          </tbody>
        </table>
        "#,
    );
    let mac_html = page(
        r#"
        <div class="kv-panel-before">
          无感知认证<span style="color: green">开启</span>
          <a class="btn btn-danger btn-sm" href="/user/open" title="关闭">关闭</a>
        </div>
        <table>
          <thead><tr><th>#</th><th>mac地址</th><th>备注</th><th>动作</th></tr></thead>
          <tbody>
            <tr data-key="77">
              <td>1</td>
              <td>aa:bb:cc:dd:ee:01</td>
              <td>
                <div class="kv-editable">
                  <button class="kv-editable-value">宿舍电脑</button>
                  <form class="kv-editable-form" action="/user/mac-auth" method="post">
                    <input type="hidden" name="hasEditable" value="0">
                    <input type="hidden" name="editableIndex" value="0">
                    <input type="hidden" name="editableKey" value="77">
                    <input type="hidden" name="editableAttribute" value="remark">
                    <input type="hidden" name="mac" value="aa:bb:cc:dd:ee:01">
                  </form>
                </div>
              </td>
              <td><a href="/user/delete-mac-auth?mac=aa:bb:cc:dd:ee:01">删除</a></td>
            </tr>
          </tbody>
        </table>
        "#,
    );

    let home_for_router = home_html.clone();
    let server = RoutingServer::start(6, move |req| {
        let target = req.split_whitespace().nth(1).unwrap_or_default();
        if target.starts_with("/site/sso") {
            Reply::ok("authenticated")
        } else if req.starts_with("POST /home/manual-open") {
            Reply::ok(r#"{"success":true,"message":"账号已复通"}"#)
        } else if target.starts_with("/home") {
            Reply::ok(home_for_router.clone())
        } else if target.starts_with("/users") {
            Reply::ok(users_html.clone())
        } else if target.starts_with("/user/mac-auth") {
            Reply::ok(mac_html.clone())
        } else {
            panic!("unexpected path: {target}");
        }
    });

    let mut ss = client(&server.url);
    ss.sso_login_with_password("2024010001", "private-password").await.unwrap();
    let overview = ss.home_overview().await.unwrap();
    assert_eq!(overview.profile.username, "2024010001");
    assert_eq!(overview.profile.real_name, "测试用户");
    assert_eq!(overview.profile.user_group, "本科生");
    assert_eq!(overview.user_status, "暂停");
    assert!(overview.can_manual_open);
    assert_eq!(overview.sessions.len(), 1);
    assert_eq!(overview.sessions[0].in_bytes_text, "1.25G");
    assert_eq!(overview.sessions[0].out_bytes_text, "240M");
    assert_eq!(overview.sessions[0].product_name, "联通代拨测试");
    assert_eq!(overview.sessions[0].billing_policy, "中国联通校园用户");
    assert_eq!(overview.active_products.len(), 1);
    assert_eq!(overview.active_products[0].id, "24");
    assert_eq!(overview.active_products[0].used_traffic, "128.45G");
    assert_eq!(overview.active_products[0].checkout_date, "2026-12-01");
    assert_eq!(overview.mac_auth.global_enabled, Some(true));
    assert_eq!(overview.mac_auth.entries[0].editable_key, "77");
    assert_eq!(overview.mac_auth.entries[0].editable_index, "0");

    let open = ss.manual_open().await.unwrap();
    assert!(open.success);
    assert_eq!(open.message, "账号已复通");

    let requests = server.finish();
    let manual_post = requests.iter().find(|r| r.starts_with("POST /home/manual-open")).unwrap();
    assert!(manual_post.to_ascii_lowercase().contains("x-requested-with: xmlhttprequest"));
    assert_eq!(field(&form(manual_post), "_csrf-8800"), "tok&+=");
}

#[tokio::test]
async fn mac_auth_global_toggle_add_and_kartik_inline_remark_update() {
    let row_html = |enabled: bool, remark: &str| {
        let (status_txt, link_title) = if enabled { ("开启", "关闭") } else { ("关闭", "开启") };
        page(&format!(
            r#"
            <div class="kv-panel-before">
              无感知认证<span>{status_txt}</span>
              <a class="btn btn-sm" href="/user/open" title="{link_title}">{link_title}</a>
            </div>
            <table>
              <thead><tr><th>#</th><th>mac地址</th><th>备注</th><th>动作</th></tr></thead>
              <tbody>
                <tr data-key="88">
                  <td>1</td>
                  <td>aa:bb:cc:dd:ee:01</td>
                  <td>
                    <div class="kv-editable">
                      <button class="kv-editable-value">{remark}</button>
                      <form class="kv-editable-form" action="/user/mac-auth" method="post">
                        <input type="hidden" name="hasEditable" value="0">
                        <input type="hidden" name="editableIndex" value="0">
                        <input type="hidden" name="editableKey" value="88">
                        <input type="hidden" name="editableAttribute" value="remark">
                        <input type="hidden" name="mac" value="aa:bb:cc:dd:ee:01">
                      </form>
                    </div>
                  </td>
                  <td><a href="/user/delete-mac-auth?mac=aa:bb:cc:dd:ee:01">删除</a></td>
                </tr>
              </tbody>
            </table>
            "#
        ))
    };

    let empty_page = page(
        r#"
        <div class="kv-panel-before">
          无感知认证<span>关闭</span>
          <a class="btn btn-sm" href="/user/open" title="开启">开启</a>
        </div>
        <table><thead><tr><th>#</th><th>mac地址</th><th>备注</th><th>动作</th></tr></thead><tbody></tbody></table>
        "#,
    );

    let server = LocalServer::start(vec![
        Reply::ok("authenticated"),
        // toggle_global_mac_auth: GET /user/open + GET /user/mac-auth
        Reply::ok("toggled"),
        Reply::ok(empty_page.clone()),
        // add_mac_auth: GET /user/mac-auth + POST /user/mac-auth + GET (verify) + GET (overview)
        Reply::ok(empty_page),
        Reply::ok("added"),
        Reply::ok(row_html(false, "实验室主机")),
        Reply::ok(row_html(false, "实验室主机")),
        // update_mac_auth_remark: GET /user/mac-auth + POST /user/mac-auth (AJAX) + GET (overview)
        Reply::ok(row_html(false, "实验室主机")),
        Reply::ok(r#"{"output":"MacBook Pro","message":""}"#),
        Reply::ok(row_html(true, "MacBook Pro")),
    ]);

    let mut ss = client(&server.url);
    ss.sso_login_with_password("student", "private-password").await.unwrap();

    // Validation rejects empty remark on add_mac_auth.
    assert!(matches!(
        ss.add_mac_auth("AA-BB-CC-DD-EE-01", "   ").await,
        Err(SrunError::MacAuthFailed(_))
    ));

    let toggled = ss.toggle_global_mac_auth().await.unwrap();
    assert_eq!(toggled.global_enabled, Some(false));

    let added = ss.add_mac_auth("AA-BB-CC-DD-EE-01", "实验室主机").await.unwrap();
    assert_eq!(added.entries.len(), 1);
    assert_eq!(added.entries[0].remark, "实验室主机");

    let updated = ss
        .update_mac_auth_remark("aa:bb:cc:dd:ee:01", "MacBook Pro", Some("88"), Some("0"))
        .await
        .unwrap();
    assert_eq!(updated.entries[0].remark, "MacBook Pro");
    assert_eq!(updated.global_enabled, Some(true));

    let requests = server.finish();
    assert!(requests[1].starts_with("GET /user/open"));
    assert!(requests[4].starts_with("POST /user/mac-auth"));
    assert_eq!(field(&form(&requests[4]), "MacAuth[mac]"), "aa:bb:cc:dd:ee:01");
    assert_eq!(field(&form(&requests[4]), "MacAuth[remark]"), "实验室主机");

    let ajax = &requests[8];
    assert!(ajax.starts_with("POST /user/mac-auth"));
    assert!(ajax.to_ascii_lowercase().contains("x-requested-with: xmlhttprequest"));
    let ajax_form = form(ajax);
    assert_eq!(field(&ajax_form, "_csrf-8800"), "tok&+=");
    assert_eq!(field(&ajax_form, "hasEditable"), "1");
    assert_eq!(field(&ajax_form, "editableIndex"), "0");
    assert_eq!(field(&ajax_form, "editableKey"), "88");
    assert_eq!(field(&ajax_form, "editableAttribute"), "remark");
    assert_eq!(field(&ajax_form, "mac"), "aa:bb:cc:dd:ee:01");
    assert_eq!(field(&ajax_form, "remark"), "MacBook Pro");
}

#[tokio::test]
async fn product_transfer_handles_student_and_carrier_responses() {
    let transfer_page = page(
        r#"
        <form id="product-form" action="/product/change-product" method="post">
          <label><input type="radio" name="ChangeProductForm[src]" value="24"> 联通代拨测试</label>
          <label><input type="radio" name="ChangeProductForm[src]" value="1"> 学生包月20元</label>
        </form>
        <table class="table detail-view">
          <thead><tr>
            <th>转移前产品</th><th>转移后产品</th><th>转移日期</th><th>申请时间</th><th>转移状态</th><th>操作</th>
          </tr></thead>
          <tbody>
            <tr>
              <td>学生包月20元</td><td>学生包月30元</td><td>2026-12-01</td>
              <td>2026-11-28 10:00:00</td><td>待生效</td><td></td>
            </tr>
          </tbody>
        </table>
        <script>var fees = {"24":"0.00","1":"10.00"};</script>
        "#,
    );

    let server = LocalServer::start(vec![
        Reply::ok("authenticated"),
        Reply::ok(transfer_page.clone()),
        Reply::ok(r#"{"24":[]}"#),
        Reply::ok(r#"{"products":{"2":"学生包月30元","3":"按量计费"},"type":{"1":"立即生效","2":"下个周期生效"}}"#),
        Reply::ok(transfer_page),
        Reply::ok("submitted"),
    ]);

    let mut ss = client(&server.url);
    ss.sso_login_with_password("student", "private-password").await.unwrap();

    let overview = ss.fetch_product_transfer().await.unwrap();
    assert_eq!(overview.products.len(), 2);
    assert_eq!(overview.products[0].id, "24");
    assert_eq!(overview.products[0].name, "联通代拨测试");
    assert_eq!(overview.fees.get("1").map(String::as_str), Some("10.00"));
    assert_eq!(overview.next_product_logs.len(), 1);
    assert_eq!(overview.next_product_logs[0].to_product, "学生包月30元");

    // Carrier product returns empty array — handled gracefully as non-transferable.
    let carrier = ss.product_transfer_targets("24").await.unwrap();
    assert!(!carrier.transferable);
    assert!(carrier.targets.is_empty());

    // Student product returns selectable destinations and effective modes.
    let student_targets = ss.product_transfer_targets("1").await.unwrap();
    assert!(student_targets.transferable);
    assert_eq!(student_targets.targets.len(), 2);
    assert_eq!(student_targets.targets[0].id, "2");
    assert_eq!(student_targets.change_types.len(), 2);
    assert_eq!(student_targets.change_types[1].id, "2");

    // Same src & dst rejected before any network call.
    assert!(ss.change_product("1", "1", "2").await.is_err());

    ss.change_product("1", "2", "2").await.unwrap();

    let requests = server.finish();
    assert!(requests[2].starts_with("GET /product/product-info?id=24"));
    assert!(requests[3].starts_with("GET /product/product-info?id=1"));
    let post = &requests[5];
    assert!(post.starts_with("POST /product/change-product"));
    let post_form = form(post);
    assert_eq!(field(&post_form, "_csrf-8800"), "tok&+=");
    assert_eq!(field(&post_form, "ChangeProductForm[src]"), "1");
    assert_eq!(field(&post_form, "ChangeProductForm[dst]"), "2");
    assert_eq!(field(&post_form, "ChangeProductForm[type]"), "2");
}

#[tokio::test]
async fn usage_details_parses_hidden_raw_bytes_seconds_and_aggregates() {
    let detail_page_1 = page(
        r#"
        <div class="summary">第 1-2 条，共 12 条数据.</div>
        <table id="w0" class="kv-grid-table">
          <thead><tr>
            <th>用户名</th><th>上线时间</th><th>下线时间</th><th>mac地址</th>
            <th>IP地址</th><th>产品名称</th><th>当前余额</th>
            <th style="display:none">总流量</th><th>总流量</th>
            <th style="display:none">时长</th><th>时长</th><th>消费额</th>
          </tr></thead>
          <tbody>
            <tr>
              <td data-col-seq="0">student</td>
              <td data-col-seq="1">2026-11-28 08:00:00</td>
              <td data-col-seq="2">2026-11-28 10:00:00</td>
              <td data-col-seq="3">AA-BB-CC-DD-EE-01</td>
              <td data-col-seq="5">10.1.1.1</td>
              <td data-col-seq="10">联通代拨测试</td>
              <td data-col-seq="12">0.00</td>
              <td data-col-seq="14" style="display: none;">1073741824</td>
              <td data-col-seq="15">1.00G</td>
              <td data-col-seq="16" style="display: none;">7200</td>
              <td data-col-seq="17">2时0分0秒</td>
              <td data-col-seq="18">0.00</td>
            </tr>
            <tr>
              <td data-col-seq="0">student</td>
              <td data-col-seq="1">2026-11-28 14:00:00</td>
              <td data-col-seq="2">2026-11-28 15:00:00</td>
              <td data-col-seq="3">aa:bb:cc:dd:ee:02</td>
              <td data-col-seq="5">10.1.1.2</td>
              <td data-col-seq="10">联通代拨测试</td>
              <td data-col-seq="12">0.00</td>
              <td data-col-seq="14" style="display: none;">536870912</td>
              <td data-col-seq="15">512M</td>
              <td data-col-seq="16" style="display: none;">3600</td>
              <td data-col-seq="17">1时0分0秒</td>
              <td data-col-seq="18">1.50</td>
            </tr>
          </tbody>
        </table>
        "#,
    );
    let detail_page_2 = page(
        r#"
        <div class="summary">第 11-12 条，共 12 条数据.</div>
        <table id="w0" class="kv-grid-table">
          <thead><tr>
            <th>用户名</th><th>上线时间</th><th>下线时间</th><th>mac地址</th>
            <th>IP地址</th><th>产品名称</th><th>当前余额</th>
            <th style="display:none">总流量</th><th>总流量</th>
            <th style="display:none">时长</th><th>时长</th><th>消费额</th>
          </tr></thead>
          <tbody>
            <tr>
              <td data-col-seq="0">student</td>
              <td data-col-seq="1">2026-11-29 09:00:00</td>
              <td data-col-seq="2">2026-11-29 09:30:00</td>
              <td data-col-seq="3">aa:bb:cc:dd:ee:01</td>
              <td data-col-seq="5">10.1.1.1</td>
              <td data-col-seq="10">联通代拨测试</td>
              <td data-col-seq="12">0.00</td>
              <td data-col-seq="14" style="display: none;">268435456</td>
              <td data-col-seq="15">256M</td>
              <td data-col-seq="16" style="display: none;">1800</td>
              <td data-col-seq="17">30分0秒</td>
              <td data-col-seq="18">0.50</td>
            </tr>
          </tbody>
        </table>
        "#,
    );

    let server = LocalServer::start(vec![
        Reply::ok("authenticated"),
        Reply::ok(detail_page_1),
        Reply::ok(detail_page_2),
    ]);
    let mut ss = client(&server.url);
    ss.sso_login_with_password("student", "private-password").await.unwrap();

    let usage = ss.fetch_usage_details(7).await.unwrap();
    assert_eq!(usage.days, 7);
    assert_eq!(usage.total_count, 12);
    assert_eq!(usage.fetched_count, 3);
    assert!(usage.truncated);
    assert_eq!(usage.total_bytes, 1_073_741_824 + 536_870_912 + 268_435_456);
    assert_eq!(usage.total_seconds, 7200 + 3600 + 1800);
    assert!((usage.total_cost - 2.0).abs() < 1e-6);
    assert_eq!(usage.daily_buckets.len(), 2);
    assert_eq!(usage.daily_buckets[0].date, "2026-11-28");
    assert_eq!(usage.daily_buckets[0].bytes, 1_073_741_824 + 536_870_912);
    assert_eq!(usage.daily_buckets[0].sessions, 2);
    assert_eq!(usage.daily_buckets[1].date, "2026-11-29");
    assert_eq!(usage.daily_buckets[1].bytes, 268_435_456);
    assert_eq!(usage.device_buckets.len(), 2);
    assert_eq!(usage.device_buckets[0].mac, "aa:bb:cc:dd:ee:01");
    assert_eq!(usage.device_buckets[0].bytes, 1_073_741_824 + 268_435_456);
    assert_eq!(usage.device_buckets[0].sessions, 2);
    assert_eq!(usage.device_buckets[1].mac, "aa:bb:cc:dd:ee:02");

    let requests = server.finish();
    let q1 = query(&requests[1]);
    assert_eq!(field(&q1, "page"), "1");
    assert!(!field(&q1, "add_time").is_empty());
    assert!(!field(&q1, "drop_time").is_empty());
    assert_eq!(field(&query(&requests[2]), "page"), "2");
}

#[tokio::test]
async fn billing_parses_checkout_hidden_raw_metrics_and_payment_history() {
    let checkout_html = page(
        r#"
        <div class="summary">第 1-1 条，共 1 条数据.</div>
        <table id="w0" class="kv-grid-table">
          <thead><tr>
            <th>用户名</th><th>费用</th><th>实时费用</th><th>产品</th>
            <th style="display:none">总流量</th><th>总流量</th>
            <th style="display:none">时长</th><th>时长</th>
          </tr></thead>
          <tbody>
            <tr data-key="501">
              <td data-col-seq="1">student</td>
              <td data-col-seq="2">0.00</td>
              <td data-col-seq="3">0.00</td>
              <td data-col-seq="4">联通代拨测试</td>
              <td data-col-seq="6" style="display: none;">214748364800</td>
              <td data-col-seq="7">200.000G</td>
              <td data-col-seq="8" style="display: none;">360000</td>
              <td data-col-seq="9">100时0分0秒</td>
            </tr>
          </tbody>
        </table>
        "#,
    );
    let pay_html = page(
        r#"
        <div class="summary">第 1-1 条，共 1 条数据.</div>
        <table id="w0" class="kv-grid-table">
          <thead><tr>
            <th>用户名</th><th>缴费金额</th><th>产品</th><th>缴费时间</th><th>管理员</th>
          </tr></thead>
          <tbody>
            <tr data-key="901">
              <td data-col-seq="1">student</td>
              <td data-col-seq="2">50.00</td>
              <td data-col-seq="5">学生包月20元</td>
              <td data-col-seq="6">2026-11-01 12:00:00</td>
              <td data-col-seq="7">一卡通自助</td>
            </tr>
          </tbody>
        </table>
        "#,
    );

    let server = RoutingServer::start(3, move |req| {
        let target = req.split_whitespace().nth(1).unwrap_or_default();
        if target.starts_with("/site/sso") {
            Reply::ok("authenticated")
        } else if target.starts_with("/log/check-out") {
            Reply::ok(checkout_html.clone())
        } else if target.starts_with("/log/pay") {
            Reply::ok(pay_html.clone())
        } else {
            panic!("unexpected billing path: {target}");
        }
    });

    let mut ss = client(&server.url);
    ss.sso_login_with_password("student", "private-password").await.unwrap();
    let billing = ss.fetch_billing().await.unwrap();
    assert_eq!(billing.checkouts.len(), 1);
    assert_eq!(billing.checkouts[0].id, "501");
    assert_eq!(billing.checkouts[0].product_name, "联通代拨测试");
    assert_eq!(billing.checkouts[0].bytes, 214_748_364_800);
    assert_eq!(billing.checkouts[0].seconds, 360_000);
    assert_eq!(billing.payments.len(), 1);
    assert_eq!(billing.payments[0].amount, "50.00");
    assert_eq!(billing.payments[0].product_name, "学生包月20元");
    assert_eq!(billing.payments[0].paid_at, "2026-11-01 12:00:00");
    assert_eq!(billing.payments[0].operator, "一卡通自助");
    server.finish();
}

#[tokio::test]
async fn end_other_sessions_kicks_only_non_local_macs() {
    let own = session_link("101", "AA-BB-CC-DD-EE-01");
    let other1 = session_link("202", "AA-BB-CC-DD-EE-02");
    let other2 = session_link("303", "AA-BB-CC-DD-EE-03");
    let all_three = page(&format!("{own}{other1}{other2}"));
    let after_first = page(&format!("{own}{other2}"));
    let own_only = page(&own);

    let server = LocalServer::start(vec![
        Reply::ok("authenticated"),
        // list_sessions
        Reply::ok(all_three.clone()),
        // end_session(202): home -> POST delete -> verify list
        Reply::ok(all_three),
        Reply::ok("success"),
        Reply::ok(after_first.clone()),
        // end_session(303): home -> POST delete -> verify list
        Reply::ok(after_first),
        Reply::ok("success"),
        Reply::ok(own_only),
    ]);

    let mut ss = client(&server.url);
    ss.sso_login_with_password("student", "private-password").await.unwrap();
    assert!(matches!(
        ss.end_other_sessions("").await,
        Err(SrunError::MacUndetected(_))
    ));
    let kicked = ss.end_other_sessions("aa:bb:cc:dd:ee:01").await.unwrap();
    assert_eq!(kicked, 2);

    let requests = server.finish();
    let posts: Vec<&String> = requests.iter().filter(|r| r.starts_with("POST /home/delete")).collect();
    assert_eq!(posts.len(), 2);
    assert_eq!(field(&query(posts[0]), "id"), "202");
    assert_eq!(field(&query(posts[1]), "id"), "303");
}

#[tokio::test]
async fn mac_auth_clear_remark_uses_dash_sentinel_and_reads_back_empty() {
    let row_html = |remark: &str| {
        page(&format!(
            r#"
            <table>
              <thead><tr><th>#</th><th>mac地址</th><th>备注</th><th>动作</th></tr></thead>
              <tbody>
                <tr data-key="88">
                  <td>1</td>
                  <td>aa:bb:cc:dd:ee:01</td>
                  <td>
                    <div class="kv-editable">
                      <button class="kv-editable-value">{remark}</button>
                      <form class="kv-editable-form" action="/user/mac-auth" method="post">
                        <input type="hidden" name="hasEditable" value="0">
                        <input type="hidden" name="editableIndex" value="0">
                        <input type="hidden" name="editableKey" value="88">
                        <input type="hidden" name="editableAttribute" value="remark">
                        <input type="hidden" name="mac" value="aa:bb:cc:dd:ee:01">
                      </form>
                    </div>
                  </td>
                  <td><a href="/user/delete-mac-auth?mac=aa:bb:cc:dd:ee:01">删除</a></td>
                </tr>
              </tbody>
            </table>
            "#
        ))
    };

    let server = LocalServer::start(vec![
        Reply::ok("authenticated"),
        Reply::ok(row_html("旧备注")),
        Reply::ok(r#"{"output":"-","message":""}"#),
        Reply::ok(row_html("- × 编辑 备注")),
    ]);

    let mut ss = client(&server.url);
    ss.sso_login_with_password("student", "private-password").await.unwrap();
    let cleared = ss
        .update_mac_auth_remark("aa:bb:cc:dd:ee:01", "   ", Some("88"), Some("0"))
        .await
        .unwrap();
    assert_eq!(cleared.entries.len(), 1);
    assert_eq!(cleared.entries[0].remark, "");

    let requests = server.finish();
    let ajax = &requests[2];
    assert!(ajax.starts_with("POST /user/mac-auth"));
    let ajax_form = form(ajax);
    assert_eq!(field(&ajax_form, "hasEditable"), "1");
    assert_eq!(field(&ajax_form, "editableKey"), "88");
    assert_eq!(field(&ajax_form, "editableIndex"), "0");
    assert_eq!(field(&ajax_form, "remark"), "-");
}
