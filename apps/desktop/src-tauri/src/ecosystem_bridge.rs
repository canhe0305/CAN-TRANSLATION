use can_protocol::{
    can_home_dir, cors_response_headers, is_allowed_host_header, now_ms, register_app, write_runtime_lease, AppManifest, CanEnvelope,
    CapabilitiesApiResponse, DetectApiRequest, DetectApiResponse, HealthApiResponse, RuntimeLease,
    TranslateApiRequest, TranslateApiResponse, APP_ID_TRANSLATE, DEFAULT_TRANSLATE_PORT,
    PROTOCOL_VERSION,
};
use can_translate_core::{
    detect_language, Language, TranslationEvent, TranslationMode, TranslationProvider,
    TranslationRequest, TranslationService,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::Manager;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use uuid::Uuid;

use crate::AppState;
use can_translate_storage::CredentialStore;

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024; // 2 MiB per translation request

pub const NATIVE_HOST_NAME: &str = "app.can.translate";
pub const CAN_EXTENSION_ID: &str = "hodhmahfbnkcfhiiacbdkpbhoodpjicd";
const SETTING_LOCAL_API_ENABLED: &str = "local_api.enabled";
/// Legacy SQLite location of the local API key; migrated to the OS keychain on first read.
const SETTING_LOCAL_API_KEY: &str = "local_api.key";
/// Account name of the local API key inside the OS keychain (service `app.can.translate`).
const LOCAL_API_KEY_CRED_ID: &str = "local-api-key";
const SETTING_SERVICE_MODE_ENABLED: &str = "service_mode.enabled";
const SETTING_SERVICE_MODE_PORT: &str = "service_mode.port";
const SETTING_SERVICE_MODE_BIND: &str = "service_mode.bind_mode";

static BOUND_PORT: AtomicU16 = AtomicU16::new(0);
static SERVER_RELOAD: OnceLock<Arc<Notify>> = OnceLock::new();
/// In-memory copy of the local API key so each request does not hit the keychain.
static LOCAL_API_KEY_CACHE: OnceLock<Mutex<Option<String>>> = OnceLock::new();

fn reload_notify() -> Arc<Notify> {
    Arc::clone(SERVER_RELOAD.get_or_init(|| Arc::new(Notify::new())))
}

pub fn reload_service_listener() {
    reload_notify().notify_waiters();
}

#[derive(Debug, Clone, Serialize)]
pub struct TailscalePeer {
    pub hostname: String,
    pub os: String,
    pub dns_name: Option<String>,
    pub tailnet_ip: Option<String>,
    pub https_url: Option<String>,
    pub direct_url: Option<String>,
    pub online: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TailscaleStatus {
    pub installed: bool,
    pub running: bool,
    pub dns_name: Option<String>,
    pub tailnet_ip: Option<String>,
    pub https_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ServiceModeInfo {
    pub enabled: bool,
    pub running: bool,
    pub bind_mode: String,
    pub bind_host: String,
    pub port: u16,
    pub local_endpoint: String,
    pub direct_endpoint: Option<String>,
    pub api_key: String,
    pub tailscale: TailscaleStatus,
    pub tailscale_serve_cmd: String,
    pub active_provider: String,
    pub active_model: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LocalApiInfo {
    pub running: bool,
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub base_url: String,
    pub api_key: String,
    pub model_id: String,
    pub extension_id: String,
    pub installed_browsers: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BrowserBridgeInstallResult {
    pub installed_browsers: Vec<String>,
    pub host_binary: String,
    pub extension_id: String,
}

pub fn is_headless_launch() -> bool {
    std::env::args().any(|a| a == "--headless" || a == "--daemon")
}

fn local_api_key_cache() -> &'static Mutex<Option<String>> {
    LOCAL_API_KEY_CACHE.get_or_init(|| Mutex::new(None))
}

fn legacy_sqlite_local_api_key(state: &AppState) -> Option<String> {
    state
        .storage
        .get_setting(SETTING_LOCAL_API_KEY)
        .ok()
        .flatten()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn clear_legacy_sqlite_local_api_key(state: &AppState) {
    if legacy_sqlite_local_api_key(state).is_some() {
        let _ = state.storage.set_setting(SETTING_LOCAL_API_KEY, "");
    }
}

/// Persist the key in the OS keychain; fall back to SQLite only if the keychain is unavailable.
fn store_local_api_key(state: &AppState, key: &str) {
    if state.creds.set_api_key(LOCAL_API_KEY_CRED_ID, key).is_ok() {
        clear_legacy_sqlite_local_api_key(state);
    } else {
        let _ = state.storage.set_setting(SETTING_LOCAL_API_KEY, key);
    }
}

fn load_or_create_local_api_key(state: &AppState) -> String {
    match state.creds.get_api_key(LOCAL_API_KEY_CRED_ID) {
        Ok(Some(existing)) if !existing.trim().is_empty() => {
            clear_legacy_sqlite_local_api_key(state);
            existing.trim().to_string()
        }
        Ok(_) => {
            // Migrate a key from older versions (stored in SQLite), or create a new one.
            let key = legacy_sqlite_local_api_key(state).unwrap_or_else(generate_local_api_key);
            store_local_api_key(state, &key);
            key
        }
        Err(_) => legacy_sqlite_local_api_key(state).unwrap_or_else(|| {
            let key = generate_local_api_key();
            let _ = state.storage.set_setting(SETTING_LOCAL_API_KEY, &key);
            key
        }),
    }
}

pub fn ensure_local_api_key(state: &AppState) -> String {
    let mut cache = local_api_key_cache().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(key) = cache.as_ref() {
        return key.clone();
    }
    let key = load_or_create_local_api_key(state);
    *cache = Some(key.clone());
    key
}

pub fn regenerate_local_api_key(state: &AppState) -> String {
    let key = generate_local_api_key();
    store_local_api_key(state, &key);
    *local_api_key_cache().lock().unwrap_or_else(|e| e.into_inner()) = Some(key.clone());
    key
}

/// Bind address for "network" mode: this machine's Tailscale IP only, never `0.0.0.0`.
/// Returns `None` when Tailscale is not running, in which case the caller stays on loopback.
fn tailnet_bind_host() -> Option<String> {
    detect_tailscale_status()
        .tailnet_ip
        .filter(|ip| ip.parse::<std::net::IpAddr>().is_ok())
}

pub fn is_local_api_enabled(state: &AppState) -> bool {
    state
        .storage
        .get_setting(SETTING_LOCAL_API_ENABLED)
        .ok()
        .flatten()
        .map(|v| v != "false" && v != "0")
        .unwrap_or(true)
}

pub fn set_local_api_enabled(state: &AppState, enabled: bool) {
    let _ = state
        .storage
        .set_setting(SETTING_LOCAL_API_ENABLED, if enabled { "true" } else { "false" });
}

pub fn is_service_mode_enabled(state: &AppState) -> bool {
    state
        .storage
        .get_setting(SETTING_SERVICE_MODE_ENABLED)
        .ok()
        .flatten()
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false)
}

pub fn service_mode_port(state: &AppState) -> u16 {
    state
        .storage
        .get_setting(SETTING_SERVICE_MODE_PORT)
        .ok()
        .flatten()
        .and_then(|v| v.parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(DEFAULT_TRANSLATE_PORT)
}

pub fn service_mode_bind_mode(state: &AppState) -> String {
    state
        .storage
        .get_setting(SETTING_SERVICE_MODE_BIND)
        .ok()
        .flatten()
        .filter(|v| v == "network" || v == "loopback")
        .unwrap_or_else(|| "loopback".to_string())
}

pub fn detect_tailscale_status() -> TailscaleStatus {
    let mut candidates: Vec<&str> = vec!["tailscale"];
    #[cfg(target_os = "macos")]
    candidates.push("/Applications/Tailscale.app/Contents/MacOS/Tailscale");

    let mut output_opt = None;
    let mut installed = false;
    for bin in candidates {
        let mut cmd = std::process::Command::new(bin);
        cmd.args(["status", "--json"]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        if let Ok(out) = cmd.output() {
            installed = true;
            if out.status.success() {
                output_opt = Some(out);
                break;
            }
        }
    }
    let Some(out) = output_opt else {
        return TailscaleStatus {
            installed,
            running: false,
            dns_name: None,
            tailnet_ip: None,
            https_url: None,
        };
    };
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return TailscaleStatus {
            installed: true,
            running: false,
            dns_name: None,
            tailnet_ip: None,
            https_url: None,
        };
    };
    let backend_state = val
        .get("BackendState")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let running = backend_state == "Running";
    let dns_name = val
        .pointer("/Self/DNSName")
        .and_then(|v| v.as_str())
        .map(|s| s.trim_end_matches('.').to_string())
        .filter(|s| !s.is_empty());
    let tailnet_ip = val
        .pointer("/Self/TailscaleIPs/0")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    let https_url = dns_name.as_ref().map(|d| format!("https://{d}"));

    TailscaleStatus {
        installed: true,
        running,
        dns_name,
        tailnet_ip,
        https_url,
    }
}

pub fn get_service_mode_info(state: &AppState) -> ServiceModeInfo {
    let bound = BOUND_PORT.load(Ordering::Relaxed);
    let running = bound != 0;
    let port = if running {
        bound
    } else {
        service_mode_port(state)
    };
    let bind_mode = service_mode_bind_mode(state);
    let enabled = is_service_mode_enabled(state);
    let api_key = ensure_local_api_key(state);
    let tailscale = detect_tailscale_status();
    let bind_host = if bind_mode == "network" {
        tailscale
            .tailnet_ip
            .clone()
            .unwrap_or_else(|| "127.0.0.1".to_string())
    } else {
        "127.0.0.1".to_string()
    };
    let direct_endpoint = if bind_mode == "network" {
        tailscale
            .tailnet_ip
            .as_ref()
            .map(|ip| format!("http://{ip}:{port}"))
    } else {
        None
    };
    let active_provider = state
        .storage
        .get_setting("general.default_provider")
        .ok()
        .flatten()
        .unwrap_or_else(|| "litert".to_string());
    let active_model = state
        .storage
        .get_setting("general.default_model")
        .ok()
        .flatten()
        .unwrap_or_else(|| crate::DEFAULT_MODEL_ID.to_string());

    ServiceModeInfo {
        enabled,
        running,
        bind_mode,
        bind_host,
        port,
        local_endpoint: format!("http://127.0.0.1:{port}"),
        direct_endpoint,
        api_key,
        tailscale,
        tailscale_serve_cmd: format!("tailscale serve --bg http://127.0.0.1:{port}"),
        active_provider,
        active_model,
    }
}

pub fn list_tailscale_peers() -> Vec<TailscalePeer> {
    let mut candidates: Vec<&str> = vec!["tailscale"];
    #[cfg(target_os = "macos")]
    candidates.push("/Applications/Tailscale.app/Contents/MacOS/Tailscale");

    let mut out_bytes = None;
    for bin in candidates {
        let mut cmd = std::process::Command::new(bin);
        cmd.args(["status", "--json"]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                out_bytes = Some(out.stdout);
                break;
            }
        }
    }
    let Some(raw) = out_bytes else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    let Some(peers_obj) = val.get("Peer").and_then(|v| v.as_object()) else {
        return Vec::new();
    };

    let mut peers = Vec::new();
    for (_key, p) in peers_obj {
        let online = p.get("Online").and_then(|v| v.as_bool()).unwrap_or(false);
        let hostname = p
            .get("HostName")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if hostname.is_empty() {
            continue;
        }
        let os = p
            .get("OS")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let dns_name = p
            .get("DNSName")
            .and_then(|v| v.as_str())
            .map(|s| s.trim_end_matches('.').to_string())
            .filter(|s| !s.is_empty());
        let tailnet_ip = p
            .pointer("/TailscaleIPs/0")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty());
        let https_url = dns_name.as_ref().map(|d| format!("https://{d}"));
        let direct_url = tailnet_ip
            .as_ref()
            .map(|ip| format!("http://{ip}:{DEFAULT_TRANSLATE_PORT}"));

        peers.push(TailscalePeer {
            hostname,
            os,
            dns_name,
            tailnet_ip,
            https_url,
            direct_url,
            online,
        });
    }
    peers.sort_by(|a, b| b.online.cmp(&a.online).then_with(|| a.hostname.cmp(&b.hostname)));
    peers
}

pub fn apply_tailscale_serve(enabled: bool, port: u16) {
    let mut candidates: Vec<&str> = vec!["tailscale"];
    #[cfg(target_os = "macos")]
    candidates.push("/Applications/Tailscale.app/Contents/MacOS/Tailscale");

    let target = format!("http://127.0.0.1:{port}");
    for bin in candidates {
        let mut cmd = std::process::Command::new(bin);
        if enabled {
            cmd.args(["serve", "--bg", &target]);
        } else {
            cmd.args(["serve", "reset"]);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        if cmd.output().is_ok() {
            break;
        }
    }
}

pub fn set_service_mode_config(
    state: &AppState,
    enabled: bool,
    port: Option<u16>,
    bind_mode: Option<String>,
) -> ServiceModeInfo {
    let _ = state.storage.set_setting(
        SETTING_SERVICE_MODE_ENABLED,
        if enabled { "true" } else { "false" },
    );
    if let Some(p) = port.filter(|&p| p > 0) {
        let _ = state
            .storage
            .set_setting(SETTING_SERVICE_MODE_PORT, &p.to_string());
    }
    if let Some(bm) = bind_mode.filter(|b| b == "loopback" || b == "network") {
        let _ = state.storage.set_setting(SETTING_SERVICE_MODE_BIND, &bm);
    }
    reload_service_listener();
    let info = get_service_mode_info(state);
    if info.bind_mode == "loopback" {
        let p = info.port;
        std::thread::spawn(move || {
            apply_tailscale_serve(enabled, p);
        });
    }
    info
}

fn generate_local_api_key() -> String {
    let raw = Uuid::new_v4().simple().to_string();
    format!("can-local-{}", &raw[..24])
}

pub fn get_local_api_info(state: &AppState) -> LocalApiInfo {
    let port = BOUND_PORT.load(Ordering::Relaxed);
    let running = port != 0;
    let effective_port = if running { port } else { DEFAULT_TRANSLATE_PORT };
    let api_key = ensure_local_api_key(state);
    let enabled = is_local_api_enabled(state);
    LocalApiInfo {
        running,
        enabled,
        host: "127.0.0.1".to_string(),
        port: effective_port,
        base_url: format!("http://127.0.0.1:{effective_port}/v1"),
        api_key,
        model_id: "can-translate-local".to_string(),
        extension_id: CAN_EXTENSION_ID.to_string(),
        installed_browsers: list_installed_bridge_browsers(),
    }
}

/// Register CAN TRANSLATE in `~/.can/apps/can-translate.json` so sibling CAN apps
/// (`CAN PDF`, `CAN Word`) can discover and launch it on demand.
pub fn register_self_manifest() {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return,
    };
    let cli = resolve_cli_binary().map(|p| p.to_string_lossy().into_owned());

    let manifest = AppManifest {
        protocol: PROTOCOL_VERSION,
        id: APP_ID_TRANSLATE.to_string(),
        name: "CAN TRANSLATE".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        executable: exe.to_string_lossy().into_owned(),
        cli,
        url_scheme: Some("can-translate".to_string()),
        capabilities: vec![
            "translate".to_string(),
            "translate_stream".to_string(),
            "detect".to_string(),
            "openai_compat".to_string(),
            "screenshot_ocr".to_string(),
            "live_interpret".to_string(),
        ],
        updated_at_ms: now_ms(),
    };

    let _ = register_app(&manifest);
}

fn resolve_cli_binary() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let cli_name = if cfg!(windows) {
        "cantranslate.exe"
    } else {
        "cantranslate"
    };
    if let Some(dir) = exe.parent() {
        let sibling = dir.join(cli_name);
        if sibling.exists() {
            return Some(sibling);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let installed = PathBuf::from("/Applications/CAN TRANSLATE.app/Contents/MacOS/cantranslate");
        if installed.exists() {
            return Some(installed);
        }
    }
    None
}

fn browser_native_host_targets() -> Vec<(&'static str, PathBuf, Option<PathBuf>)> {
    #[cfg(target_os = "macos")]
    {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
            return Vec::new();
        };
        let app_sup = home.join("Library/Application Support");
        vec![
            (
                "Google Chrome",
                app_sup.join("Google/Chrome/NativeMessagingHosts"),
                Some(PathBuf::from("/Applications/Google Chrome.app")),
            ),
            (
                "Dia",
                app_sup.join("Dia/User Data/NativeMessagingHosts"),
                Some(PathBuf::from("/Applications/Dia.app")),
            ),
            (
                "Arc",
                app_sup.join("Arc/User Data/NativeMessagingHosts"),
                Some(PathBuf::from("/Applications/Arc.app")),
            ),
            (
                "Brave",
                app_sup.join("BraveSoftware/Brave-Browser/NativeMessagingHosts"),
                Some(PathBuf::from("/Applications/Brave Browser.app")),
            ),
            (
                "Microsoft Edge",
                app_sup.join("Microsoft Edge/NativeMessagingHosts"),
                Some(PathBuf::from("/Applications/Microsoft Edge.app")),
            ),
            (
                "Chromium",
                app_sup.join("Chromium/NativeMessagingHosts"),
                Some(PathBuf::from("/Applications/Chromium.app")),
            ),
        ]
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

pub fn list_installed_bridge_browsers() -> Vec<String> {
    let mut found = Vec::new();
    for (name, dir, _) in browser_native_host_targets() {
        if dir.join(format!("{NATIVE_HOST_NAME}.json")).exists() {
            found.push(name.to_string());
        }
    }
    found
}

/// Install Chromium Native Messaging Host manifests for Chrome, Dia, Arc, Brave, and Edge.
pub fn install_browser_bridge(
    extra_extension_id: Option<String>,
) -> Result<BrowserBridgeInstallResult, String> {
    let cli_path = resolve_cli_binary().ok_or_else(|| {
        "未找到 cantranslate CLI 二进制文件，请先从完整安装的 CAN TRANSLATE.app 启动。".to_string()
    })?;

    let root = can_home_dir().ok_or_else(|| "无法定位 ~/.can 目录".to_string())?;
    let bin_dir = root.join("bin");
    std::fs::create_dir_all(&bin_dir).map_err(|e| format!("创建桥接目录失败: {e}"))?;

    #[cfg(unix)]
    let wrapper_path = {
        use std::os::unix::fs::PermissionsExt;
        let path = bin_dir.join("can-translate-native-host");
        let escaped = cli_path.to_string_lossy().replace('\'', "'\\''");
        let script = format!("#!/bin/sh\nexec '{}' native-host \"$@\"\n", escaped);
        std::fs::write(&path, script).map_err(|e| format!("写入桥接脚本失败: {e}"))?;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
        path
    };

    #[cfg(windows)]
    let wrapper_path = {
        let path = bin_dir.join("can-translate-native-host.bat");
        let script = format!("@echo off\r\n\"{}\" native-host %*\r\n", cli_path.display());
        std::fs::write(&path, script).map_err(|e| format!("写入桥接脚本失败: {e}"))?;
        path
    };

    let mut origins = vec![format!("chrome-extension://{CAN_EXTENSION_ID}/")];
    if let Some(extra) = extra_extension_id {
        let cleaned = extra.trim();
        if !cleaned.is_empty() && cleaned != CAN_EXTENSION_ID {
            origins.push(format!("chrome-extension://{cleaned}/"));
        }
    }

    let manifest = serde_json::json!({
        "name": NATIVE_HOST_NAME,
        "description": "CAN TRANSLATE local offline translation engine bridge",
        "path": wrapper_path.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": origins,
    });
    let manifest_bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|e| format!("序列化清单失败: {e}"))?;

    let mut installed = Vec::new();
    for (name, target_dir, app_bundle) in browser_native_host_targets() {
        let parent_exists = target_dir.parent().map(|p| p.exists()).unwrap_or(false);
        let app_exists = app_bundle.as_ref().map(|p| p.exists()).unwrap_or(false);
        // Always write for Chrome & Dia if their app or profile exists; also any other detected Chromium browser.
        if parent_exists || app_exists {
            if std::fs::create_dir_all(&target_dir).is_ok() {
                let manifest_path = target_dir.join(format!("{NATIVE_HOST_NAME}.json"));
                if std::fs::write(&manifest_path, &manifest_bytes).is_ok() {
                    installed.push(name.to_string());
                }
            }
        }
    }

    if installed.is_empty() {
        // Fallback: ensure Google Chrome & Dia paths are created even if custom-installed.
        for (name, target_dir, _) in browser_native_host_targets().into_iter().take(2) {
            if std::fs::create_dir_all(&target_dir).is_ok() {
                let manifest_path = target_dir.join(format!("{NATIVE_HOST_NAME}.json"));
                if std::fs::write(&manifest_path, &manifest_bytes).is_ok() {
                    installed.push(name.to_string());
                }
            }
        }
    }

    Ok(BrowserBridgeInstallResult {
        installed_browsers: installed,
        host_binary: wrapper_path.to_string_lossy().into_owned(),
        extension_id: CAN_EXTENSION_ID.to_string(),
    })
}

/// Spawn the zero-bloat `127.0.0.1` loopback HTTP/SSE translation service and publish
/// `~/.can/runtime/can-translate.json`.
pub fn spawn_loopback_server(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let token = Arc::new(format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()));
        if let Some(st) = app.try_state::<AppState>() {
            let _ = ensure_local_api_key(&st);
        }

        let notify = reload_notify();
        loop {
            let (preferred_port, network_mode) = app
                .try_state::<AppState>()
                .map(|st| (service_mode_port(&st), service_mode_bind_mode(&st) == "network"))
                .unwrap_or((DEFAULT_TRANSLATE_PORT, false));

            // Loopback is always served (browser extension, native host, CAN HUB, other CAN apps).
            let listener = match bind_service_listener("127.0.0.1", preferred_port).await {
                Some(l) => l,
                None => return,
            };
            let port = match listener.local_addr() {
                Ok(addr) => addr.port(),
                Err(_) => return,
            };
            BOUND_PORT.store(port, Ordering::Relaxed);

            // "network" mode additionally listens on this machine's Tailscale IP (same port),
            // instead of 0.0.0.0, so the service is reachable over the tailnet but not the LAN.
            let tailnet_listener = if network_mode {
                match tailnet_bind_host() {
                    Some(ip) => TcpListener::bind((ip.as_str(), port)).await.ok(),
                    None => None,
                }
            } else {
                None
            };

            let lease = RuntimeLease {
                protocol: PROTOCOL_VERSION,
                id: APP_ID_TRANSLATE.to_string(),
                pid: std::process::id(),
                host: "127.0.0.1".to_string(),
                port,
                token: (*token).clone(),
                ready: true,
                capabilities: vec![
                    "translate".to_string(),
                    "translate_stream".to_string(),
                    "detect".to_string(),
                    "openai_compat".to_string(),
                    "capabilities".to_string(),
                ],
                started_at_ms: now_ms(),
                max_concurrency: None,
                models: Vec::new(),
                data_policy: None,
            };
            let _ = write_runtime_lease(&lease);

            loop {
                tokio::select! {
                    _ = notify.notified() => {
                        break;
                    }
                    accepted = listener.accept() => {
                        let Ok((stream, _peer)) = accepted else {
                            continue;
                        };
                        let app_clone = app.clone();
                        let tok_clone = Arc::clone(&token);
                        tauri::async_runtime::spawn(async move {
                            let _ = handle_connection(stream, app_clone, tok_clone).await;
                        });
                    }
                    accepted = accept_optional(tailnet_listener.as_ref()) => {
                        let Ok((stream, _peer)) = accepted else {
                            continue;
                        };
                        let app_clone = app.clone();
                        let tok_clone = Arc::clone(&token);
                        tauri::async_runtime::spawn(async move {
                            let _ = handle_connection(stream, app_clone, tok_clone).await;
                        });
                    }
                }
            }
            drop(listener);
            drop(tailnet_listener);
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        }
    });
}

