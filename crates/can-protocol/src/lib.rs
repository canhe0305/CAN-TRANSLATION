//! Lightweight, zero-bloat peer-to-peer discovery and IPC protocol for the CAN Suite.
//!
//! Designed to be statically linked into each independent CAN desktop app
//! (`CAN PDF`, `CAN Word`, `CAN Translate`) so any two installed apps automatically
//! discover and call each other with zero external hub/runtime dependencies.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PROTOCOL_VERSION: u32 = 1;
pub const SUITE_KEYRING_SERVICE: &str = "app.can.suite";

pub const APP_ID_TRANSLATE: &str = "can-translate";
pub const APP_ID_PDF: &str = "can-pdf";
pub const APP_ID_WORD: &str = "can-word";

pub const DEFAULT_TRANSLATE_PORT: u16 = 17890;

/// Static installation descriptor written to `~/.can/apps/<id>.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppManifest {
    #[serde(default = "default_protocol")]
    pub protocol: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    /// Absolute path to the desktop executable (supports `--headless` where applicable).
    pub executable: String,
    /// Optional standalone CLI binary path.
    #[serde(default)]
    pub cli: Option<String>,
    /// Optional custom URL scheme (e.g. `can-translate`, `can-pdf`, `can-word`).
    #[serde(default)]
    pub url_scheme: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub updated_at_ms: u64,
}

/// Active local loopback runtime lease written to `~/.can/runtime/<id>.json` (0600 on Unix).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuntimeLease {
    #[serde(default = "default_protocol")]
    pub protocol: u32,
    pub id: String,
    pub pid: u32,
    #[serde(default = "default_loopback_host")]
    pub host: String,
    pub port: u16,
    pub token: String,
    #[serde(default)]
    pub ready: bool,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub started_at_ms: u64,
}

impl RuntimeLease {
    pub fn base_url(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }
}

/// Shared suite-level user preferences in `~/.can/config.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SuiteConfig {
    #[serde(default = "default_protocol")]
    pub protocol: u32,
    #[serde(default)]
    pub ui_language: Option<String>,
    #[serde(default)]
    pub default_target_lang: Option<String>,
    #[serde(default)]
    pub theme: Option<String>,
}

/// Unified JSON envelope for both CLI `--json` and local HTTP endpoints across CAN apps.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanEnvelope<T> {
    pub ok: bool,
    pub command: String,
    pub data: Option<T>,
    pub error: Option<String>,
}

impl<T> CanEnvelope<T> {
    pub fn ok(command: impl Into<String>, data: T) -> Self {
        Self {
            ok: true,
            command: command.into(),
            data: Some(data),
            error: None,
        }
    }

