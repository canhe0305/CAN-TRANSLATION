//! Lightweight, zero-bloat peer-to-peer discovery and IPC protocol for the CAN Suite.
//!
//! Designed to be statically linked into each independent CAN desktop app
//! (`CAN PDF`, `CAN Word`, `CAN Translate`) so any two installed apps automatically
//! discover and call each other with zero external hub/runtime dependencies.
//!
//! This crate is the single source of truth for `AppManifest`, `RuntimeLease`
//! and `DataPolicy`. CAN HUB's `can-contracts` re-exports them via a path
//! dependency. Keep it dependency-light (serde / serde_json only) and make
//! every new field optional.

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

/// Data egress policy a provider advertises in its runtime lease.
///
/// Shared with CAN HUB (`can-contracts` re-exports this type).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DataPolicy {
    #[default]
    NoExternalEgress,
    LocalOnly,
    ExternalAuthorized,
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
    /// Optional fields added for CAN HUB routing; omitted from JSON when unset
    /// so older readers see the same lease file as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrency: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_policy: Option<DataPolicy>,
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

/// Machine-readable error codes shared by CLI `--json`, MCP and the CAN HUB node API.
///
/// See `CAN-HUB/docs/series/CAPABILITIES.md` §3. Codes may be added, never renamed.
/// Unknown codes from newer peers deserialize as `InternalError`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    Unauthorized,
    PolicyDenied,
    ServiceOffline,
    ModelUnavailable,
    CapacityExceeded,
    DeadlineExceeded,
    InvalidRequest,
    Conflict,
    #[serde(other)]
    InternalError,
}

impl ErrorCode {
    /// Whether retrying the same request later can succeed.
    pub fn default_retryable(self) -> bool {
        matches!(
            self,
            Self::ServiceOffline | Self::CapacityExceeded | Self::DeadlineExceeded
        )
    }

    /// Process exit code for CLI tools.
    pub fn exit_code(self) -> u8 {
        match self {
            Self::InternalError => 1,
            Self::InvalidRequest => 2,
            Self::Conflict => 3,
            Self::Unauthorized | Self::PolicyDenied => 4,
            Self::ServiceOffline
            | Self::ModelUnavailable
            | Self::CapacityExceeded
            | Self::DeadlineExceeded => 5,
        }
    }
}

/// Structured error: programs branch on `code`, people read `message`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CanError {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

impl CanError {
    pub fn new(code: ErrorCode, message: impl Into<String>, retryable: bool) -> Self {
        Self {
            code,
            message: message.into(),
            retryable,
            details: None,
        }
    }

    /// Build an error using the code's default `retryable` value.
    pub fn from_code(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::new(code, message, code.default_retryable())
    }
}

/// Unified JSON envelope for both CLI `--json` and local HTTP endpoints across CAN apps.
///
/// `error` stays a plain string for existing scripts; `error_detail` carries the
/// structured form and is omitted when absent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanEnvelope<T> {
    pub ok: bool,
    pub command: String,
    pub data: Option<T>,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_detail: Option<CanError>,
}

impl<T> CanEnvelope<T> {
    pub fn ok(command: impl Into<String>, data: T) -> Self {
        Self {
            ok: true,
            command: command.into(),
            data: Some(data),
            error: None,
            error_detail: None,
        }
    }

    /// Legacy string-only error. Prefer [`CanEnvelope::fail`] in new code.
    pub fn err(command: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            command: command.into(),
            data: None,
            error: Some(message.into()),
            error_detail: None,
        }
    }

    /// Error with both the legacy string and the structured detail filled in.
    pub fn fail(command: impl Into<String>, error: CanError) -> Self {
        Self {
            ok: false,
            command: command.into(),
            data: None,
            error: Some(error.message.clone()),
            error_detail: Some(error),
        }
    }
}

/// Chrome / Dia extension ID of the official CAN TRANSLATE browser extension.
pub const CAN_TRANSLATE_EXTENSION_ID: &str = "hodhmahfbnkcfhiiacbdkpbhoodpjicd";