/// Accept on an optional listener; never resolves when there is none.
async fn accept_optional(
    listener: Option<&TcpListener>,
) -> std::io::Result<(TcpStream, std::net::SocketAddr)> {
    match listener {
        Some(l) => l.accept().await,
        None => std::future::pending().await,
    }
}

async fn bind_service_listener(bind_host: &str, preferred_port: u16) -> Option<TcpListener> {
    if let Ok(listener) = TcpListener::bind((bind_host, preferred_port)).await {
        return Some(listener);
    }
    for port in DEFAULT_TRANSLATE_PORT..DEFAULT_TRANSLATE_PORT + 20 {
        if let Ok(listener) = TcpListener::bind((bind_host, port)).await {
            return Some(listener);
        }
    }
    TcpListener::bind((bind_host, 0)).await.ok()
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

async fn read_http_request(stream: &mut TcpStream) -> Option<ParsedHttpRequest> {
    let mut buf = Vec::with_capacity(2048);
    let mut tmp = [0u8; 2048];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return None;
        }
    }

    let head = std::str::from_utf8(&buf[..header_end]).ok()?;
    let mut lines = head.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let raw_path = parts.next()?;
    let path = raw_path.split('?').next().unwrap_or(raw_path).to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    if content_len > MAX_BODY_BYTES {
        return None;
    }

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_len {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_len);

    Some(ParsedHttpRequest {
        method,
        path,
        headers,
        body,
    })
}

