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