/// Whether a browser `Origin` may read responses from a local CAN service.
///
/// Allowed: CAN Tauri WebViews, the official browser extension, and pages served
/// from loopback. Everything else gets no CORS headers, so ordinary websites cannot
/// read local responses even if they guess the port.
pub fn is_allowed_cors_origin(origin: &str) -> bool {
    let origin = origin.trim().trim_end_matches('/');
    if matches!(
        origin,
        "tauri://localhost" | "http://tauri.localhost" | "https://tauri.localhost"
    ) {
        return true;
    }
    if let Some(id) = origin.strip_prefix("chrome-extension://") {
        return id == CAN_TRANSLATE_EXTENSION_ID;
    }
    for scheme in ["http://", "https://"] {
        if let Some(rest) = origin.strip_prefix(scheme) {
            let host = split_host_port(rest);
            return matches!(host, "localhost" | "127.0.0.1" | "::1");
        }
    }
    false
}

/// CORS response header lines (each ending in CRLF) for a request `Origin`.
/// Returns an empty string when the origin is absent or not allowed.
pub fn cors_response_headers(origin: Option<&str>) -> String {
    match origin {
        Some(o) if is_allowed_cors_origin(o) => format!(
            "Access-Control-Allow-Origin: {}\r\n\
             Vary: Origin\r\n\
             Access-Control-Allow-Headers: Authorization, Content-Type, X-API-Key\r\n\
             Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n",
            o.trim()
        ),
        _ => String::new(),
    }
}

/// DNS-rebinding guard: whether an HTTP `Host` header is acceptable for a local
/// CAN service. Allows IP literals, `localhost`, Tailscale names (`*.ts.net`) and
/// single-label MagicDNS names; rejects other domain names.
pub fn is_allowed_host_header(host: &str) -> bool {
    let host = split_host_port(host.trim()).to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".ts.net")
        || !host.contains('.')
}

/// Whether a bind address listens on every interface (`0.0.0.0` / `::`).
pub fn is_wildcard_bind(host: &str) -> bool {
    matches!(host.trim(), "0.0.0.0" | "::" | "[::]")
}

fn split_host_port(authority: &str) -> &str {
    let authority = authority.split('/').next().unwrap_or("");
    if let Some(rest) = authority.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("");
    }
    match authority.rsplit_once(':') {
        Some((h, port)) if port.chars().all(|c| c.is_ascii_digit()) && !h.contains(':') => h,
        _ => authority,
    }
}