async fn write_json_response<T: serde::Serialize>(
    stream: &mut TcpStream,
    cors: &str,
    status: u16,
    reason: &str,
    payload: &T,
) -> std::io::Result<()> {
    let body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         {cors}\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(&body).await?;
    stream.flush().await
}

fn extract_request_token(headers: &HashMap<String, String>) -> Option<&str> {
    if let Some(val) = headers.get("authorization") {
        let trimmed = val.trim();
        if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("bearer ") {
            return Some(trimmed[7..].trim());
        }
    }
    headers.get("x-api-key").map(|s| s.trim())
}

fn check_auth(
    headers: &HashMap<String, String>,
    runtime_token: &str,
    app: &tauri::AppHandle,
) -> bool {
    let Some(provided) = extract_request_token(headers) else {
        return false;
    };
    if provided == runtime_token {
        return true;
    }
    if let Some(st) = app.try_state::<AppState>() {
        if is_local_api_enabled(&st) || is_service_mode_enabled(&st) {
            let local_key = ensure_local_api_key(&st);
            if provided == local_key {
                return true;
            }
        }
    }
    false
}

fn language_to_bcp47(lang: &Language) -> String {
    match lang {
        Language::Auto => "auto".to_string(),
        Language::ChineseSimplified => "zh-CN".to_string(),
        Language::ChineseTraditional => "zh-TW".to_string(),
        Language::English => "en".to_string(),
        Language::Japanese => "ja".to_string(),
        Language::Korean => "ko".to_string(),
        Language::French => "fr".to_string(),
        Language::German => "de".to_string(),
        Language::Spanish => "es".to_string(),
        Language::Other(s) => s.clone(),
    }
}

