use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::STANDARD, Engine};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::srun::BindOptions;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("storage I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid configuration: {0}")]
    Invalid(&'static str),
    #[error("credential encryption or authentication failed")]
    Crypto,
}

type Result<T, E = StoreError> = std::result::Result<T, E>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub username: String,
    pub acid: String,
    pub force: bool,
    pub logout_mode: String,
    pub bind: BindOptions,
}

impl Default for Account {
    fn default() -> Self {
        Self {
            id: String::new(), name: String::new(), username: String::new(),
            acid: "1".into(), force: false, logout_mode: "portal".into(),
            bind: BindOptions::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub keep_alive: bool,
    pub authenticate_on_open: bool,
    pub poll_secs: u64,
    pub network_trigger: bool,
    pub wake_trigger: bool,
    pub off_campus: String,
    pub pause_on_logout: bool,
    pub retries: u32,
    pub notification: String,
    pub low_balance: Option<f64>,
    pub disconnect_on_low_balance: bool,
    pub theme: String,
    pub locale: String,
    pub autostart: bool,
    pub start_hidden: bool,
    pub close_to_tray: bool,
    pub auto_sync_cli: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            keep_alive: false, authenticate_on_open: false, poll_secs: 60,
            network_trigger: true, wake_trigger: true, off_campus: "idle".into(),
            pause_on_logout: true, retries: 3, notification: "important".into(),
            low_balance: Some(5.0), disconnect_on_low_balance: false,
            theme: "system".into(), locale: "zh-CN".into(),
            autostart: false, start_hidden: false, close_to_tray: true,
            auto_sync_cli: false,
        }
    }
}