/// Map a capability name (including legacy aliases) to its canonical ID.
///
/// See `CAN-HUB/docs/series/CAPABILITIES.md` §2. Unknown names pass through unchanged.
pub fn canonical_capability(name: &str) -> &str {
    match name {
        "translate" | "text-translate" => "translate.text",
        "translate_stream" => "translate.text_stream",
        "detect" | "language-detect" => "translate.detect_language",
        "openai_compat" => "translate.chat_completions",
        "screenshot-ocr-translate" | "screenshot_ocr" => "translate.screenshot",
        "live-audio-simultaneous-interpret" | "live_interpret" => "translate.live_audio",
        other => other,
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

impl HealthApiResponse {
    /// Payload for unauthenticated health checks: only `id`, `protocol` and `ready`.
    /// Version, provider, model and capabilities require a valid token.
    pub fn minimal(id: impl Into<String>, ready: bool) -> Self {
        Self {
            id: id.into(),
            version: String::new(),
            protocol: PROTOCOL_VERSION,
            ready,
            provider: String::new(),
            model: String::new(),
            capabilities: Vec::new(),
        }
    }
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
    fn envelope_error_detail_is_optional_and_compatible() {
        let legacy: CanEnvelope<serde_json::Value> =
            serde_json::from_str(r#"{"ok":false,"command":"merge","data":null,"error":"exists"}"#)
                .expect("parse legacy envelope");
        assert!(legacy.error_detail.is_none());
        let json = serde_json::to_value(CanEnvelope::<()>::err("merge", "exists")).unwrap();
        assert!(json.get("error_detail").is_none());

        let env =
            CanEnvelope::<()>::fail("merge", CanError::from_code(ErrorCode::Conflict, "exists"));
        let json = serde_json::to_value(&env).unwrap();
        assert_eq!(json["error"], "exists");
        assert_eq!(json["error_detail"]["code"], "CONFLICT");
        assert_eq!(json["error_detail"]["retryable"], false);
        assert_eq!(ErrorCode::Conflict.exit_code(), 3);
    }

    #[test]
    fn unknown_error_code_falls_back_to_internal() {
        let code: ErrorCode = serde_json::from_str(r#""SOMETHING_NEW""#).expect("parse");
        assert_eq!(code, ErrorCode::InternalError);
        assert!(ErrorCode::ServiceOffline.default_retryable());
    }

    /// can-protocol 被 CAN HUB 和各产品共用，只允许依赖 serde / serde_json，
    /// 避免把数据库、网络栈等带进所有引用它的项目（各项目 rusqlite 版本不同会冲突）。
    #[test]
    fn stays_dependency_light() {
        let manifest = include_str!("../Cargo.toml");
        let deps: Vec<&str> = manifest
            .split("[dependencies]")
            .nth(1)
            .unwrap_or("")
            .lines()
            .take_while(|l| !l.trim_start().starts_with('['))
            .filter_map(|l| l.split('=').next())
            .map(str::trim)
            .filter(|n| !n.is_empty() && !n.starts_with('#'))
            .collect();
        for dep in &deps {
            assert!(
                matches!(*dep, "serde" | "serde_json"),
                "can-protocol must stay dependency-light, found `{dep}`"
            );
        }
    }

    #[test]
    fn cors_allowlist() {
        assert!(is_allowed_cors_origin("tauri://localhost"));
        assert!(is_allowed_cors_origin("http://tauri.localhost"));
        assert!(is_allowed_cors_origin("http://127.0.0.1:5173"));
        assert!(is_allowed_cors_origin("http://localhost"));
        assert!(is_allowed_cors_origin(&format!("chrome-extension://{CAN_TRANSLATE_EXTENSION_ID}")));
        assert!(!is_allowed_cors_origin("chrome-extension://someotherextension"));
        assert!(!is_allowed_cors_origin("https://evil.example"));
        assert!(!is_allowed_cors_origin("http://localhost.evil.example"));
        assert!(!is_allowed_cors_origin("null"));
        assert!(cors_response_headers(Some("https://evil.example")).is_empty());
        assert!(cors_response_headers(None).is_empty());
        assert!(cors_response_headers(Some("tauri://localhost"))
            .starts_with("Access-Control-Allow-Origin: tauri://localhost\r\n"));
    }

    #[test]
    fn host_header_guard() {
        for ok in ["127.0.0.1:17890", "localhost", "[::1]:17890", "100.101.102.103:17890",
                   "win-4080.tail1234.ts.net", "win-4080"] {
            assert!(is_allowed_host_header(ok), "{ok}");
        }
        for bad in ["evil.example", "evil.example:17890", "127.0.0.1.evil.example", ""] {
            assert!(!is_allowed_host_header(bad), "{bad}");
        }
        assert!(is_wildcard_bind("0.0.0.0") && is_wildcard_bind("::") && !is_wildcard_bind("100.64.0.1"));
    }

    #[test]
    fn capability_aliases_resolve() {
        assert_eq!(canonical_capability("translate"), "translate.text");
        assert_eq!(canonical_capability("text-translate"), "translate.text");
        assert_eq!(canonical_capability("translate.text"), "translate.text");
        assert_eq!(canonical_capability("detect"), "translate.detect_language");
        assert_eq!(canonical_capability("screenshot_ocr"), "translate.screenshot");
        assert_eq!(canonical_capability("live_interpret"), "translate.live_audio");
        assert_eq!(canonical_capability("pdf.ocr"), "pdf.ocr");
    }

    #[test]
    fn legacy_lease_json_stays_compatible() {
        let legacy = r#"{"protocol":1,"id":"can-translate","pid":42,"host":"127.0.0.1",
            "port":17890,"token":"t","ready":true,"capabilities":["translate"],"started_at_ms":1}"#;
        let lease: RuntimeLease = serde_json::from_str(legacy).expect("parse legacy lease");
        assert_eq!(lease.max_concurrency, None);
        assert!(lease.models.is_empty());
        assert_eq!(lease.data_policy, None);

        let json = serde_json::to_value(&lease).expect("serialize");
        for key in ["max_concurrency", "models", "data_policy"] {
            assert!(json.get(key).is_none(), "unset {key} must not be written");
        }

        let hub = r#"{"id":"x","pid":1,"port":1,"token":"t","max_concurrency":1,
            "models":["gemma"],"data_policy":"no-external-egress"}"#;
        let lease: RuntimeLease = serde_json::from_str(hub).expect("parse hub lease");
        assert_eq!(lease.max_concurrency, Some(1));
        assert_eq!(lease.data_policy, Some(DataPolicy::NoExternalEgress));
    }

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
            max_concurrency: None,
            models: Vec::new(),
            data_policy: None,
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