#[derive(Debug, Deserialize)]
struct OpenAiChatRequest {
    #[serde(default)]
    model: Option<String>,
    messages: Vec<OpenAiMessage>,
    #[serde(default)]
    stream: bool,
}

#[derive(Debug, Deserialize)]
struct OpenAiMessage {
    role: String,
    content: serde_json::Value,
}

fn extract_message_text(content: &serde_json::Value) -> String {
    if let Some(s) = content.as_str() {
        return s.to_string();
    }
    if let Some(arr) = content.as_array() {
        let mut out = Vec::new();
        for item in arr {
            if let Some(t) = item.get("text").and_then(|v| v.as_str()) {
                out.push(t);
            }
        }
        return out.join("\n");
    }
    String::new()
}

/// Infer target language from an OpenAI-style translation prompt (e.g., Immersive Translate,
/// Bob, Raycast, or Dia custom model calls). Falls back to auto-flipping Chinese <-> English.
fn infer_target_language_from_prompt(system_prompt: &str, user_text: &str) -> Language {
    let probe = format!("{} {}", system_prompt, &user_text.chars().take(160).collect::<String>())
        .to_lowercase();

    let rules: &[(&[&str], Language)] = &[
        (
            &["traditional chinese", "繁体中文", "繁體中文", "zh-tw", "zh-hk"],
            Language::ChineseTraditional,
        ),
        (
            &[
                "simplified chinese",
                "into chinese",
                "to chinese",
                "翻译成中文",
                "译成中文",
                "翻译为中文",
                "简体中文",
                "zh-cn",
                "中文",
            ],
            Language::ChineseSimplified,
        ),
        (
            &["into english", "to english", "翻译成英文", "翻译成英语", "译成英文", "英语", "英文"],
            Language::English,
        ),
        (
            &["into japanese", "to japanese", "翻译成日语", "翻译成日文", "日本語", "日语"],
            Language::Japanese,
        ),
        (
            &["into korean", "to korean", "翻译成韩语", "翻译成韩文", "한국어", "韩语"],
            Language::Korean,
        ),
        (
            &["into french", "to french", "翻译成法语", "français", "法语"],
            Language::French,
        ),
        (
            &["into german", "to german", "翻译成德语", "deutsch", "德语"],
            Language::German,
        ),
        (
            &["into spanish", "to spanish", "翻译成西班牙语", "español", "西班牙语"],
            Language::Spanish,
        ),
    ];

    for (keywords, lang) in rules {
        if keywords.iter().any(|k| probe.contains(k)) {
            return lang.clone();
        }
    }

    let detected = detect_language(user_text, Language::English).language;
    match detected {
        Language::ChineseSimplified | Language::ChineseTraditional => Language::English,
        _ => Language::ChineseSimplified,
    }
}