impl Settings {
    fn validate(&self) -> Result<()> {
        if (self.poll_secs != 0 && !(5..=3600).contains(&self.poll_secs)) || self.retries > 10 {
            return Err(StoreError::Invalid("poll interval or retry count out of range"));
        }
        if !["idle", "slow", "poll"].contains(&self.off_campus.as_str())
            || !["important", "all", "off"].contains(&self.notification.as_str())
            || !["system", "light", "dark"].contains(&self.theme.as_str())
            || !["zh-CN", "en"].contains(&self.locale.as_str())
            || self.low_balance.is_some_and(|n| !n.is_finite() || n < 0.0)
        {
            return Err(StoreError::Invalid("unsupported setting value"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiConfig {
    pub accounts: Vec<Account>,
    pub active_id: Option<String>,
    pub settings: Settings,
}

#[derive(Clone, Serialize, Deserialize)]
struct SealedPassword {
    nonce: String,
    ciphertext: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct DiskState {
    version: u32,
    config: GuiConfig,
    credentials: BTreeMap<String, SealedPassword>,
}

impl Default for DiskState {
    fn default() -> Self {
        Self { version: 1, config: GuiConfig::default(), credentials: BTreeMap::new() }
    }
}

/// The local key protects credentials at rest, not against another process running
/// as the same OS user. Public snapshots must use `config`, never the disk state.
pub struct Store {
    root: PathBuf,
    cli_path: Option<PathBuf>,
    key: [u8; 32],
    state: DiskState,
}

impl Drop for Store {
    fn drop(&mut self) {
        for byte in &mut self.key {
            // Volatile zeroization prevents the optimizer from eliding key wipe on drop.
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
    }
}

impl Store {
    pub fn default_dir() -> Result<PathBuf> {
        Ok(user_config_dir()?.join("nwafu-srun-gui"))
    }

    pub fn open(root: PathBuf) -> Result<Self> {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let cli_path = None;
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let cli_path = Some(user_config_dir()?.join("nwafu-srun/config.json"));
        Self::open_with_cli(root, cli_path)
    }

    fn open_with_cli(root: PathBuf, cli_path: Option<PathBuf>) -> Result<Self> {
        private_dir(&root)?;
        let state_path = root.join("store.json");
        let state = match read_private(&state_path) {
            Ok(bytes) => serde_json::from_slice::<DiskState>(&bytes)
                .map_err(|_| StoreError::Invalid("invalid GUI store"))?,
            Err(StoreError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => DiskState::default(),
            Err(e) => return Err(e),
        };
        validate_state(&state)?;
        let key_path = root.join("device.key");
        let key = match read_private(&key_path) {
            Ok(bytes) => bytes.try_into().map_err(|_| StoreError::Invalid("invalid device key"))?,
            Err(StoreError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                if !state.credentials.is_empty() {
                    return Err(StoreError::Invalid("device key is missing"));
                }
                let mut key = [0; 32];
                OsRng.fill_bytes(&mut key);
                // create_new prevents a second instance from replacing an existing key.
                match create_private(&key_path) {
                    Ok(mut file) => { file.write_all(&key)?; file.sync_all()?; key }
                    Err(StoreError::Io(e)) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        read_private(&key_path)?.try_into()
                            .map_err(|_| StoreError::Invalid("invalid device key"))?
                    }
                    Err(e) => return Err(e),
                }
            }
            Err(e) => return Err(e),
        };
        Ok(Self { root, cli_path, key, state })
    }

    pub fn config(&self) -> &GuiConfig { &self.state.config }

    pub fn active_account(&self) -> Option<&Account> {
        let id = self.state.config.active_id.as_ref()?;
        self.state.config.accounts.iter().find(|a| &a.id == id)
    }

    pub fn password(&self, id: &str) -> Result<Option<String>> {
        self.require_account(id)?;
        let Some(sealed) = self.state.credentials.get(id) else { return Ok(None); };
        let nonce = STANDARD.decode(&sealed.nonce).map_err(|_| StoreError::Crypto)?;
        if nonce.len() != 12 { return Err(StoreError::Crypto); }
        let ciphertext = STANDARD.decode(&sealed.ciphertext).map_err(|_| StoreError::Crypto)?;
        let cipher = ChaCha20Poly1305::new((&self.key).into());
        let plaintext = cipher.decrypt(Nonce::from_slice(&nonce), Payload {
            msg: &ciphertext, aad: id.as_bytes(),
        }).map_err(|_| StoreError::Crypto)?;
        String::from_utf8(plaintext).map(Some).map_err(|_| StoreError::Crypto)
    }

    pub fn save_account(&mut self, account: Account, password: Option<String>) -> Result<Account> {
        let (next, account) = self.account_update(account, password)?;
        self.persist(next)?;
        Ok(account)
    }

    fn account_update(&self, mut account: Account, password: Option<String>) -> Result<(DiskState, Account)> {
        let new = account.id.is_empty();
        if new { account.id = Uuid::new_v4().to_string(); }
        else { self.require_account(&account.id)?; }
        normalize_account(&mut account)?;
        if new && password.as_deref().unwrap_or_default().is_empty() {
            return Err(StoreError::Invalid("new account requires a password"));
        }
        let mut next = self.state.clone();
        if let Some(password) = password {
            if password.is_empty() { return Err(StoreError::Invalid("password cannot be empty")); }
            let mut nonce = [0; 12];
            OsRng.fill_bytes(&mut nonce);
            let cipher = ChaCha20Poly1305::new((&self.key).into());
            let ciphertext = cipher.encrypt(Nonce::from_slice(&nonce), Payload {
                msg: password.as_bytes(), aad: account.id.as_bytes(),
            }).map_err(|_| StoreError::Crypto)?;
            next.credentials.insert(account.id.clone(), SealedPassword {
                nonce: STANDARD.encode(nonce), ciphertext: STANDARD.encode(ciphertext),
            });
        }
        if new {
            next.config.accounts.push(account.clone());
        } else if let Some(existing) = next.config.accounts.iter_mut().find(|a| a.id == account.id) {
            *existing = account.clone();
        }
        if next.config.active_id.is_none() { next.config.active_id = Some(account.id.clone()); }
        Ok((next, account))
    }

    pub fn select_account(&mut self, id: &str) -> Result<()> {
        self.require_account(id)?;
        let mut next = self.state.clone();
        next.config.active_id = Some(id.to_owned());
        self.persist(next)
    }

    pub fn delete_account(&mut self, id: &str) -> Result<()> {
        self.require_account(id)?;
        let mut next = self.state.clone();
        next.config.accounts.retain(|a| a.id != id);
        next.credentials.remove(id);
        if next.config.active_id.as_deref() == Some(id) {
            next.config.active_id = next.config.accounts.first().map(|a| a.id.clone());
        }
        self.persist(next)
    }

    pub fn save_settings(&mut self, settings: Settings) -> Result<()> {
        settings.validate()?;
        let mut next = self.state.clone();
        next.config.settings = settings;
        self.persist(next)
    }

    pub fn can_import(&self) -> bool {
        let Some(path) = &self.cli_path else { return false; };
        read_cli(path).is_ok_and(|v| {
            nonempty_string(&v, "username").is_some() && nonempty_string(&v, "password").is_some()
        })
    }

    pub fn import_cli(&mut self) -> Result<Account> {
        let path = self.cli_path.as_ref().ok_or(StoreError::Invalid("CLI import is unavailable on this platform"))?;
        let cli = read_cli(path)?;
        let username = nonempty_string(&cli, "username")
            .ok_or(StoreError::Invalid("CLI username is missing"))?;
        let password = nonempty_string(&cli, "password")
            .ok_or(StoreError::Invalid("CLI password is missing"))?.to_owned();
        let mut account = Account {
            username: username.into(), name: username.into(),
            acid: nonempty_string(&cli, "acid").unwrap_or("1").into(),
            force: cli.get("force").and_then(Value::as_bool).unwrap_or(false),
            logout_mode: nonempty_string(&cli, "logout_mode").unwrap_or("portal").into(),
            bind: BindOptions {
                ip: nonempty_string(&cli, "bind_ip").unwrap_or_default().into(),
                interface: nonempty_string(&cli, "bind_interface").unwrap_or_default().into(),
            },
            ..Account::default()
        };
        // Repeated import updates the same identity instead of accumulating duplicates.
        if let Some(existing) = self.config().accounts.iter().find(|a| a.username == account.username) {
            account.id = existing.id.clone();
            account.name = existing.name.clone();
        }
        let (mut next, account) = self.account_update(account, Some(password))?;
        next.config.active_id = Some(account.id.clone());
        if let Some(auto_auth) = cli.get("auto_auth").and_then(Value::as_bool) {
            next.config.settings.authenticate_on_open = auto_auth;
        }
        if let Some(retries) = cli.get("retries") {
            next.config.settings.retries = retries.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or(StoreError::Invalid("invalid CLI retry count"))?;
        }
        next.config.settings.validate()?;
        self.persist(next)?;
        Ok(account)
    }

    /// Explicit export includes the plaintext password required by CLI v1. Unknown
    /// CLI fields are retained, and unsupported versions are never overwritten.
    pub fn export_cli(&self) -> Result<PathBuf> {
        let path = self.cli_path.as_ref().ok_or(StoreError::Invalid("CLI export is unavailable on this platform"))?;
        let account = self.active_account().ok_or(StoreError::Invalid("no active account"))?;
        let password = self.password(&account.id)?.ok_or(StoreError::Invalid("password is missing"))?;
        let mut cli = match read_cli(path) {
            Ok(cli) => cli,
            Err(StoreError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Map::new(),
            Err(e) => return Err(e),
        };
        cli.insert("version".into(), Value::from(1));
        for (key, value) in [
            ("username", account.username.as_str()), ("password", password.as_str()),
            ("acid", account.acid.as_str()), ("logout_mode", account.logout_mode.as_str()),
            ("bind_ip", account.bind.ip.as_str()), ("bind_interface", account.bind.interface.as_str()),
        ] { cli.insert(key.into(), Value::from(value)); }
        cli.insert("force".into(), Value::from(account.force));
        cli.insert("auto_auth".into(), Value::from(self.config().settings.authenticate_on_open));
        cli.insert("retries".into(), Value::from(self.config().settings.retries));
        let parent = path.parent().ok_or(StoreError::Invalid("invalid CLI path"))?;
        private_dir(parent)?;
        let bytes = serde_json::to_vec_pretty(&cli).map_err(|_| StoreError::Invalid("CLI serialization failed"))?;
        atomic_write(path, &bytes)?;
        Ok(path.clone())
    }

    fn require_account(&self, id: &str) -> Result<()> {
        if self.config().accounts.iter().any(|a| a.id == id) { Ok(()) }
        else { Err(StoreError::Invalid("account not found")) }
    }

    fn persist(&mut self, next: DiskState) -> Result<()> {
        let bytes = serde_json::to_vec(&next).map_err(|_| StoreError::Invalid("GUI serialization failed"))?;
        atomic_write(&self.root.join("store.json"), &bytes)?;
        self.state = next;
        Ok(())
    }
}

fn normalize_account(account: &mut Account) -> Result<()> {
    account.username = account.username.trim().to_owned();
    account.name = account.name.trim().to_owned();
    account.acid = account.acid.trim().to_owned();
    if account.username.is_empty() { return Err(StoreError::Invalid("username is required")); }
    if account.name.is_empty() { account.name = account.username.clone(); }
    if account.acid.is_empty() { account.acid = "1".into(); }
    if !account.acid.bytes().all(|c| c.is_ascii_digit()) {
        return Err(StoreError::Invalid("AC ID must contain digits"));
    }
    if !["portal", "selfservice"].contains(&account.logout_mode.as_str()) {
        return Err(StoreError::Invalid("unsupported logout mode"));
    }
    account.bind = account.bind.normalized();
    account.bind.validate().map_err(|_| StoreError::Invalid("invalid network binding"))?;
    Ok(())
}

fn validate_state(state: &DiskState) -> Result<()> {
    if state.version != 1 { return Err(StoreError::Invalid("unsupported GUI store version")); }
    state.config.settings.validate()?;
    let mut ids = HashSet::new();
    for account in &state.config.accounts {
        if account.id.is_empty() || !ids.insert(account.id.as_str()) {
            return Err(StoreError::Invalid("duplicate or empty account ID"));
        }
        normalize_account(&mut account.clone())?;
    }
    if state.config.active_id.as_deref().is_some_and(|id| !ids.contains(id))
        || state.credentials.keys().any(|id| !ids.contains(id.as_str()))
    { return Err(StoreError::Invalid("orphaned account reference")); }
    Ok(())
}

fn nonempty_string<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    map.get(key)?.as_str().filter(|s| !s.is_empty())
}

fn read_cli(path: &Path) -> Result<Map<String, Value>> {
    let bytes = fs::read(path)?;
    if bytes.is_empty() {
        return Err(std::io::Error::from(std::io::ErrorKind::NotFound).into());
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| StoreError::Invalid("invalid CLI configuration"))?;
    let map = value.as_object().ok_or(StoreError::Invalid("CLI config must be an object"))?;
    match map.get("version") {
        None => (),
        Some(v) if v.as_u64() == Some(0) || v.as_u64() == Some(1) => (),
        _ => return Err(StoreError::Invalid("unsupported CLI configuration version")),
    }
    Ok(map.clone())
}

// Match Go os.UserConfigDir, notably macOS Library/Application Support and
// Windows roaming AppData (not dirs::data_local_dir).
fn user_config_dir() -> Result<PathBuf> {
    dirs::config_dir().ok_or(StoreError::Invalid("user config directory is unavailable"))
}

fn reject_symlink(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(StoreError::Invalid("symbolic links are not allowed for private storage")),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn private_dir(path: &Path) -> Result<()> {
    reject_symlink(path)?;
    fs::create_dir_all(path)?;
    set_private(path, true)
}

fn read_private(path: &Path) -> Result<Vec<u8>> {
    reject_symlink(path)?;
    let mut file = File::open(path)?;
    if !file.metadata()?.is_file() { return Err(StoreError::Invalid("private storage is not a regular file")); }
    set_private(path, false)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn create_private(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    set_private(path, false)?;
    Ok(file)
}

#[cfg(unix)]
fn set_private(path: &Path, directory: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(if directory { 0o700 } else { 0o600 }))?;
    Ok(())
}

#[cfg(windows)]
fn set_private(path: &Path, directory: bool) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
    use windows_sys::Win32::Security::{SetFileSecurityW, DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION};
    let sddl = if directory {
        "D:P(A;OICI;FA;;;OW)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"
    } else {
        "D:P(A;;FA;;;OW)(A;;FA;;;SY)(A;;FA;;;BA)"
    };
    let sddl: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut descriptor = std::ptr::null_mut();
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1, &mut descriptor, std::ptr::null_mut()) == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let result = SetFileSecurityW(path.as_ptr(), DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, descriptor);
        let error = if result == 0 { Some(std::io::Error::last_os_error()) } else { None };
        LocalFree(descriptor);
        if let Some(error) = error { return Err(error.into()); }
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn set_private(_: &Path, _: bool) -> Result<()> {
    Err(StoreError::Invalid("owner-only storage is unsupported on this platform"))
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    reject_symlink(path)?;
    let parent = path.parent().ok_or(StoreError::Invalid("invalid storage path"))?;
    let temp = parent.join(format!(".{}.tmp", Uuid::new_v4()));
    let result = (|| {
        let mut file = create_private(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        replace_file(&temp, path)?;
        Ok(())
    })();
    if result.is_err() { let _ = fs::remove_file(&temp); }
    result
}

#[cfg(not(windows))]
fn replace_file(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to)?;
    Ok(())
}

#[cfg(windows)]
fn replace_file(from: &Path, to: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
    let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(temp: &tempfile::TempDir) -> Store {
        Store::open_with_cli(temp.path().join("gui"), Some(temp.path().join("cli/config.json"))).unwrap()
    }

    fn account(username: &str) -> Account {
        Account { username: username.into(), ..Account::default() }
    }

    #[test]
    fn encrypted_roundtrip_public_snapshot_and_retention() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp);
        let mut a = store.save_account(account("alice"), Some("private-secret".into())).unwrap();
        a.name = "Campus".into();
        store.save_account(a.clone(), None).unwrap();
        assert_eq!(store.password(&a.id).unwrap().as_deref(), Some("private-secret"));
        let disk = fs::read_to_string(store.root.join("store.json")).unwrap();
        assert!(!disk.contains("private-secret"));
        let public = serde_json::to_string(store.config()).unwrap();
        assert!(!public.contains("password"));
        assert!(!public.contains("ciphertext"));
        drop(store);
        let mut store = open(&temp);
        assert_eq!(store.password(&a.id).unwrap().as_deref(), Some("private-secret"));
        store.delete_account(&a.id).unwrap();
        assert!(store.config().active_id.is_none());
        assert!(store.state.credentials.is_empty());
    }

    #[test]
    fn ciphertext_is_bound_to_account_id() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp);
        let a = store.save_account(account("alice"), Some("alice-secret".into())).unwrap();
        let b = store.save_account(account("bob"), Some("bob-secret".into())).unwrap();
        let sealed = store.state.credentials[&a.id].clone();
        store.state.credentials.insert(b.id.clone(), sealed);
        assert!(matches!(store.password(&b.id), Err(StoreError::Crypto)));
    }

    #[test]
    fn import_export_preserves_unrelated_cli_keys() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp);
        let path = store.cli_path.clone().unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, r#"{"version":1,"username":"alice","password":"secret","acid":"2","force":true,"bypass":true,"all":true,"custom":{"x":3}}"#).unwrap();
        assert!(store.can_import());
        let a = store.import_cli().unwrap();
        assert_eq!(a.acid, "2");
        store.import_cli().unwrap();
        assert_eq!(store.config().accounts.len(), 1);
        store.export_cli().unwrap();
        let cli = read_cli(&path).unwrap();
        assert_eq!(cli["custom"]["x"], 3);
        assert_eq!(cli["bypass"], true);
        assert_eq!(cli["all"], true);
        assert_eq!(cli["password"], "secret");
        fs::write(&path, r#"{"version":2,"username":"alice"}"#).unwrap();
        assert!(store.export_cli().is_err());
    }

    #[test]
    fn failed_update_keeps_the_in_memory_snapshot() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp);
        let a = store.save_account(account("alice"), Some("secret".into())).unwrap();
        fs::remove_file(store.root.join("store.json")).unwrap();
        fs::create_dir(store.root.join("store.json")).unwrap();
        assert!(store.delete_account(&a.id).is_err());
        assert_eq!(store.active_account().unwrap().id, a.id);
        assert_eq!(store.password(&a.id).unwrap().as_deref(), Some("secret"));
    }

