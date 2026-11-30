use std::time::Duration;

pub const PORTAL_DOMAIN: &str = "https://portal.nwafu.edu.cn";
pub const PORTAL_FALLBACK: &str = "172.26.8.11";

pub const SELF_SERVICE_DOMAIN: &str = "https://service.nwafu.edu.cn";
pub const SELF_SERVICE_FALLBACK: &str = "172.26.8.13";

pub const CAMPUS_DNS_SERVERS: [&str; 2] = ["210.27.82.101", "210.27.82.102"];

pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

pub const PORTAL_TIMEOUT: Duration = Duration::from_secs(15);
pub const SELF_SERVICE_TIMEOUT: Duration = Duration::from_secs(15);
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
pub const DNS_TIMEOUT: Duration = Duration::from_secs(3);

pub const LOGIN_SETTLE_DELAY: Duration = Duration::from_secs(1);
pub const LOGOUT_SETTLE_DELAY: Duration = Duration::from_secs(3);
pub const LOGIN_INFO_RETRY: usize = 5;
pub const LOGIN_INFO_RETRY_GAP: Duration = Duration::from_millis(500);

pub const KICK_RETRY: usize = 2;
pub const KICK_RETRY_GAP: Duration = Duration::from_millis(800);
pub const BYPASS_VERIFY_DELAY: Duration = Duration::from_millis(500);