async fn handle_connection(
    mut stream: TcpStream,
    app: tauri::AppHandle,
    token: Arc<String>,
) -> std::io::Result<()> {
    let Some(req) = read_http_request(&mut stream).await else {
        return Ok(());
    };

    let cors = cors_response_headers(req.headers.get("origin").map(String::as_str));

    // DNS rebinding guard: refuse requests addressed to foreign domain names.
    if let Some(host) = req.headers.get("host") {
        if !is_allowed_host_header(host) {
            let err = serde_json::json!({ "ok": false, "error": "Host not allowed" });
            return write_json_response(&mut stream, &cors, 403, "Forbidden", &err).await;
        }
    }

    if req.method.eq_ignore_ascii_case("OPTIONS") {
        let resp = format!(
            "HTTP/1.1 204 No Content\r\n\
             {cors}\
             Content-Length: 0\r\n\
             Connection: close\r\n\r\n"
        );
        stream.write_all(resp.as_bytes()).await?;
        return stream.flush().await;
    }

    let authorized = check_auth(&req.headers, &token, &app);

    if req.method == "GET" && (req.path == "/v1/health" || req.path == "/health") {
        let (provider, model, ready) = app
            .try_state::<AppState>()
            .map(|st| {
                let p = st
                    .storage
                    .get_setting("general.default_provider")
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| "litert".to_string());
                let m = st
                    .storage
                    .get_setting("general.default_model")
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| crate::DEFAULT_MODEL_ID.to_string());
                let r = st
                    .warmup_status
                    .lock()
                    .ok()
                    .map(|w| w.status == "ready" || p != "litert")
                    .unwrap_or(true);
                (p, m, r)
            })
            .unwrap_or_else(|| ("litert".to_string(), crate::DEFAULT_MODEL_ID.to_string(), false));

        // Unauthenticated callers only learn that the service is up and whether it is ready.
        if !authorized {
            let env = CanEnvelope::ok("health", HealthApiResponse::minimal(APP_ID_TRANSLATE, ready));
            return write_json_response(&mut stream, &cors, 200, "OK", &env).await;
        }
        let env = CanEnvelope::ok(
            "health",
            HealthApiResponse {
                id: APP_ID_TRANSLATE.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol: PROTOCOL_VERSION,
                ready,
                provider,
                model,
                capabilities: vec![
                    "translate".to_string(),
                    "translate_stream".to_string(),
                    "detect".to_string(),
                    "openai_compat".to_string(),
                    "capabilities".to_string(),
                ],
            },
        );
        return write_json_response(&mut stream, &cors, 200, "OK", &env).await;
    }

    if !authorized {
        let err = serde_json::json!({
            "ok": false,
            "error": {
                "message": "Missing or invalid Bearer token",
                "type": "authentication_error"
            }
        });
        return write_json_response(&mut stream, &cors, 401, "Unauthorized", &err).await;
    }

    if req.method == "GET" && req.path == "/v1/capabilities" {
        let (provider, model, service_mode) = app
            .try_state::<AppState>()
            .map(|st| {
                let p = st
                    .storage
                    .get_setting("general.default_provider")
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| "litert".to_string());
                let m = st
                    .storage
                    .get_setting("general.default_model")
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| crate::DEFAULT_MODEL_ID.to_string());
                let sm = is_service_mode_enabled(&st);
                (p, m, sm)
            })
            .unwrap_or_else(|| ("litert".to_string(), crate::DEFAULT_MODEL_ID.to_string(), false));

        let env = CanEnvelope::ok(
            "capabilities",
            CapabilitiesApiResponse {
                id: APP_ID_TRANSLATE.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol: PROTOCOL_VERSION,
                service_mode,
                provider,
                model,
                capabilities: vec![
                    "translate".to_string(),
                    "translate_stream".to_string(),
                    "detect".to_string(),
                    "openai_compat".to_string(),
                ],
                modes: vec![
                    "faithful".to_string(),
                    "natural".to_string(),
                    "academic".to_string(),
                    "technical".to_string(),
                    "literal".to_string(),
                ],
                streaming: true,
                openai_compatible: true,
            },
        );
        return write_json_response(&mut stream, &cors, 200, "OK", &env).await;
    }


    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/v1/models") => {
            let created = (now_ms() / 1000) as u64;
            let mut models = vec![serde_json::json!({
                "id": "can-translate-local",
                "object": "model",
                "created": created,
                "owned_by": "can-translate"
            })];
            if let Some(st) = app.try_state::<AppState>() {
                if let Ok(litert_models) = st.litert.list_models().await {
                    for m in litert_models {
                        if m.installed {
                            models.push(serde_json::json!({
                                "id": m.id,
                                "object": "model",
                                "created": created,
                                "owned_by": "litert"
                            }));
                        }
                    }
                }
                if let Some(ollama) = st.current_registry().get("ollama") {
                    if let Ok(ollama_models) = ollama.list_models().await {
                        for m in ollama_models {
                            models.push(serde_json::json!({
                                "id": m.id,
                                "object": "model",
                                "created": created,
                                "owned_by": "ollama"
                            }));
                        }
                    }
                }
            }
            let payload = serde_json::json!({
                "object": "list",
                "data": models
            });
            write_json_response(&mut stream, &cors, 200, "OK", &payload).await
        }
        ("POST", "/v1/chat/completions") => {
            let parsed: Result<OpenAiChatRequest, _> = serde_json::from_slice(&req.body);
            let body = match parsed {
                Ok(b) => b,
                Err(e) => {
                    let err = serde_json::json!({
                        "error": {
                            "message": format!("Invalid JSON body: {e}"),
                            "type": "invalid_request_error"
                        }
                    });
                    return write_json_response(&mut stream, &cors, 400, "Bad Request", &err).await;
                }
            };
            let Some(st) = app.try_state::<AppState>() else {
                let err = serde_json::json!({
                    "error": { "message": "App state unavailable", "type": "server_error" }
                });
                return write_json_response(&mut stream, &cors, 503, "Service Unavailable", &err).await;
            };

            let mut system_parts = Vec::new();
            let mut user_text = String::new();
            for msg in &body.messages {
                let text = extract_message_text(&msg.content);
                if text.trim().is_empty() {
                    continue;
                }
                match msg.role.as_str() {
                    "system" | "developer" => system_parts.push(text),
                    "user" => user_text = text,
                    _ => {}
                }
            }
            if user_text.trim().is_empty() {
                let err = serde_json::json!({
                    "error": { "message": "No user message content provided", "type": "invalid_request_error" }
                });
                return write_json_response(&mut stream, &cors, 400, "Bad Request", &err).await;
            }

            let system_joined = system_parts.join("\n");
            let target_lang = infer_target_language_from_prompt(&system_joined, &user_text);
            let model_label = body
                .model
                .clone()
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| "can-translate-local".to_string());
            let completion_id = format!("chatcmpl-{}", Uuid::new_v4().simple());
            let created = (now_ms() / 1000) as u64;

            let service = st.build_service();
            let tr_req = TranslationRequest {
                id: Uuid::new_v4().to_string(),
                source_text: user_text,
                source_language: Language::Auto,
                target_language: target_lang,
                mode: TranslationMode::Natural,
                context: if system_joined.trim().is_empty() {
                    None
                } else {
                    Some(system_joined)
                },
                structured_context: Default::default(),
                provider_id: None,
                model_id: None,
                stream: body.stream,
            };

            if body.stream {
                let mut tr_stream = match service.translate_stream(tr_req).await {
                    Ok(s) => s,
                    Err(err) => {
                        let payload = serde_json::json!({
                            "error": {
                                "message": format!("{} ({})", err.message, err.suggestion),
                                "type": "server_error"
                            }
                        });
                        return write_json_response(
                            &mut stream,
                            &cors,
                            500,
                            "Internal Server Error",
                            &payload,
                        )
                        .await;
                    }
                };

                let sse_head = format!(
                    "HTTP/1.1 200 OK\r\n\
                     Content-Type: text/event-stream; charset=utf-8\r\n\
                     Cache-Control: no-cache\r\n\
                     {cors}\
                     Connection: close\r\n\r\n"
                );
                stream.write_all(sse_head.as_bytes()).await?;
                stream.flush().await?;

                let mut sent_role = false;
                while let Some(ev) = tr_stream.receiver.recv().await {
                    match ev {
                        TranslationEvent::Token(tok) => {
                            let delta = if !sent_role {
                                sent_role = true;
                                serde_json::json!({ "role": "assistant", "content": tok })
                            } else {
                                serde_json::json!({ "content": tok })
                            };
                            let chunk = serde_json::json!({
                                "id": completion_id,
                                "object": "chat.completion.chunk",
                                "created": created,
                                "model": model_label,
                                "choices": [{
                                    "index": 0,
                                    "delta": delta,
                                    "finish_reason": serde_json::Value::Null
                                }]
                            });
                            let frame = format!("data: {}\n\n", chunk);
                            if stream.write_all(frame.as_bytes()).await.is_err() {
                                tr_stream.cancel();
                                break;
                            }
                            let _ = stream.flush().await;
                        }
                        TranslationEvent::Completed(_) => {
                            let stop_chunk = serde_json::json!({
                                "id": completion_id,
                                "object": "chat.completion.chunk",
                                "created": created,
                                "model": model_label,
                                "choices": [{
                                    "index": 0,
                                    "delta": {},
                                    "finish_reason": "stop"
                                }]
                            });
                            let frame = format!("data: {}\n\ndata: [DONE]\n\n", stop_chunk);
                            let _ = stream.write_all(frame.as_bytes()).await;
                            let _ = stream.flush().await;
                            break;
                        }
                        TranslationEvent::Failed(err) => {
                            let err_chunk = serde_json::json!({
                                "error": {
                                    "message": format!("{} ({})", err.message, err.suggestion),
                                    "type": "server_error"
                                }
                            });
                            let frame = format!("data: {}\n\ndata: [DONE]\n\n", err_chunk);
                            let _ = stream.write_all(frame.as_bytes()).await;
                            let _ = stream.flush().await;
                            break;
                        }
                        _ => {}
                    }
                }
                Ok(())
            } else {
                match service.translate(tr_req).await {
                    Ok(res) => {
                        let payload = serde_json::json!({
                            "id": completion_id,
                            "object": "chat.completion",
                            "created": created,
                            "model": model_label,
                            "choices": [{
                                "index": 0,
                                "message": {
                                    "role": "assistant",
                                    "content": res.translated_text
                                },
                                "finish_reason": "stop"
                            }],
                            "usage": {
                                "prompt_tokens": 0,
                                "completion_tokens": 0,
                                "total_tokens": 0
                            }
                        });
                        write_json_response(&mut stream, &cors, 200, "OK", &payload).await
                    }
                    Err(err) => {
                        let payload = serde_json::json!({
                            "error": {
                                "message": format!("{} ({})", err.message, err.suggestion),
                                "type": "server_error"
                            }
                        });
                        write_json_response(&mut stream, &cors, 500, "Internal Server Error", &payload)
                            .await
                    }
                }
            }
        }
        ("POST", "/v1/detect") => {
            let parsed: Result<DetectApiRequest, _> = serde_json::from_slice(&req.body);
            match parsed {
                Ok(body) => {
                    let outcome = detect_language(&body.text, Language::English);
                    let env = CanEnvelope::ok(
                        "detect",
                        DetectApiResponse {
                            language: language_to_bcp47(&outcome.language),
                        },
                    );
                    write_json_response(&mut stream, &cors, 200, "OK", &env).await
                }
                Err(e) => {
                    let env: CanEnvelope<()> =
                        CanEnvelope::err("detect", format!("invalid json body: {e}"));
                    write_json_response(&mut stream, &cors, 400, "Bad Request", &env).await
                }
            }
        }
        ("POST", "/v1/translate") => {
            let parsed: Result<TranslateApiRequest, _> = serde_json::from_slice(&req.body);
            let body = match parsed {
                Ok(b) => b,
                Err(e) => {
                    let env: CanEnvelope<()> =
                        CanEnvelope::err("translate", format!("invalid json body: {e}"));
                    return write_json_response(&mut stream, &cors, 400, "Bad Request", &env).await;
                }
            };
            let Some(st) = app.try_state::<AppState>() else {
                let env: CanEnvelope<()> = CanEnvelope::err("translate", "app state unavailable");
                return write_json_response(&mut stream, &cors, 503, "Service Unavailable", &env).await;
            };
            let service = st.build_service();
            let target_lang_code = body.target_language.clone();
            let resolved_model_id = body
                .model_id
                .filter(|m| !m.trim().is_empty() && m != "can-translate-local");
            let resolved_provider_id = body.provider_id.or_else(|| {
                resolved_model_id.as_deref().and_then(|m| {
                    if m.ends_with(".litertlm") {
                        Some("litert".to_string())
                    } else if m.contains(':') {
                        Some("ollama".to_string())
                    } else {
                        None
                    }
                })
            });
            let tr_req = TranslationRequest {
                id: Uuid::new_v4().to_string(),
                source_text: body.text,
                source_language: Language::from_code(&body.source_language),
                target_language: Language::from_code(&body.target_language),
                mode: TranslationMode::from_name(&body.mode).unwrap_or(TranslationMode::Natural),
                context: body.context,
                structured_context: Default::default(),
                provider_id: resolved_provider_id,
                model_id: resolved_model_id,
                stream: false,
            };
            match service.translate(tr_req).await {
                Ok(res) => {
                    let env = CanEnvelope::ok(
                        "translate",
                        TranslateApiResponse {
                            translated_text: res.translated_text,
                            detected_source_language: res
                                .detected_language
                                .as_ref()
                                .map(language_to_bcp47),
                            target_language: target_lang_code,
                            provider_id: res.provider_id,
                            model_id: res.model_id,
                            duration_ms: res.duration_ms,
                        },
                    );
                    write_json_response(&mut stream, &cors, 200, "OK", &env).await
                }
                Err(err) => {
                    let env: CanEnvelope<()> =
                        CanEnvelope::err("translate", format!("{} ({})", err.message, err.suggestion));
                    write_json_response(&mut stream, &cors, 500, "Internal Server Error", &env).await
                }
            }
        }
        ("POST", "/v1/translate/stream") => {
            let parsed: Result<TranslateApiRequest, _> = serde_json::from_slice(&req.body);
            let body = match parsed {
                Ok(b) => b,
                Err(e) => {
                    let env: CanEnvelope<()> =
                        CanEnvelope::err("translate_stream", format!("invalid json body: {e}"));
                    return write_json_response(&mut stream, &cors, 400, "Bad Request", &env).await;
                }
            };
            let Some(st) = app.try_state::<AppState>() else {
                let env: CanEnvelope<()> =
                    CanEnvelope::err("translate_stream", "app state unavailable");
                return write_json_response(&mut stream, &cors, 503, "Service Unavailable", &env).await;
            };
            let service = st.build_service();
            let target_lang_code = body.target_language.clone();
            let resolved_model_id = body
                .model_id
                .filter(|m| !m.trim().is_empty() && m != "can-translate-local");
            let resolved_provider_id = body.provider_id.or_else(|| {
                resolved_model_id.as_deref().and_then(|m| {
                    if m.ends_with(".litertlm") {
                        Some("litert".to_string())
                    } else if m.contains(':') {
                        Some("ollama".to_string())
                    } else {
                        None
                    }
                })
            });
            let tr_req = TranslationRequest {
                id: Uuid::new_v4().to_string(),
                source_text: body.text,
                source_language: Language::from_code(&body.source_language),
                target_language: Language::from_code(&body.target_language),
                mode: TranslationMode::from_name(&body.mode).unwrap_or(TranslationMode::Natural),
                context: body.context,
                structured_context: Default::default(),
                provider_id: resolved_provider_id,
                model_id: resolved_model_id,
                stream: true,
            };
            let mut tr_stream = match service.translate_stream(tr_req).await {
                Ok(s) => s,
                Err(err) => {
                    let env: CanEnvelope<()> = CanEnvelope::err(
                        "translate_stream",
                        format!("{} ({})", err.message, err.suggestion),
                    );
                    return write_json_response(&mut stream, &cors, 500, "Internal Server Error", &env)
                        .await;
                }
            };

            let sse_head = format!(
                "HTTP/1.1 200 OK\r\n\
                 Content-Type: text/event-stream; charset=utf-8\r\n\
                 Cache-Control: no-cache\r\n\
                 {cors}\
                 Connection: close\r\n\r\n"
            );
            stream.write_all(sse_head.as_bytes()).await?;
            stream.flush().await?;

            while let Some(ev) = tr_stream.receiver.recv().await {
                let frame = match ev {
                    TranslationEvent::Token(tok) => {
                        let data = serde_json::json!({ "token": tok }).to_string();
                        format!("event: token\ndata: {data}\n\n")
                    }
                    TranslationEvent::Completed(res) => {
                        let data = serde_json::to_string(&TranslateApiResponse {
                            translated_text: res.translated_text,
                            detected_source_language: res
                                .detected_language
                                .as_ref()
                                .map(language_to_bcp47),
                            target_language: target_lang_code.clone(),
                            provider_id: res.provider_id,
                            model_id: res.model_id,
                            duration_ms: res.duration_ms,
                        })
                        .unwrap_or_else(|_| "{}".to_string());
                        format!("event: done\ndata: {data}\n\n")
                    }
                    TranslationEvent::Failed(err) => {
                        let data = serde_json::json!({
                            "error": format!("{} ({})", err.message, err.suggestion)
                        })
                        .to_string();
                        format!("event: error\ndata: {data}\n\n")
                    }
                    _ => continue,
                };
                if stream.write_all(frame.as_bytes()).await.is_err() {
                    tr_stream.cancel();
                    break;
                }
                let _ = stream.flush().await;
            }
            Ok(())
        }
        _ => {
            let env: CanEnvelope<()> = CanEnvelope::err("not_found", "unknown endpoint");
            write_json_response(&mut stream, &cors, 404, "Not Found", &env).await
        }
    }
}