    #[test]
    fn rejects_missing_key_and_invalid_settings() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp);
        store.save_account(account("alice"), Some("secret".into())).unwrap();
        fs::remove_file(store.root.join("device.key")).unwrap();
        assert!(Store::open_with_cli(store.root.clone(), store.cli_path.clone()).is_err());
        let mut settings = Settings::default();
        settings.poll_secs = 4;
        assert!(store.save_settings(settings).is_err());
    }

    #[test]
    fn disconnect_on_low_balance_defaults_false_and_persists() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp);
        assert!(!store.config().settings.disconnect_on_low_balance);
        let mut settings = store.config().settings.clone();
        settings.low_balance = Some(10.0);
        settings.disconnect_on_low_balance = true;
        store.save_settings(settings).unwrap();
        drop(store);
        let reopened = open(&temp);
        assert!(reopened.config().settings.disconnect_on_low_balance);
        assert_eq!(reopened.config().settings.low_balance, Some(10.0));
        // Backward compatibility: older JSON lacking disconnect_on_low_balance deserializes safely.
        let legacy: Settings = serde_json::from_str(r#"{"low_balance":5.0}"#).unwrap();
        assert!(!legacy.disconnect_on_low_balance);
        assert_eq!(legacy.low_balance, Some(5.0));
    }

    #[test]
    fn import_is_one_transaction_including_settings_and_selection() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp);
        let original = store.save_account(account("alice"), Some("secret".into())).unwrap();
        let path = store.cli_path.clone().unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, r#"{"version":1,"username":"bob","password":"new-secret","auto_auth":true,"retries":4}"#).unwrap();
        let imported = store.import_cli().unwrap();
        assert_ne!(original.id, imported.id);
        assert_eq!(store.active_account().unwrap().id, imported.id);
        assert!(store.config().settings.authenticate_on_open);
        assert_eq!(store.config().settings.retries, 4);
        fs::write(&path, r#"{"version":1,"username":"charlie","password":"other-secret","retries":999}"#).unwrap();
        assert!(store.import_cli().is_err());
        assert_eq!(store.config().accounts.len(), 2);
        assert_eq!(store.active_account().unwrap().id, imported.id);
    }

    #[test]
    fn private_storage_does_not_require_a_desktop_cli_directory() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = Store::open_with_cli(temp.path().join("mobile"), None).unwrap();
        let account = store.save_account(account("alice"), Some("secret".into())).unwrap();
        assert_eq!(store.password(&account.id).unwrap().as_deref(), Some("secret"));
        assert!(!store.can_import());
        assert!(store.import_cli().is_err());
        assert!(store.export_cli().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn private_files_and_directory_modes() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp);
        store.save_account(account("alice"), Some("secret".into())).unwrap();
        assert_eq!(fs::metadata(&store.root).unwrap().permissions().mode() & 0o777, 0o700);
        for name in ["store.json", "device.key"] {
            assert_eq!(fs::metadata(store.root.join(name)).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
}