    pub fn err(command: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            command: command.into(),
            data: None,
            error: Some(message.into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslateApiRequest {
    pub text: String,
    #[serde(default = "default_auto")]
    pub source_language: String,
    pub target_language: String,
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default)]
    pub provider_id: Option<String>,
    #[serde(default, alias = "model")]
    pub model_id: Option<String>,
    /// `"high"` for interactive selection popups, `"normal"` for full-page/document batches.
    #[serde(default = "default_priority")]
    pub priority: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslateApiResponse {
    pub translated_text: String,
    pub detected_source_language: Option<String>,
    pub target_language: String,
    pub provider_id: String,
    pub model_id: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectApiRequest {
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectApiResponse {
    pub language: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthApiResponse {
    pub id: String,
    pub version: String,
    pub protocol: u32,
    pub ready: bool,
    pub provider: String,
    pub model: String,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilitiesApiResponse {
    pub id: String,
    pub version: String,
    pub protocol: u32,
    pub service_mode: bool,
    pub provider: String,
    pub model: String,
    pub capabilities: Vec<String>,
    pub modes: Vec<String>,
    pub streaming: bool,
    pub openai_compatible: bool,
}

fn default_protocol() -> u32 {
    PROTOCOL_VERSION
}

fn default_loopback_host() -> String {
    "127.0.0.1".to_string()
}

fn default_auto() -> String {
    "auto".to_string()
}

fn default_mode() -> String {
    "natural".to_string()
}

fn default_priority() -> String {
    "high".to_string()
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Root `~/.can` directory shared by all CAN Suite apps.
pub fn can_home_dir() -> Option<PathBuf> {
    if let Ok(override_dir) = std::env::var("CAN_SUITE_HOME") {
        if !override_dir.trim().is_empty() {
            return Some(PathBuf::from(override_dir));
        }
    }
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME").map(PathBuf::from);

    home.map(|h| h.join(".can"))
}

pub fn apps_dir() -> Option<PathBuf> {
    can_home_dir().map(|d| d.join("apps"))
}

pub fn runtime_dir() -> Option<PathBuf> {
    can_home_dir().map(|d| d.join("runtime"))
}

pub fn plugins_dir() -> Option<PathBuf> {
    can_home_dir().map(|d| d.join("plugins"))
}

pub fn config_path() -> Option<PathBuf> {
    can_home_dir().map(|d| d.join("config.json"))
}

fn atomic_write_json<T: Serialize>(path: &Path, value: &T, restricted_perms: bool) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
    }
    let body = serde_json::to_vec_pretty(value).map_err(|e| format!("serialize json failed: {e}"))?;
    let tmp_path = path.with_extension(format!("json.tmp.{}", std::process::id()));
    fs::write(&tmp_path, &body).map_err(|e| format!("write temp file failed: {e}"))?;

    #[cfg(unix)]
    if restricted_perms {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = restricted_perms;

    fs::rename(&tmp_path, path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("atomic rename failed: {e}")
    })
}

/// Register or update this app's static installation manifest in `~/.can/apps/<id>.json`.
pub fn register_app(manifest: &AppManifest) -> Result<PathBuf, String> {
    let dir = apps_dir().ok_or_else(|| "cannot resolve CAN home directory".to_string())?;
    let path = dir.join(format!("{}.json", manifest.id));
    atomic_write_json(&path, manifest, false)?;
    Ok(path)
}

/// Write this app's active runtime loopback lease to `~/.can/runtime/<id>.json` (0600 on Unix).
pub fn write_runtime_lease(lease: &RuntimeLease) -> Result<PathBuf, String> {
    let dir = runtime_dir().ok_or_else(|| "cannot resolve CAN home directory".to_string())?;
    let path = dir.join(format!("{}.json", lease.id));
    atomic_write_json(&path, lease, true)?;
    Ok(path)
}

/// Remove the runtime lease on clean shutdown if it still belongs to the current process.
pub fn remove_runtime_lease(app_id: &str) {
    let Some(dir) = runtime_dir() else { return };
    let path = dir.join(format!("{app_id}.json"));
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(lease) = serde_json::from_str::<RuntimeLease>(&raw) {
            if lease.pid != std::process::id() {
                return;
            }
        }
    }
    let _ = fs::remove_file(path);
}

/// Read an active runtime lease for `app_id`, automatically pruning obviously dead PIDs on Unix.
pub fn read_runtime_lease(app_id: &str) -> Option<RuntimeLease> {
    let path = runtime_dir()?.join(format!("{app_id}.json"));
    let raw = fs::read_to_string(&path).ok()?;
    let lease: RuntimeLease = serde_json::from_str(&raw).ok()?;
    if lease.port == 0 || lease.token.is_empty() {
        return None;
    }
    if !is_pid_alive(lease.pid) {
        let _ = fs::remove_file(&path);
        return None;
    }
    Some(lease)
}

/// Discover an installed sibling CAN app by ID:
/// 1. Reads `~/.can/apps/<id>.json` and verifies its executable still exists.
/// 2. Falls back to standard OS installation paths so an app installed but never
///    manually launched yet can still be discovered and started on demand.
pub fn discover_app(app_id: &str) -> Option<AppManifest> {
    if let Some(dir) = apps_dir() {
        let path = dir.join(format!("{app_id}.json"));
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(manifest) = serde_json::from_str::<AppManifest>(&raw) {
                if Path::new(&manifest.executable).exists() {
                    return Some(manifest);
                }
            }
        }
    }
    probe_os_installed_app(app_id)
}

/// List all discovered CAN sibling apps (`can-pdf`, `can-word`, `can-translate`).
pub fn discover_all_apps() -> Vec<AppManifest> {
    [APP_ID_TRANSLATE, APP_ID_PDF, APP_ID_WORD]
        .iter()
        .filter_map(|id| discover_app(id))
        .collect()
}

pub fn read_suite_config() -> SuiteConfig {
    config_path()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn write_suite_config(cfg: &SuiteConfig) -> Result<(), String> {
    let path = config_path().ok_or_else(|| "cannot resolve CAN home directory".to_string())?;
    atomic_write_json(&path, cfg, false)
}

/// Check whether a process with `pid` is still alive.
pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        // sig 0 performs existence check without delivering a signal.
        unsafe { kill(pid as i32, 0) == 0 }
    }
    #[cfg(not(unix))]
    {
        // On Windows, let the HTTP /v1/health probe confirm liveness without extra Win32 deps.
        let _ = pid;
        true
    }
}

fn probe_os_installed_app(app_id: &str) -> Option<AppManifest> {
    let (display_name, scheme, mac_candidates, win_candidates): (
        &str,
        &str,
        &[(&str, &str)],
        &[&str],
    ) = match app_id {
        APP_ID_TRANSLATE => (
            "CAN TRANSLATE",
            "can-translate",
            &[
                ("/Applications/CAN TRANSLATE.app/Contents/MacOS/can-translate", "can-translate"),
                ("/Applications/CAN Translate.app/Contents/MacOS/can-translate", "can-translate"),
            ],
            &["CAN TRANSLATE\\can-translate.exe", "CAN Translate\\can-translate.exe"],
        ),
        APP_ID_PDF => (
            "CAN PDF",
            "can-pdf",
            &[("/Applications/CAN PDF.app/Contents/MacOS/can-pdf", "can-pdf")],
            &["CAN PDF\\can-pdf.exe"],
        ),
        APP_ID_WORD => (
            "CAN WORD",
            "can-word",
            &[
                ("/Applications/CAN WORD.app/Contents/MacOS/can-word", "can-word"),
                ("/Applications/CAN Word.app/Contents/MacOS/can-word", "can-word"),
            ],
            &["CAN WORD\\can-word.exe", "CAN Word\\can-word.exe"],
        ),
        _ => return None,
    };

    #[cfg(target_os = "macos")]
    {
        let _ = win_candidates;
        for (exe, _) in mac_candidates {
            if Path::new(exe).exists() {
                return Some(AppManifest {
                    protocol: PROTOCOL_VERSION,
                    id: app_id.to_string(),
                    name: display_name.to_string(),
                    version: String::new(),
                    executable: (*exe).to_string(),
                    cli: None,
                    url_scheme: Some(scheme.to_string()),
                    capabilities: Vec::new(),
                    updated_at_ms: now_ms(),
                });
            }
        }
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            for (exe, _) in mac_candidates {
                let rel = exe.trim_start_matches('/');
                let user_path = home.join(rel);
                if user_path.exists() {
                    return Some(AppManifest {
                        protocol: PROTOCOL_VERSION,
                        id: app_id.to_string(),
                        name: display_name.to_string(),
                        version: String::new(),
                        executable: user_path.to_string_lossy().into_owned(),
                        cli: None,
                        url_scheme: Some(scheme.to_string()),
                        capabilities: Vec::new(),
                        updated_at_ms: now_ms(),
                    });
                }
            }
        }
    }

    #[cfg(windows)]
    {
        let _ = mac_candidates;
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            for rel in win_candidates {
                let candidate = local_app_data.join(rel);
                if candidate.exists() {
                    return Some(AppManifest {
                        protocol: PROTOCOL_VERSION,
                        id: app_id.to_string(),
                        name: display_name.to_string(),
                        version: String::new(),
                        executable: candidate.to_string_lossy().into_owned(),
                        cli: None,
                        url_scheme: Some(scheme.to_string()),
                        capabilities: Vec::new(),
                        updated_at_ms: now_ms(),
                    });
                }
            }
        }
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (display_name, scheme, mac_candidates, win_candidates);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_and_read_runtime_lease_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("can_protocol_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        std::env::set_var("CAN_SUITE_HOME", &tmp);

        let lease = RuntimeLease {
            protocol: PROTOCOL_VERSION,
            id: APP_ID_TRANSLATE.to_string(),
            pid: std::process::id(),
            host: "127.0.0.1".to_string(),
            port: DEFAULT_TRANSLATE_PORT,
            token: "test-token-123".to_string(),
            ready: true,
            capabilities: vec!["translate".to_string()],
            started_at_ms: now_ms(),
        };
        write_runtime_lease(&lease).expect("write lease");
        let loaded = read_runtime_lease(APP_ID_TRANSLATE).expect("read lease");
        assert_eq!(loaded, lease);
        assert_eq!(loaded.base_url(), "http://127.0.0.1:17890");

        remove_runtime_lease(APP_ID_TRANSLATE);
        assert!(read_runtime_lease(APP_ID_TRANSLATE).is_none());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn forward_compatible_deserialization() {
        let future_json = r#"{
            "protocol": 2,
            "id": "can-pdf",
            "name": "CAN PDF",
            "executable": "/Applications/CAN PDF.app/Contents/MacOS/can-pdf",
            "unknown_future_field": true
        }"#;
        let parsed: AppManifest = serde_json::from_str(future_json).expect("forward compatible");
        assert_eq!(parsed.id, "can-pdf");
        assert_eq!(parsed.protocol, 2);
        assert!(parsed.capabilities.is_empty());
    }
}
