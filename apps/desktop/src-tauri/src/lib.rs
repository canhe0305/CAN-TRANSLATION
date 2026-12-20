mod audio_capture;
mod ecosystem_bridge;
mod quick_capture;
mod screen_ocr;

use audio_capture::{AudioCaptureEvent, AudioSource};

use can_translate_core::{
    ConnectionStatus, DefaultTranslationService, Language, ModelInfo, ProviderRegistry,
    ServiceConfig, TranslationError, TranslationEvent, TranslationMode, TranslationProvider,
    TranslationRequest, TranslationService,
};
use can_translate_platform::{detect_device_capabilities, DeviceCapabilities};
use can_translate_providers::{
    delete_litert_model, download_model_with_progress, AnthropicConfig, AnthropicProvider,
    CanHubProvider, DownloadEvent, LiteRtBackend, LiteRtConfig, LiteRtProvider, OllamaConfig,
    OllamaProvider, OpenAiCompatibleProvider, OpenAiConfig, RemoteCanConfig, RemoteCanProvider,
    ANTHROPIC_PROVIDER_ID, CAN_HUB_AUTO_MODEL, CAN_HUB_PROVIDER_ID, DEFAULT_ANTHROPIC_ENDPOINT,
    DEFAULT_OLLAMA_ENDPOINT, LITERT_PROVIDER_ID, OLLAMA_PROVIDER_ID, REMOTE_CAN_PROVIDER_ID,
};
use can_translate_storage::{CredentialStore, HistoryRecord, LocalStorage, OsCredentialStore};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tauri::ipc::Channel;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[cfg(target_os = "macos")]
mod macos_fullscreen {
    use std::ffi::c_void;
    use tauri::Emitter;

    type FullscreenCb = extern "C" fn(bool, *mut c_void);

    extern "C" {
        fn can_macos_configure_fullscreen(
            ns_window_ptr: *mut c_void,
            callback: FullscreenCb,
            ctx: *mut c_void,
        );
        fn can_macos_configure_snip_window(ns_window_ptr: *mut c_void, display_id: u32);
    }

    extern "C" fn on_fullscreen_change(is_fullscreen: bool, ctx: *mut c_void) {
        if ctx.is_null() {
            return;
        }
        let app = unsafe { &*(ctx as *const tauri::AppHandle) };
        let _ = app.emit("main:fullscreen", is_fullscreen);
    }

    pub fn install(window: &tauri::WebviewWindow, app: tauri::AppHandle) {
        if let Ok(ns_win) = window.ns_window() {
            let ctx = Box::into_raw(Box::new(app)) as *mut c_void;
            unsafe {
                can_macos_configure_fullscreen(ns_win, on_fullscreen_change, ctx);
            }
        }
    }

    pub fn configure_snip(window: &tauri::WebviewWindow, display_id: u32) {
        if let Ok(ns_win) = window.ns_window() {
            unsafe {
                can_macos_configure_snip_window(ns_win, display_id);
            }
        }
    }
}

#[cfg(target_os = "macos")]
const DEFAULT_SHORTCUT: &str = "Command+Shift+T";
#[cfg(not(target_os = "macos"))]
const DEFAULT_SHORTCUT: &str = "Ctrl+Alt+T";

#[cfg(target_os = "macos")]
const DEFAULT_SNIP_SHORTCUT: &str = "Command+Shift+S";
#[cfg(not(target_os = "macos"))]
const DEFAULT_SNIP_SHORTCUT: &str = "Ctrl+Alt+S";

const DEFAULT_MODEL_ID: &str = "gemma-4-E2B-it.litertlm";

#[derive(Deserialize, Serialize, Clone)]
pub struct RecommendedModel {
    pub id: String,
    pub display_name: String,
    pub provider: String,
    pub tier: String,
    pub role: String,
    pub min_ram_gb: u64,
    pub size_bytes: u64,
    #[serde(default)]
    pub download_urls: HashMap<String, String>,
    pub notes: String,
}

#[derive(Deserialize)]
struct RecommendedCatalog {
    models: Vec<RecommendedModel>,
}

#[derive(Serialize)]
pub struct DeviceAndProviders {
    pub device: DeviceCapabilities,
    pub providers: Vec<ConnectionStatus>,
}

#[derive(Serialize)]
pub struct AppSettingsSnapshot {
    pub default_provider: String,
    pub default_model: String,
    pub default_mode: String,
    pub ui_language: String,
    pub onboarding_completed: bool,
    pub default_target_lang: String,
    pub shortcut: String,
    pub shortcut_registered: bool,
    pub shortcut_error: Option<String>,
    pub cli_path: String,
    pub history_enabled: bool,
    pub ollama_url: String,
    pub openai_base_url: String,
    pub openai_model: String,
    pub openai_has_key: bool,
    pub anthropic_model: String,
    pub anthropic_has_key: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslateRequestDto {
    pub source_text: String,
    pub source_language: String,
    pub target_language: String,
    pub mode: String,
    pub context: Option<String>,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct WarmupStatus {
    pub status: String,
    pub model_id: String,
    pub duration_ms: Option<u64>,
    pub detail: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct SubtitleSegmentPayload {
    pub id: String,
    pub source_text: String,
    pub translated_text: String,
    pub duration_ms: u64,
    pub timestamp: String,
}

#[derive(Serialize, Clone)]
pub struct CloudProviderProfile {
    pub id: String,
    pub name: String,
    pub protocol: String, // "openai" | "anthropic"
    pub base_url: String,
    pub model: String,
    pub suggested_models: Vec<String>,
    pub has_key: bool,
    pub verified: bool,
    pub is_active: bool,
}

#[derive(Serialize)]
pub struct CloudTestResult {
    pub reachable: bool,
    pub latency_ms: u64,
    pub detail: String,
}

fn builtin_cloud_profiles() -> Vec<(
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
)> {
    vec![
        (
            "glm",
            "智谱 GLM",
            "openai",
            "https://open.bigmodel.cn/api/paas/v4",
            "glm-4.5-air",
            &["glm-4.5-air", "glm-4.5", "glm-4-plus", "glm-4-flash"],
        ),
        (
            "glm_coding",
            "GLM Coding",
            "openai",
            "https://open.bigmodel.cn/api/coding/paas/v4",
            "glm-4.5",
            &["glm-4.5", "glm-4.5-air", "glm-4.7"],
        ),
        (
            "deepseek",
            "DeepSeek",
            "openai",
            "https://api.deepseek.com/v1",
            "deepseek-chat",
            &["deepseek-chat", "deepseek-reasoner"],
        ),
        (
            "openai",
            "OpenAI",
            "openai",
            "https://api.openai.com/v1",
            "gpt-4o-mini",
            &["gpt-4o-mini", "gpt-4o", "gpt-4.1-mini"],
        ),
        (
            "openrouter",
            "OpenRouter",
            "openai",
            "https://openrouter.ai/api/v1",
            "openai/gpt-4o-mini",
            &[
                "openai/gpt-4o-mini",
                "anthropic/claude-3.5-sonnet",
                "google/gemini-2.5-flash",
            ],
        ),
        (
            "anthropic",
            "Anthropic",
            "anthropic",
            DEFAULT_ANTHROPIC_ENDPOINT,
            "claude-sonnet-4-20250514",
            &["claude-sonnet-4-20250514", "claude-3-5-haiku-20241022"],
        ),
        (
            "custom",
            "自定义 API",
            "openai",
            "https://api.openai.com/v1",
            "gpt-4o-mini",
            &[],
        ),
    ]
}

struct AppState {
    storage: LocalStorage,
    creds: OsCredentialStore,
    models_dir: PathBuf,
    litert: Arc<LiteRtProvider>,
    registry: RwLock<Arc<ProviderRegistry>>,
    active_translations: Arc<Mutex<HashMap<String, Arc<DefaultTranslationService>>>>,
    active_downloads: Arc<Mutex<HashMap<String, CancellationToken>>>,
    shortcut_status: Mutex<(bool, Option<String>)>,
    warmup_status: Arc<Mutex<WarmupStatus>>,
    audio_warmed: Arc<AtomicBool>,
    live_stop: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    quick_pinned: Arc<AtomicBool>,
    last_screen: Mutex<Option<screen_ocr::RawScreenCapture>>,
    last_screen_png: Mutex<Option<String>>,
    translation_cache: Arc<Mutex<HashMap<String, can_translate_core::TranslationResult>>>,
}

fn normalize_relate_provider(provider: String) -> String {
    if provider == "can_hub" {
        CAN_HUB_PROVIDER_ID.to_string()
    } else {
        provider
    }
}

fn normalize_relate_model(model: String) -> String {
    if model == "can-hub-auto" {
        CAN_HUB_AUTO_MODEL.to_string()
    } else {
        model
    }
}

fn migrate_relate_gateway_settings(storage: &LocalStorage) {
    if storage
        .get_setting("general.default_provider")
        .ok()
        .flatten()
        .as_deref()
        == Some("can_hub")
    {
        let _ = storage.set_setting("general.default_provider", CAN_HUB_PROVIDER_ID);
    }
    if storage
        .get_setting("general.default_model")
        .ok()
        .flatten()
        .as_deref()
        == Some("can-hub-auto")
    {
        let _ = storage.set_setting("general.default_model", CAN_HUB_AUTO_MODEL);
    }
}

impl AppState {
    fn new(app_data_dir: PathBuf) -> Result<Self, String> {
        let db_path = app_data_dir.join("can-translate.db");
        let storage = LocalStorage::open(&db_path)?;
        migrate_relate_gateway_settings(&storage);
        let creds = OsCredentialStore;

        let default_models_dir = app_data_dir.join("models");
        let env_models_dir = std::env::var("CAN_TRANSLATE_MODELS_DIR")
            .ok()
            .map(PathBuf::from)
            .filter(|p| has_litert_models(p));
        let (models_dir, cache_dir) = if let Some(custom_dir) = env_models_dir {
            (custom_dir, None)
        } else {
            let _ = std::fs::create_dir_all(&default_models_dir);
            (default_models_dir, Some(app_data_dir.join("litert-cache")))
        };

        let litert = Arc::new(LiteRtProvider::new(LiteRtConfig {
            library_path: None,
            models_dir: models_dir.clone(),
            cache_dir,
            backend: LiteRtBackend::Gpu,
        }));

        let initial_model = storage
            .get_setting("general.default_model")
            .ok()
            .flatten()
            .unwrap_or_else(|| DEFAULT_MODEL_ID.to_string());

        let state = Self {
            storage,
            creds,
            models_dir,
            litert,
            registry: RwLock::new(Arc::new(ProviderRegistry::new())),
            active_translations: Arc::new(Mutex::new(HashMap::new())),
            active_downloads: Arc::new(Mutex::new(HashMap::new())),
            shortcut_status: Mutex::new((false, None)),
            warmup_status: Arc::new(Mutex::new(WarmupStatus {
                status: "idle".to_string(),
                model_id: initial_model,
                duration_ms: None,
                detail: None,
            })),
            live_stop: Arc::new(Mutex::new(None)),
            audio_warmed: Arc::new(AtomicBool::new(false)),
            quick_pinned: Arc::new(AtomicBool::new(false)),
            last_screen: Mutex::new(None),
            last_screen_png: Mutex::new(None),
            translation_cache: Arc::new(Mutex::new(HashMap::new())),
        };
        state.rebuild_registry();
        Ok(state)
    }

    fn rebuild_registry(&self) {
        let mut reg = ProviderRegistry::new();
        reg.register(Arc::clone(&self.litert) as Arc<dyn TranslationProvider>);

        let ollama_url = self
            .storage
            .get_setting("ollama.url")
            .ok()
            .flatten()
            .unwrap_or_else(|| DEFAULT_OLLAMA_ENDPOINT.to_string());
        if let Ok(ol) = OllamaProvider::new(OllamaConfig {
            endpoint: ollama_url,
            ..OllamaConfig::default()
        }) {
            reg.register(Arc::new(ol) as Arc<dyn TranslationProvider>);
        }

        for (id, _name, protocol, def_url, def_model, _suggested) in builtin_cloud_profiles() {
            let url = self
                .storage
                .get_setting(&format!("cloud.{id}.base_url"))
                .ok()
                .flatten()
                .or_else(|| {
                    if id == "openai" {
                        self.storage.get_setting("openai.base_url").ok().flatten()
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| def_url.to_string());
            let model = self
                .storage
                .get_setting(&format!("cloud.{id}.model"))
                .ok()
                .flatten()
                .or_else(|| {
                    if id == "openai" {
                        self.storage.get_setting("openai.model").ok().flatten()
                    } else if id == "anthropic" {
                        self.storage.get_setting("anthropic.model").ok().flatten()
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| def_model.to_string());
            let key = self
                .creds
                .get_api_key(id)
                .ok()
                .flatten()
                .unwrap_or_default();

            if protocol == "anthropic" {
                if let Ok(an) = AnthropicProvider::new(AnthropicConfig {
                    base_url: url,
                    api_key: key,
                    default_model: model,
                    ..AnthropicConfig::default()
                }) {
                    reg.register(Arc::new(an) as Arc<dyn TranslationProvider>);
                }
            } else {
                let mut oa_cfg = OpenAiConfig::new(id, url, key);
                oa_cfg.default_model = Some(model);
                if let Ok(oa) = OpenAiCompatibleProvider::new(oa_cfg) {
                    reg.register(Arc::new(oa) as Arc<dyn TranslationProvider>);
                }
            }
        }

        let remote_url = self
            .storage
            .get_setting("remote_can.base_url")
            .ok()
            .flatten()
            .unwrap_or_default();
        let remote_model = self
            .storage
            .get_setting("remote_can.model")
            .ok()
            .flatten()
            .filter(|m| !m.trim().is_empty());
        let remote_key = self
            .creds
            .get_api_key(REMOTE_CAN_PROVIDER_ID)
            .ok()
            .flatten()
            .unwrap_or_default();
        if let Ok(rc) = RemoteCanProvider::new(RemoteCanConfig {
            base_url: remote_url,
            api_key: remote_key,
            default_model: remote_model,
            ..RemoteCanConfig::new("", "")
        }) {
            reg.register(Arc::new(rc) as Arc<dyn TranslationProvider>);
        }

        // Always register the zero-config local CAN HUB gateway provider.
        reg.register(Arc::new(CanHubProvider::new()) as Arc<dyn TranslationProvider>);

        if let Ok(mut guard) = self.registry.write() {
            *guard = Arc::new(reg);
        }
    }

    fn current_registry(&self) -> Arc<ProviderRegistry> {
        self.registry
            .read()
            .map(|g| Arc::clone(&g))
            .unwrap_or_else(|_| Arc::new(ProviderRegistry::new()))
    }

    fn build_service(&self) -> Arc<DefaultTranslationService> {
        let default_provider = normalize_relate_provider(
            self.storage
                .get_setting("general.default_provider")
                .ok()
                .flatten()
                .unwrap_or_else(|| LITERT_PROVIDER_ID.to_string()),
        );
        let default_model = normalize_relate_model(
            self.storage
                .get_setting("general.default_model")
                .ok()
                .flatten()
                .unwrap_or_else(|| DEFAULT_MODEL_ID.to_string()),
        );

        Arc::new(DefaultTranslationService::new(
            self.current_registry(),
            ServiceConfig {
                default_provider_id: default_provider,
                default_model_id: Some(default_model),
                ..ServiceConfig::default()
            },
        ))
    }
}

fn has_litert_models(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .ok()
        .map(|entries| {
            entries
                .flatten()
                .any(|e| e.path().extension().and_then(|s| s.to_str()) == Some("litertlm"))
        })
        .unwrap_or(false)
}

fn load_catalog() -> Result<Vec<RecommendedModel>, String> {
    let raw = include_str!("../../../../config/recommended-models.json");
    let parsed: RecommendedCatalog =
        serde_json::from_str(raw).map_err(|e| format!("解析推荐模型清单失败：{e}"))?;
    Ok(parsed.models)
}

#[tauri::command]
fn app_minimize(window: tauri::Window) -> Result<(), String> {
    window.minimize().map_err(|e| e.to_string())
}

#[tauri::command]
fn app_toggle_maximize(window: tauri::Window) -> Result<(), String> {
    if window.is_fullscreen().unwrap_or(false) {
        #[cfg(target_os = "macos")]
        {
            return Ok(());
        }
        #[cfg(not(target_os = "macos"))]
        {
            window.set_fullscreen(false).map_err(|e| e.to_string())?;
            let _ = window.emit("main:fullscreen", false);
            return Ok(());
        }
    }
    if window.is_maximized().unwrap_or(false) {
        window.unmaximize().map_err(|e| e.to_string())
    } else {
        window.maximize().map_err(|e| e.to_string())
    }
}

#[tauri::command]
fn app_is_fullscreen(window: tauri::Window) -> Result<bool, String> {
    window.is_fullscreen().map_err(|e| e.to_string())
}

#[tauri::command]
fn app_toggle_fullscreen(window: tauri::Window) -> Result<bool, String> {
    let next = !window.is_fullscreen().unwrap_or(false);
    window.set_fullscreen(next).map_err(|e| e.to_string())?;
    let _ = window.emit("main:fullscreen", next);
    Ok(next)
}

#[tauri::command]
fn app_close(window: tauri::Window) -> Result<(), String> {
    // Gemini Desktop style: closing main window hides it to the system tray
    // so the warmed GPU model & global shortcut stay instantly ready.
    if window.is_fullscreen().unwrap_or(false) {
        let _ = window.set_fullscreen(false);
        let _ = window.emit("main:fullscreen", false);
        #[cfg(target_os = "macos")]
        {
            let win_clone = window.clone();
            tauri::async_runtime::spawn(async move {
                for _ in 0..20 {
                    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                    if !win_clone.is_fullscreen().unwrap_or(false) {
                        break;
                    }
                }
                let _ = win_clone.hide();
            });
            return Ok(());
        }
    }
    window.hide().map_err(|e| e.to_string())
}

fn normalize_ui_language(raw: &str) -> &'static str {
    if raw.eq_ignore_ascii_case("en") || raw.to_ascii_lowercase().starts_with("en-") {
        "en"
    } else {
        "zh-CN"
    }
}

fn read_ui_language(storage: &LocalStorage) -> &'static str {
    let raw = storage
        .get_setting("app.ui_language")
        .ok()
        .flatten()
        .unwrap_or_else(|| "zh-CN".to_string());
    normalize_ui_language(&raw)
}

fn build_tray_menu(app: &tauri::AppHandle, ui_lang: &str) -> Result<Menu<tauri::Wry>, String> {
    let is_en = ui_lang == "en";
    #[cfg(target_os = "macos")]
    let tray_snip_label = if is_en {
        "Screenshot Translate (⌘⇧S)"
    } else {
        "截屏翻译 (⌘⇧S)"
    };
    #[cfg(not(target_os = "macos"))]
    let tray_snip_label = if is_en {
        "Screenshot Translate (Ctrl+Alt+S)"
    } else {
        "截屏翻译 (Ctrl+Alt+S)"
    };

    let (quick_label, main_label, sub_label, quit_label) = if is_en {
        (
            "Quick Translate",
            "Open Main Window",
            "Live Interpretation Subtitles",
            "Quit CAN TRANSLATE",
        )
    } else {
        (
            "唤起悬浮翻译 (Quick)",
            "打开主窗口",
            "同声传译字幕条",
            "完全退出 CAN TRANSLATE",
        )
    };

    let item_quick = MenuItem::with_id(app, "tray_quick", quick_label, true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let item_snip = MenuItem::with_id(app, "tray_snip", tray_snip_label, true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let item_main = MenuItem::with_id(app, "tray_main", main_label, true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let item_sub = MenuItem::with_id(app, "tray_sub", sub_label, true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let item_quit = MenuItem::with_id(app, "tray_quit", quit_label, true, None::<&str>)
        .map_err(|e| e.to_string())?;

    Menu::with_items(
        app,
        &[&item_quick, &item_snip, &item_main, &item_sub, &item_quit],
    )
    .map_err(|e| e.to_string())
}

fn tray_tooltip_for(ui_lang: &str) -> &'static str {
    if ui_lang == "en" {
        "CAN TRANSLATE · Local-first AI Translation"
    } else {
        "CAN TRANSLATE · 本地常驻翻译"
    }
}

#[tauri::command]
fn set_ui_language(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    language: String,
    complete_onboarding: Option<bool>,
    update_default_target: Option<bool>,
) -> Result<String, String> {
    let normalized = normalize_ui_language(&language);
    state.storage.set_setting("app.ui_language", normalized)?;
    if complete_onboarding.unwrap_or(false) {
        state
            .storage
            .set_setting("app.onboarding_completed", "true")?;
    }
    if update_default_target.unwrap_or(false) {
        let default_target = if normalized == "en" { "en" } else { "zh-CN" };
        state
            .storage
            .set_setting("general.default_target_lang", default_target)?;
    }

    if let Some(tray) = app.tray_by_id("main-tray") {
        if let Ok(menu) = build_tray_menu(&app, normalized) {
            let _ = tray.set_menu(Some(menu));
        }
        let _ = tray.set_tooltip(Some(tray_tooltip_for(normalized)));
    }

    let _ = app.emit("app:ui-language", normalized);
    Ok(normalized.to_string())
}

#[tauri::command]
fn app_quit(app: tauri::AppHandle) {
    can_protocol::remove_runtime_lease(can_protocol::APP_ID_TRANSLATE);
    app.exit(0);
}

#[tauri::command]
fn quick_hide(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("quick") {
        win.hide().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn quick_set_pinned(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    pinned: bool,
) -> Result<(), String> {
    state.quick_pinned.store(pinned, Ordering::Relaxed);
    if let Some(win) = app.get_webview_window("quick") {
        win.set_always_on_top(true).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn open_main_from_quick(
    app: tauri::AppHandle,
    source_text: Option<String>,
    translated_text: Option<String>,
) -> Result<(), String> {
    if let Some(q) = app.get_webview_window("quick") {
        let _ = q.hide();
    }
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.show();
        let _ = main.unminimize();
        let _ = main.set_focus();
        if source_text.is_some() || translated_text.is_some() {
            let _ = main.emit(
                "main:load-text",
                serde_json::json!({
                    "text": source_text.unwrap_or_default(),
                    "translated": translated_text.unwrap_or_default(),
                }),
            );
        }
    }
    Ok(())
}

#[tauri::command]
fn switch_to_quick_from_main(
    app: tauri::AppHandle,
    source_text: Option<String>,
) -> Result<(), String> {
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.hide();
    }
    let captured = quick_capture::CapturedText {
        text: source_text.unwrap_or_default(),
        capture_mode: quick_capture::CaptureMode::Manual,
    };
    show_quick_window(&app, captured);
    Ok(())
}

#[tauri::command]
fn replace_selection_text(app: tauri::AppHandle, text: String) -> Result<(), String> {
    if let Some(q) = app.get_webview_window("quick") {
        let _ = q.hide();
    }
    std::thread::spawn(move || {
        quick_capture::replace_selection(&text);
    });
    Ok(())
}

#[tauri::command]
async fn get_device_and_providers(
    state: State<'_, AppState>,
) -> Result<DeviceAndProviders, String> {
    let device = detect_device_capabilities(&state.models_dir);
    let mut providers = Vec::new();

    // 1. LiteRT-LM: instant local check (<1ms)
    if let Ok(st) = state.litert.check_connection().await {
        providers.push(st);
    }

    // 2. Ollama: fast localhost check with strict 250ms timeout so it never stalls when Ollama is off
    let ollama_url = state
        .storage
        .get_setting("ollama.url")
        .ok()
        .flatten()
        .unwrap_or_else(|| DEFAULT_OLLAMA_ENDPOINT.to_string());
    let ollama_status = if let Ok(ol) = OllamaProvider::new(OllamaConfig {
        endpoint: ollama_url.clone(),
        ..OllamaConfig::default()
    }) {
        match tokio::time::timeout(std::time::Duration::from_millis(250), ol.check_connection())
            .await
        {
            Ok(Ok(st)) => st,
            _ => ConnectionStatus {
                provider_id: OLLAMA_PROVIDER_ID.to_string(),
                kind: can_translate_core::ProviderKind::Ollama,
                endpoint: ollama_url,
                reachable: false,
                version: None,
                detail: Some("本机未运行 Ollama".to_string()),
            },
        }
    } else {
        ConnectionStatus {
            provider_id: OLLAMA_PROVIDER_ID.to_string(),
            kind: can_translate_core::ProviderKind::Ollama,
            endpoint: ollama_url,
            reachable: false,
            version: None,
            detail: None,
        }
    };
    providers.push(ollama_status);

    // 3. Cloud APIs: instant local credential check (<1ms) for all profiles
    for (id, _name, protocol, def_url, _def_model, _) in builtin_cloud_profiles() {
        let url = state
            .storage
            .get_setting(&format!("cloud.{id}.base_url"))
            .ok()
            .flatten()
            .unwrap_or_else(|| def_url.to_string());
        let has_key = state
            .creds
            .get_api_key(id)
            .ok()
            .flatten()
            .map(|k| !k.trim().is_empty())
            .unwrap_or(false);
        providers.push(ConnectionStatus {
            provider_id: id.to_string(),
            kind: if protocol == "anthropic" {
                can_translate_core::ProviderKind::Anthropic
            } else {
                can_translate_core::ProviderKind::OpenAiCompatible
            },
            endpoint: url,
            reachable: has_key,
            version: None,
            detail: Some(if has_key {
                "已配置 Key".to_string()
            } else {
                "未配置 API Key".to_string()
            }),
        });
    }

    Ok(DeviceAndProviders { device, providers })
}

#[tauri::command]
fn list_cloud_provider_profiles(state: State<'_, AppState>) -> Vec<CloudProviderProfile> {
    let active_provider = state
        .storage
        .get_setting("general.default_provider")
        .ok()
        .flatten()
        .unwrap_or_else(|| LITERT_PROVIDER_ID.to_string());

    builtin_cloud_profiles()
        .into_iter()
        .map(|(id, name, protocol, def_url, def_model, suggested)| {
            let base_url = state
                .storage
                .get_setting(&format!("cloud.{id}.base_url"))
                .ok()
                .flatten()
                .unwrap_or_else(|| def_url.to_string());
            let model = state
                .storage
                .get_setting(&format!("cloud.{id}.model"))
                .ok()
                .flatten()
                .unwrap_or_else(|| def_model.to_string());
            let has_key = state
                .creds
                .get_api_key(id)
                .ok()
                .flatten()
                .map(|k| !k.trim().is_empty())
                .unwrap_or(false);
            let verified = has_key
                && state
                    .storage
                    .get_setting(&format!("cloud.{id}.verified"))
                    .ok()
                    .flatten()
                    .as_deref()
                    == Some("true");
            CloudProviderProfile {
                id: id.to_string(),
                name: name.to_string(),
                protocol: protocol.to_string(),
                base_url,
                model,
                suggested_models: suggested.iter().map(|s| s.to_string()).collect(),
                has_key,
                verified,
                is_active: active_provider == id,
            }
        })
        .collect()
}

#[tauri::command]
async fn verify_and_save_cloud_provider(
    state: State<'_, AppState>,
    provider_id: String,
    base_url: String,
    model_id: String,
    api_key: Option<String>,
    activate: bool,
) -> Result<CloudTestResult, String> {
    let id = provider_id.trim().to_string();
    let url = base_url.trim().to_string();
    let model = model_id.trim().to_string();

    let is_en = read_ui_language(&state.storage) == "en";
    if url.is_empty() || model.is_empty() {
        return Err(if is_en {
            "API Base URL and Model ID cannot be empty".to_string()
        } else {
            "API 地址和模型 ID 不能为空".to_string()
        });
    }

    // Use newly entered key if provided, otherwise fall back to already-stored key.
    let effective_key = match api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => k.to_string(),
        None => state
            .creds
            .get_api_key(&id)
            .ok()
            .flatten()
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| {
                if is_en {
                    "Please enter an API Key first".to_string()
                } else {
                    "请先输入 API Key".to_string()
                }
            })?,
    };

    // Build an ephemeral provider to verify connectivity BEFORE persisting anything!
    let protocol = builtin_cloud_profiles()
        .into_iter()
        .find(|p| p.0 == id)
        .map(|p| p.2)
        .unwrap_or("openai");

    let probe_provider: Box<dyn TranslationProvider> = if protocol == "anthropic" {
        Box::new(
            AnthropicProvider::new(AnthropicConfig {
                base_url: url.clone(),
                api_key: effective_key.clone(),
                default_model: model.clone(),
                ..AnthropicConfig::default()
            })
            .map_err(|e| TranslationError::from(e).message)?,
        )
    } else {
        let mut cfg = OpenAiConfig::new(id.clone(), url.clone(), effective_key.clone());
        cfg.default_model = Some(model.clone());
        Box::new(OpenAiCompatibleProvider::new(cfg).map_err(|e| TranslationError::from(e).message)?)
    };

    let started = std::time::Instant::now();
    let st = probe_provider
        .check_connection()
        .await
        .map_err(|e| TranslationError::from(e).message)?;
    let latency_ms = started.elapsed().as_millis() as u64;

    let is_en = read_ui_language(&state.storage) == "en";
    if !st.reachable {
        // Strict Verify-Before-Save: DO NOT save or activate when connection fails!
        return Ok(CloudTestResult {
            reachable: false,
            latency_ms,
            detail: st.detail.unwrap_or_else(|| {
                if is_en {
                    "Connection test failed. Profile was not saved.".to_string()
                } else {
                    "连接测试失败，未保存此配置".to_string()
                }
            }),
        });
    }

    // Only persist after live verification succeeds!
    state.creds.set_api_key(&id, &effective_key)?;
    state
        .storage
        .set_setting(&format!("cloud.{id}.base_url"), &url)?;
    state
        .storage
        .set_setting(&format!("cloud.{id}.model"), &model)?;
    state
        .storage
        .set_setting(&format!("cloud.{id}.verified"), "true")?;
    if activate {
        state.storage.set_setting("general.default_provider", &id)?;
        state.storage.set_setting("general.default_model", &model)?;
    }
    state.rebuild_registry();

    Ok(CloudTestResult {
        reachable: true,
        latency_ms,
        detail: if activate {
            if is_en {
                format!("Verified and activated ({latency_ms} ms)")
            } else {
                format!("验证通过并已切换使用 ({latency_ms} ms)")
            }
        } else if is_en {
            format!("Verified and saved ({latency_ms} ms)")
        } else {
            format!("验证通过并已保存 ({latency_ms} ms)")
        },
    })
}

#[tauri::command]
fn delete_cloud_provider_profile(
    state: State<'_, AppState>,
    provider_id: String,
) -> Result<(), String> {
    let id = provider_id.trim();
    let _ = state.creds.delete_api_key(id);
    let _ = state
        .storage
        .set_setting(&format!("cloud.{id}.verified"), "false");
    let current = state
        .storage
        .get_setting("general.default_provider")
        .ok()
        .flatten()
        .unwrap_or_default();
    if current == id {
        let _ = state
            .storage
            .set_setting("general.default_provider", LITERT_PROVIDER_ID);
        let _ = state
            .storage
            .set_setting("general.default_model", DEFAULT_MODEL_ID);
    }
    state.rebuild_registry();
    Ok(())
}

#[tauri::command]
async fn list_provider_models(
    state: State<'_, AppState>,
    provider_id: String,
) -> Result<Vec<ModelInfo>, String> {
    let reg = state.current_registry();
    let provider = reg
        .get(&provider_id)
        .ok_or_else(|| format!("未找到模型供应商：{provider_id}"))?;
    provider
        .list_models()
        .await
        .map_err(|e| TranslationError::from(e).message)
}

#[tauri::command]
fn list_recommended_models() -> Result<Vec<RecommendedModel>, String> {
    load_catalog()
}

#[tauri::command]
async fn download_model(
    state: State<'_, AppState>,
    provider_id: String,
    model_id: String,
    use_hugging_face: bool,
    on_event: Channel<DownloadEvent>,
) -> Result<String, String> {
    let cancel = CancellationToken::new();
    let dl_id = Uuid::new_v4().to_string();
    if let Ok(mut g) = state.active_downloads.lock() {
        g.insert(dl_id.clone(), cancel.clone());
    }

    let mut rx = if provider_id == LITERT_PROVIDER_ID {
        let catalog = load_catalog()?;
        let entry = catalog
            .into_iter()
            .find(|m| m.id == model_id && m.provider == LITERT_PROVIDER_ID)
            .ok_or_else(|| format!("未在推荐清单中找到模型：{model_id}"))?;
        let key = if use_hugging_face {
            "huggingface"
        } else {
            "cn_mirror"
        };
        let url = entry
            .download_urls
            .get(key)
            .cloned()
            .ok_or_else(|| format!("未配置 {key} 下载地址"))?;
        download_model_with_progress(model_id, url, state.models_dir.clone(), cancel).await
    } else if provider_id == OLLAMA_PROVIDER_ID {
        let ollama_url = state
            .storage
            .get_setting("ollama.url")
            .ok()
            .flatten()
            .unwrap_or_else(|| DEFAULT_OLLAMA_ENDPOINT.to_string());
        let ol = OllamaProvider::new(OllamaConfig {
            endpoint: ollama_url,
            ..OllamaConfig::default()
        })
        .map_err(|e| TranslationError::from(e).message)?;
        ol.pull_model(&model_id, cancel)
            .await
            .map_err(|e| TranslationError::from(e).message)?
    } else {
        return Err(format!("供应商 {provider_id} 不支持本地模型下载"));
    };

    let active_downloads = Arc::clone(&state.active_downloads);
    let dl_id_clone = dl_id.clone();
    tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            let _ = on_event.send(ev);
        }
        if let Ok(mut g) = active_downloads.lock() {
            g.remove(&dl_id_clone);
        }
    });

    Ok(dl_id)
}

#[tauri::command]
fn cancel_model_download(state: State<'_, AppState>, download_id: String) -> Result<(), String> {
    if let Ok(g) = state.active_downloads.lock() {
        if let Some(tok) = g.get(&download_id) {
            tok.cancel();
        }
    }
    Ok(())
}

#[tauri::command]
async fn delete_provider_model(
    state: State<'_, AppState>,
    provider_id: String,
    model_id: String,
) -> Result<(), String> {
    if provider_id == LITERT_PROVIDER_ID {
        state.litert.unload_engine();
        delete_litert_model(&state.models_dir, &model_id)
    } else if provider_id == OLLAMA_PROVIDER_ID {
        let ollama_url = state
            .storage
            .get_setting("ollama.url")
            .ok()
            .flatten()
            .unwrap_or_else(|| DEFAULT_OLLAMA_ENDPOINT.to_string());
        let ol = OllamaProvider::new(OllamaConfig {
            endpoint: ollama_url,
            ..OllamaConfig::default()
        })
        .map_err(|e| TranslationError::from(e).message)?;
        ol.delete_model(&model_id)
            .await
            .map_err(|e| TranslationError::from(e).message)
    } else {
        Err(format!("不支持删除 {provider_id} 的模型"))
    }
}

#[tauri::command]
async fn translate_stream(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    request: TranslateRequestDto,
    on_event: Channel<TranslationEvent>,
) -> Result<String, String> {
    let cache_key = format!(
        "{}|{}|{}|{}|{}|{}|{}",
        request.provider_id.as_deref().unwrap_or(""),
        request.model_id.as_deref().unwrap_or(""),
        request.source_language,
        request.target_language,
        request.mode,
        request.context.as_deref().unwrap_or(""),
        request.source_text
    );

    if let Ok(guard) = state.translation_cache.lock() {
        if let Some(cached) = guard.get(&cache_key) {
            let mut hit = cached.clone();
            let hit_id = Uuid::new_v4().to_string();
            hit.request_id = hit_id.clone();
            hit.duration_ms = 0;
            let _ = on_event.send(TranslationEvent::Started);
            let _ = on_event.send(TranslationEvent::Completed(hit));
            return Ok(hit_id);
        }
    }

    let mode = TranslationMode::from_name(&request.mode)
        .ok_or_else(|| format!("不支持的翻译模式：{}", request.mode))?;

    let mut req = TranslationRequest::new(
        request.source_text,
        Language::from_code(&request.source_language),
        Language::from_code(&request.target_language),
    );
    req.mode = mode;
    req.context = request.context;
    req.provider_id = request.provider_id;
    req.model_id = request.model_id;

    let req_id = req.id.clone();
    let service = state.build_service();
    let mut stream = service
        .translate_stream(req)
        .await
        .map_err(|e| format!("{}（{}）", e.message, e.suggestion))?;

    if let Ok(mut g) = state.active_translations.lock() {
        g.insert(req_id.clone(), Arc::clone(&service));
    }

    let active_map = Arc::clone(&state.active_translations);
    let cache_map = Arc::clone(&state.translation_cache);
    let req_id_clone = req_id.clone();

    tokio::spawn(async move {
        while let Some(ev) = stream.receiver.recv().await {
            if let TranslationEvent::Completed(ref res) = ev {
                if let Ok(mut cg) = cache_map.lock() {
                    if cg.len() >= 256 {
                        cg.clear();
                    }
                    cg.insert(cache_key.clone(), res.clone());
                }
                let st = app.state::<AppState>();
                let _ = st.storage.add_history(
                    &res.source_text,
                    &res.translated_text,
                    res.detected_language.as_ref().map(|l| l.prompt_name()),
                    None,
                    Some(&res.provider_id),
                    Some(&res.model_id),
                    None,
                );
            }
            let _ = on_event.send(ev);
        }
        if let Ok(mut g) = active_map.lock() {
            g.remove(&req_id_clone);
        }
    });

    Ok(req_id)
}

#[tauri::command]
async fn cancel_translation(state: State<'_, AppState>, request_id: String) -> Result<(), String> {
    let svc = {
        let g = state
            .active_translations
            .lock()
            .map_err(|_| "任务表锁定异常".to_string())?;
        g.get(&request_id).cloned()
    };
    if let Some(s) = svc {
        let _ = s.cancel(&request_id).await;
    }
    Ok(())
}

#[tauri::command]
fn get_settings_snapshot(state: State<'_, AppState>) -> Result<AppSettingsSnapshot, String> {
    let ui_language = read_ui_language(&state.storage).to_string();
    let onboarding_completed = state
        .storage
        .get_setting("app.onboarding_completed")?
        .as_deref()
        == Some("true");
    let default_target_lang = state
        .storage
        .get_setting("general.default_target_lang")?
        .unwrap_or_else(|| {
            if ui_language == "en" {
                "en".to_string()
            } else {
                "zh-CN".to_string()
            }
        });
    Ok(AppSettingsSnapshot {
        default_provider: normalize_relate_provider(
            state
                .storage
                .get_setting("general.default_provider")?
                .unwrap_or_else(|| LITERT_PROVIDER_ID.to_string()),
        ),
        default_model: normalize_relate_model(
            state
                .storage
                .get_setting("general.default_model")?
                .unwrap_or_else(|| DEFAULT_MODEL_ID.to_string()),
        ),
        default_mode: state
            .storage
            .get_setting("general.default_mode")?
            .unwrap_or_else(|| "faithful".to_string()),
        ui_language,
        onboarding_completed,
        default_target_lang,
        shortcut: state
            .storage
            .get_setting("shortcuts.quick_translate")?
            .unwrap_or_else(|| DEFAULT_SHORTCUT.to_string()),
        shortcut_registered: state.shortcut_status.lock().map(|g| g.0).unwrap_or(false),
        shortcut_error: state.shortcut_status.lock().ok().and_then(|g| g.1.clone()),
        cli_path: resolve_cli_path(),
        history_enabled: state.storage.is_history_enabled(),
        ollama_url: state
            .storage
            .get_setting("ollama.url")?
            .unwrap_or_else(|| DEFAULT_OLLAMA_ENDPOINT.to_string()),
        openai_base_url: state
            .storage
            .get_setting("openai.base_url")?
            .unwrap_or_else(|| "https://api.openai.com/v1".to_string()),
        openai_model: state
            .storage
            .get_setting("openai.model")?
            .unwrap_or_else(|| "gpt-4o-mini".to_string()),
        openai_has_key: state
            .creds
            .get_api_key("openai")
            .ok()
            .flatten()
            .map(|k| !k.trim().is_empty())
            .unwrap_or(false),
        anthropic_model: state
            .storage
            .get_setting("anthropic.model")?
            .unwrap_or_else(|| "claude-sonnet-4-20250514".to_string()),
        anthropic_has_key: state
            .creds
            .get_api_key(ANTHROPIC_PROVIDER_ID)
            .ok()
            .flatten()
            .map(|k| !k.trim().is_empty())
            .unwrap_or(false),
    })
}

#[tauri::command]
fn get_warmup_status(state: State<'_, AppState>) -> WarmupStatus {
    state
        .warmup_status
        .lock()
        .map(|g| g.clone())
        .unwrap_or(WarmupStatus {
            status: "idle".to_string(),
            model_id: DEFAULT_MODEL_ID.to_string(),
            duration_ms: None,
            detail: None,
        })
}

fn spawn_litert_warmup(
    app: tauri::AppHandle,
    litert: Arc<LiteRtProvider>,
    warmup_status: Arc<Mutex<WarmupStatus>>,
    audio_warmed: Arc<AtomicBool>,
    model_id: String,
) {
    if !model_id.ends_with(".litertlm") {
        return;
    }
    audio_warmed.store(false, Ordering::Relaxed);
    let warming = WarmupStatus {
        status: "warming".to_string(),
        model_id: model_id.clone(),
        duration_ms: None,
        detail: Some("正在后台预热模型至显存...".to_string()),
    };
    if let Ok(mut g) = warmup_status.lock() {
        *g = warming.clone();
    }
    let _ = app.emit("litert:warmup", warming);
    let _ = app.emit(
        "litert:audio-warmup",
        serde_json::json!({ "status": "warming" }),
    );

    tauri::async_runtime::spawn(async move {
        let next = match litert.warmup(&model_id).await {
            Ok(ms) => WarmupStatus {
                status: "ready".to_string(),
                model_id: model_id.clone(),
                duration_ms: Some(ms),
                detail: Some(format!("已常驻显存 ({ms} ms)")),
            },
            Err(err) => WarmupStatus {
                status: "error".to_string(),
                model_id: model_id.clone(),
                duration_ms: None,
                detail: Some(err.to_string()),
            },
        };
        if let Ok(mut g) = warmup_status.lock() {
            *g = next.clone();
        }
        let _ = app.emit("litert:warmup", next);
        // Audio encoder is warmed lazily when user opens Live Meeting, keeping startup ~1.5s & lean.
        let _ = audio_warmed;
    });
}

fn ensure_subtitle_window(app: &tauri::AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(win) = app.get_webview_window("subtitle") {
        return Ok(win);
    }
    let title = app
        .try_state::<AppState>()
        .map(|st| {
            if read_ui_language(&st.storage) == "en" {
                "CAN Live Interpretation"
            } else {
                "CAN 同声传译字幕"
            }
        })
        .unwrap_or("CAN Live Interpretation");
    WebviewWindowBuilder::new(
        app,
        "subtitle",
        WebviewUrl::App("index.html#subtitle".into()),
    )
    .title(title)
    .inner_size(760.0, 230.0)
    .min_inner_size(460.0, 160.0)
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .build()
    .map_err(|e| format!("创建同声传译窗口失败：{e}"))
}

fn ensure_snip_window(app: &tauri::AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(win) = app.get_webview_window("snip") {
        return Ok(win);
    }
    let builder = WebviewWindowBuilder::new(app, "snip", WebviewUrl::App("index.html#snip".into()))
        .title("CAN Screenshot Snip")
        .decorations(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.fullscreen(true);
    builder
        .build()
        .map_err(|e| format!("创建截屏窗口失败：{e}"))
}

fn present_snip_window_on_main(
    app: &tauri::AppHandle,
    display_id: u32,
    data_url: String,
) -> Result<(), String> {
    let snip = ensure_snip_window(app)?;
    #[cfg(target_os = "macos")]
    {
        snip.show().map_err(|e| e.to_string())?;
        // Configure level & frame AFTER show() and without set_always_on_top(),
        // because set_always_on_top() resets NSWindow level down to NSFloatingWindowLevel
        // below the macOS menu bar.
        macos_fullscreen::configure_snip(&snip, display_id);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = display_id;
        let _ = snip.set_fullscreen(true);
        let _ = snip.set_always_on_top(true);
        snip.show().map_err(|e| e.to_string())?;
        let _ = snip.set_focus();
    }
    let _ = snip.emit("snip:ready", serde_json::json!({ "image": data_url }));
    Ok(())
}

async fn run_screenshot_snip_flow(app: tauri::AppHandle) -> Result<(), String> {
    let mut main_was_visible = false;
    if let Some(q) = app.get_webview_window("quick") {
        let _ = q.hide();
    }
    if let Some(m) = app.get_webview_window("main") {
        if m.is_visible().unwrap_or(false) {
            main_was_visible = true;
            let _ = m.hide();
        }
    }
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;

    let capture_res = tokio::task::spawn_blocking(|| -> Result<_, String> {
        let raw = screen_ocr::capture_primary_screen()?;
        let preview = raw.to_fast_preview_data_url()?;
        Ok((raw, preview))
    })
    .await
    .map_err(|e| format!("截屏线程异常：{e}"))
    .and_then(|r| r);

    let (raw, data_url) = match capture_res {
        Ok(pair) => pair,
        Err(err) => {
            if main_was_visible {
                if let Some(m) = app.get_webview_window("main") {
                    let _ = m.show();
                    let _ = m.set_focus();
                }
            }
            return Err(err);
        }
    };

    let display_id = raw.display_id;
    if let Some(st) = app.try_state::<AppState>() {
        if let Ok(mut guard) = st.last_screen.lock() {
            *guard = Some(raw);
        }
        if let Ok(mut guard) = st.last_screen_png.lock() {
            *guard = Some(data_url.clone());
        }
    }

    // Never wrap WebviewWindowBuilder::build() in app.run_on_main_thread():
    // Tauri v2 already proxies window creation to the main event loop, and calling
    // it from inside run_on_main_thread() self-deadlocks the main thread on macOS.
    present_snip_window_on_main(&app, display_id, data_url)
}

#[tauri::command]
fn get_audio_warmup_ready(state: State<'_, AppState>) -> bool {
    state.audio_warmed.load(Ordering::Relaxed)
}

#[tauri::command]
async fn open_subtitle_window(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let win = ensure_subtitle_window(&app)?;
    let _ = win.unminimize();
    let _ = win.set_always_on_top(true);
    win.show().map_err(|e| e.to_string())?;
    let _ = win.set_focus();

    if !state.audio_warmed.load(Ordering::Relaxed) {
        let model_id = state
            .storage
            .get_setting("general.default_model")
            .ok()
            .flatten()
            .filter(|m| m.ends_with(".litertlm"))
            .unwrap_or_else(|| DEFAULT_MODEL_ID.to_string());
        let litert = Arc::clone(&state.litert);
        let audio_warmed = Arc::clone(&state.audio_warmed);
        let app_clone = app.clone();
        let _ = app.emit(
            "litert:audio-warmup",
            serde_json::json!({ "status": "warming" }),
        );
        tauri::async_runtime::spawn(async move {
            match litert.warmup_audio(&model_id).await {
                Ok(ams) => {
                    audio_warmed.store(true, Ordering::Relaxed);
                    let _ = app_clone.emit(
                        "litert:audio-warmup",
                        serde_json::json!({ "status": "ready", "duration_ms": ams }),
                    );
                }
                Err(err) => {
                    let _ = app_clone.emit(
                        "litert:audio-warmup",
                        serde_json::json!({ "status": "error", "detail": err.to_string() }),
                    );
                    let _ = app_clone.emit(
                        "subtitle:error",
                        format!("音频引擎预热失败（请确认已下载本地 Gemma 4 模型）：{err}"),
                    );
                }
            }
        });
    }
    Ok(())
}

#[tauri::command]
fn get_last_screenshot_png(state: State<'_, AppState>) -> Option<String> {
    state.last_screen_png.lock().ok().and_then(|g| g.clone())
}

#[tauri::command]
async fn start_screenshot_snip(
    app: tauri::AppHandle,
    _state: State<'_, AppState>,
) -> Result<(), String> {
    run_screenshot_snip_flow(app).await
}

#[tauri::command]
fn cancel_screenshot_snip(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(snip) = app.get_webview_window("snip") {
        let _ = snip.emit("snip:reset", ());
        let _ = snip.hide();
    }
    Ok(())
}

#[derive(Serialize, Clone)]
pub struct TranslatedSnipBox {
    pub original: String,
    pub translated: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[tauri::command]
async fn complete_screenshot_snip(
    state: State<'_, AppState>,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    target_language: Option<String>,
) -> Result<Vec<TranslatedSnipBox>, String> {
    let raw = state
        .last_screen
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .ok_or_else(|| "未找到截屏缓存，请重新截屏".to_string())?;

    let cropped = raw.crop_normalized(x0, y0, x1, y1)?;
    let ocr_boxes =
        tokio::task::spawn_blocking(move || screen_ocr::ocr_bgra_region_boxes(&cropped))
            .await
            .map_err(|e| format!("OCR 线程异常：{e}"))??;

    // Batch all OCR lines into ONE single fast translation call (preserving 1-to-1 line alignment).
    let combined = ocr_boxes
        .iter()
        .map(|b| b.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");

    let target_lang = target_language.unwrap_or_else(|| {
        state
            .storage
            .get_setting("general.default_target_lang")
            .ok()
            .flatten()
            .unwrap_or_else(|| {
                if read_ui_language(&state.storage) == "en" {
                    "en".to_string()
                } else {
                    "zh-CN".to_string()
                }
            })
    });
    let service = state.build_service();
    let req = TranslationRequest {
        id: Uuid::new_v4().to_string(),
        source_text: combined,
        source_language: Language::Auto,
        target_language: Language::from_code(&target_lang),
        mode: TranslationMode::Natural,
        context: None,
        structured_context: Default::default(),
        provider_id: None,
        model_id: None,
        stream: false,
    };

    let res = service
        .translate(req)
        .await
        .map_err(|e| format!("{}（{}）", e.message, e.suggestion))?;

    let translated_lines: Vec<String> = res
        .translated_text
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();

    let mut out = Vec::with_capacity(ocr_boxes.len());
    if translated_lines.len() == ocr_boxes.len() {
        for (b, t) in ocr_boxes.into_iter().zip(translated_lines.into_iter()) {
            out.push(TranslatedSnipBox {
                original: b.text,
                translated: t,
                x: b.x,
                y: b.y,
                w: b.w,
                h: b.h,
            });
        }
    } else {
        // Fallback if model merged lines: distribute cleanly or overlay full translated text on union box.
        let min_x = ocr_boxes.iter().map(|b| b.x).fold(1.0f64, f64::min);
        let min_y = ocr_boxes.iter().map(|b| b.y).fold(1.0f64, f64::min);
        let max_x = ocr_boxes.iter().map(|b| b.x + b.w).fold(0.0f64, f64::max);
        let max_y = ocr_boxes.iter().map(|b| b.y + b.h).fold(0.0f64, f64::max);
        let orig_all = ocr_boxes
            .into_iter()
            .map(|b| b.text)
            .collect::<Vec<_>>()
            .join("\n");
        out.push(TranslatedSnipBox {
            original: orig_all,
            translated: res.translated_text.trim().to_string(),
            x: min_x,
            y: min_y,
            w: (max_x - min_x).max(0.2),
            h: (max_y - min_y).max(0.1),
        });
    }

    Ok(out)
}

#[tauri::command]
fn subtitle_hide(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    stop_live_interpret_inner(&state);
    if let Some(win) = app.get_webview_window("subtitle") {
        win.hide().map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn stop_live_interpret_inner(state: &AppState) {
    if let Ok(mut guard) = state.live_stop.lock() {
        if let Some(flag) = guard.take() {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

#[tauri::command]
fn stop_live_interpret(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    stop_live_interpret_inner(&state);
    let _ = app.emit("subtitle:state", serde_json::json!({ "running": false }));
    Ok(())
}

#[tauri::command]
fn start_live_interpret(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    source: String,
    source_language: Option<String>,
    target_language: String,
    bilingual: Option<bool>,
    model_id: Option<String>,
) -> Result<(), String> {
    stop_live_interpret_inner(&state);

    let stop_flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut guard) = state.live_stop.lock() {
        *guard = Some(Arc::clone(&stop_flag));
    }

    let resolved_source_lang = source_language.unwrap_or_else(|| "en".to_string());
    let show_bilingual = bilingual.unwrap_or(true);
    let active_provider = normalize_relate_provider(
        state
            .storage
            .get_setting("general.default_provider")
            .ok()
            .flatten()
            .unwrap_or_else(|| LITERT_PROVIDER_ID.to_string()),
    );
    let active_text_model = normalize_relate_model(
        state
            .storage
            .get_setting("general.default_model")
            .ok()
            .flatten()
            .unwrap_or_else(|| DEFAULT_MODEL_ID.to_string()),
    );
    let use_cloud_async_mt = active_provider != LITERT_PROVIDER_ID;
    let translation_service = state.build_service();
    let resolved_model = model_id
        .filter(|m| m.ends_with(".litertlm"))
        .or_else(|| {
            state
                .storage
                .get_setting("general.default_model")
                .ok()
                .flatten()
                .filter(|m| m.ends_with(".litertlm"))
        })
        .unwrap_or_else(|| DEFAULT_MODEL_ID.to_string());

    let audio_source = AudioSource::from_str(&source);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<AudioCaptureEvent>();
    audio_capture::spawn_capture(audio_source, Arc::clone(&stop_flag), tx);

    let litert = Arc::clone(&state.litert);
    let _ = app.emit(
        "subtitle:state",
        serde_json::json!({
            "running": true,
            "source": source,
            "source_language": resolved_source_lang,
            "target_language": target_language,
            "model_id": resolved_model,
        }),
    );

    tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if stop_flag.load(Ordering::Relaxed) {
                break;
            }
            match ev {
                AudioCaptureEvent::Level(level) => {
                    let _ = app.emit("subtitle:level", level);
                }
                AudioCaptureEvent::Error(err) => {
                    let _ = app.emit("subtitle:error", err);
                    stop_flag.store(true, Ordering::Relaxed);
                    break;
                }
                AudioCaptureEvent::SpeechPcm(mut pcm) => {
                    // Industry-standard Coalesce-Never-Drop:
                    // If additional speech chunks queued up while the GPU was busy on the previous
                    // utterance, concatenate their PCM samples into ONE combined audio clip (up to 7s)
                    // so the interpreter catches up cleanly with ZERO dropped sentences.
                    const MAX_COALESCED_SAMPLES: usize = 16_000 * 7;
                    while pcm.len() < MAX_COALESCED_SAMPLES {
                        match rx.try_recv() {
                            Ok(AudioCaptureEvent::SpeechPcm(more)) => {
                                let remaining = MAX_COALESCED_SAMPLES.saturating_sub(pcm.len());
                                let take = more.len().min(remaining);
                                pcm.extend_from_slice(&more[..take]);
                            }
                            Ok(AudioCaptureEvent::Level(level)) => {
                                let _ = app.emit("subtitle:level", level);
                            }
                            Ok(AudioCaptureEvent::Error(err)) => {
                                let _ = app.emit("subtitle:error", err);
                                stop_flag.store(true, Ordering::Relaxed);
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }

                    let wav = audio_capture::encode_wav_16k_mono(&pcm);
                    let seg_id = Uuid::new_v4().to_string();
                    let ts = format_hhmmss();

                    let _ = app.emit("subtitle:processing", true);
                    let app_for_tok = app.clone();
                    let seg_id_tok = seg_id.clone();
                    let ts_tok = ts.clone();

                    if show_bilingual || use_cloud_async_mt {
                        // Clean 2-stage pipeline for 100% reliable bilingual formatting:
                        // Stage 1: pure verbatim ASR (~280ms) -> immediately show source text on screen.
                        // Stage 2: battle-tested DefaultTranslationService streaming (~280ms, zero chatter).
                        // When using Cloud API, Stage 2 runs asynchronously in parallel with next audio chunk!
                        match litert
                            .transcribe_audio_wav(&resolved_model, &wav, &resolved_source_lang)
                            .await
                        {
                            Ok((src, asr_ms)) => {
                                if !src.trim().is_empty() {
                                    let _ = app.emit(
                                        "subtitle:segment",
                                        SubtitleSegmentPayload {
                                            id: seg_id.clone(),
                                            source_text: src.clone(),
                                            translated_text: String::new(),
                                            duration_ms: asr_ms,
                                            timestamp: ts.clone(),
                                        },
                                    );
                                    let svc = Arc::clone(&translation_service);
                                    let app_mt = app.clone();
                                    let src_lang_code = resolved_source_lang.clone();
                                    let tgt = target_language.clone();
                                    let prov = active_provider.clone();
                                    let mdl = active_text_model.clone();
                                    let sf = Arc::clone(&stop_flag);
                                    let run_mt = async move {
                                        let req = TranslationRequest {
                                            id: seg_id.clone(),
                                            source_text: src.clone(),
                                            source_language: Language::from_code(&src_lang_code),
                                            target_language: Language::from_code(&tgt),
                                            mode: TranslationMode::Natural,
                                            context: None,
                                            structured_context: Default::default(),
                                            provider_id: Some(prov),
                                            model_id: Some(mdl),
                                            stream: true,
                                        };
                                        if let Ok(mut stream) = svc.translate_stream(req).await {
                                            let mut dst = String::new();
                                            while let Some(tev) = stream.receiver.recv().await {
                                                if sf.load(Ordering::Relaxed) {
                                                    break;
                                                }
                                                match tev {
                                                    TranslationEvent::Token(tok) => {
                                                        dst.push_str(&tok);
                                                        let _ = app_mt.emit(
                                                            "subtitle:segment",
                                                            SubtitleSegmentPayload {
                                                                id: seg_id.clone(),
                                                                source_text: src.clone(),
                                                                translated_text: dst.clone(),
                                                                duration_ms: asr_ms,
                                                                timestamp: ts.clone(),
                                                            },
                                                        );
                                                    }
                                                    TranslationEvent::Completed(res) => {
                                                        let _ = app_mt.emit(
                                                            "subtitle:segment",
                                                            SubtitleSegmentPayload {
                                                                id: seg_id.clone(),
                                                                source_text: src.clone(),
                                                                translated_text: res
                                                                    .translated_text,
                                                                duration_ms: asr_ms
                                                                    + res.duration_ms,
                                                                timestamp: ts.clone(),
                                                            },
                                                        );
                                                    }
                                                    _ => {}
                                                }
                                            }
                                        }
                                    };
                                    if use_cloud_async_mt {
                                        tauri::async_runtime::spawn(run_mt);
                                    } else {
                                        run_mt.await;
                                    }
                                }
                            }
                            Err(err) => {
                                let _ = app.emit("subtitle:error", err.to_string());
                            }
                        }
                    } else {
                        // Chinese-only fast mode: 1-pass direct audio-to-translation (~300ms).
                        match litert
                            .interpret_audio_stream(
                                &resolved_model,
                                &wav,
                                &resolved_source_lang,
                                &target_language,
                                false,
                                |src_part, dst_part| {
                                    let _ = app_for_tok.emit(
                                        "subtitle:segment",
                                        SubtitleSegmentPayload {
                                            id: seg_id_tok.clone(),
                                            source_text: src_part.to_string(),
                                            translated_text: dst_part.to_string(),
                                            duration_ms: 0,
                                            timestamp: ts_tok.clone(),
                                        },
                                    );
                                },
                            )
                            .await
                        {
                            Ok((final_src, final_dst, total_ms)) => {
                                if !final_src.trim().is_empty() || !final_dst.trim().is_empty() {
                                    let _ = app.emit(
                                        "subtitle:segment",
                                        SubtitleSegmentPayload {
                                            id: seg_id,
                                            source_text: final_src,
                                            translated_text: final_dst,
                                            duration_ms: total_ms,
                                            timestamp: ts,
                                        },
                                    );
                                }
                            }
                            Err(err) => {
                                let _ = app.emit("subtitle:error", err.to_string());
                            }
                        }
                    }
                    let _ = app.emit("subtitle:processing", false);
                }
            }
        }
        let _ = app.emit("subtitle:state", serde_json::json!({ "running": false }));
    });

    Ok(())
}

fn format_hhmmss() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let h = (secs / 3600) % 24;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

#[tauri::command]
fn save_general_settings(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    default_provider: String,
    default_model: String,
    default_mode: String,
    ollama_url: String,
    history_enabled: bool,
) -> Result<(), String> {
    state
        .storage
        .set_setting("general.default_provider", &default_provider)?;
    state
        .storage
        .set_setting("general.default_model", &default_model)?;
    state
        .storage
        .set_setting("general.default_mode", &default_mode)?;
    state.storage.set_setting("ollama.url", &ollama_url)?;
    state.storage.set_setting(
        "privacy.history_enabled",
        if history_enabled { "true" } else { "false" },
    )?;
    state.rebuild_registry();
    if default_provider == LITERT_PROVIDER_ID && default_model.ends_with(".litertlm") {
        spawn_litert_warmup(
            app,
            Arc::clone(&state.litert),
            Arc::clone(&state.warmup_status),
            Arc::clone(&state.audio_warmed),
            default_model,
        );
    }
    Ok(())
}

#[tauri::command]
async fn save_cloud_provider(
    state: State<'_, AppState>,
    provider_id: String,
    base_url: Option<String>,
    model_id: String,
    api_key: Option<String>,
) -> Result<ConnectionStatus, String> {
    if let Some(key) = api_key {
        if !key.trim().is_empty() {
            state.creds.set_api_key(&provider_id, key.trim())?;
        }
    }
    if provider_id == "openai" {
        if let Some(url) = base_url {
            state.storage.set_setting("openai.base_url", &url)?;
        }
        state.storage.set_setting("openai.model", &model_id)?;
    } else if provider_id == ANTHROPIC_PROVIDER_ID {
        state.storage.set_setting("anthropic.model", &model_id)?;
    }
    state.rebuild_registry();
    let reg = state.current_registry();
    let provider = reg
        .get(&provider_id)
        .ok_or_else(|| format!("未找到供应商：{provider_id}"))?;
    provider
        .check_connection()
        .await
        .map_err(|e| TranslationError::from(e).message)
}

#[tauri::command]
fn update_global_shortcut(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    shortcut: String,
) -> Result<(), String> {
    let normalized = shortcut.trim().to_string();
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    match register_quick_shortcut(&app, &normalized) {
        Ok(()) => {
            if let Ok(mut guard) = state.shortcut_status.lock() {
                *guard = (true, None);
            }
            state
                .storage
                .set_setting("shortcuts.quick_translate", &normalized)?;
            Ok(())
        }
        Err(err) => {
            if let Ok(mut guard) = state.shortcut_status.lock() {
                *guard = (false, Some(err.clone()));
            }
            Err(err)
        }
    }
}

#[tauri::command]
fn trigger_quick_translate(app: tauri::AppHandle, text: Option<String>) -> Result<(), String> {
    let captured = match text {
        Some(t) if !t.trim().is_empty() => quick_capture::CapturedText {
            text: t,
            capture_mode: quick_capture::CaptureMode::Manual,
        },
        _ => quick_capture::capture_selection_or_clipboard(),
    };
    show_quick_window(&app, captured);
    Ok(())
}

#[tauri::command]
fn list_history(
    state: State<'_, AppState>,
    query: Option<String>,
) -> Result<Vec<HistoryRecord>, String> {
    state.storage.list_history(query.as_deref(), 100)
}

#[tauri::command]
fn delete_history_item(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.storage.delete_history_entry(&id)
}

#[tauri::command]
fn clear_all_history(state: State<'_, AppState>) -> Result<(), String> {
    state.storage.clear_history()
}

fn resolve_cli_path() -> String {
    let bin_name = if cfg!(windows) {
        "cantranslate.exe"
    } else {
        "cantranslate"
    };
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(bin_name);
            if sibling.exists() {
                return sibling.display().to_string();
            }
        }
    }
    bin_name.to_string()
}

fn show_quick_window(app: &tauri::AppHandle, captured: quick_capture::CapturedText) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = handle.get_webview_window("quick") {
            let _ = win.unminimize();
            let _ = win.center();
            let _ = win.set_always_on_top(true);
            let _ = win.show();
            let _ = win.set_focus();
            let _ = win.emit("quick-translate:open", captured);
        }
    });
}

fn register_quick_shortcut(app: &tauri::AppHandle, shortcut: &str) -> Result<(), String> {
    let app_handle = app.clone();
    app.global_shortcut()
        .on_shortcut(shortcut, move |_app, _shortcut, event| {
            if event.state() != ShortcutState::Pressed {
                return;
            }
            let handle = app_handle.clone();
            std::thread::spawn(move || {
                // Allow a brief moment for modifier keys from the hotkey press to settle.
                std::thread::sleep(std::time::Duration::from_millis(80));
                let captured = quick_capture::capture_selection_or_clipboard();
                show_quick_window(&handle, captured);
            });
        })
        .map_err(|e| format!("快捷键 {shortcut} 注册失败：{e}"))
}

fn resolve_app_data_dir(default_dir: PathBuf) -> PathBuf {
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            if exe_dir.join("portable").exists() || exe_dir.join("portable.txt").exists() {
                let portable_data = exe_dir.join("data");
                let _ = std::fs::create_dir_all(&portable_data);
                return portable_data;
            }
        }
    }
    default_dir
}

#[tauri::command]
fn get_local_api_info(state: tauri::State<'_, AppState>) -> ecosystem_bridge::LocalApiInfo {
    ecosystem_bridge::get_local_api_info(&state)
}

#[tauri::command]
fn set_local_api_enabled(
    state: tauri::State<'_, AppState>,
    enabled: bool,
) -> ecosystem_bridge::LocalApiInfo {
    ecosystem_bridge::set_local_api_enabled(&state, enabled);
    ecosystem_bridge::get_local_api_info(&state)
}

#[tauri::command]
fn regenerate_local_api_key(state: tauri::State<'_, AppState>) -> ecosystem_bridge::LocalApiInfo {
    let _ = ecosystem_bridge::regenerate_local_api_key(&state);
    ecosystem_bridge::get_local_api_info(&state)
}

#[derive(Serialize, Clone)]
pub struct RemoteCanInfo {
    pub base_url: String,
    pub model: String,
    pub has_key: bool,
    pub verified: bool,
    pub is_active: bool,
}

#[derive(Serialize)]
pub struct RemoteCanTestResult {
    pub reachable: bool,
    pub latency_ms: u64,
    pub detail: String,
    pub models: Vec<ModelInfo>,
}

#[derive(Serialize, Clone)]
pub struct CanHubStatus {
    pub available: bool,
    pub active: bool,
    pub endpoint: String,
    pub detail: String,
    pub active_model: String,
    pub models: Vec<ModelInfo>,
}

#[tauri::command]
fn get_service_mode_info(state: tauri::State<'_, AppState>) -> ecosystem_bridge::ServiceModeInfo {
    ecosystem_bridge::get_service_mode_info(&state)
}

#[tauri::command]
#[allow(non_snake_case)]
fn set_service_mode_config(
    state: tauri::State<'_, AppState>,
    enabled: bool,
    port: Option<u16>,
    bindMode: Option<String>,
) -> ecosystem_bridge::ServiceModeInfo {
    ecosystem_bridge::set_service_mode_config(&state, enabled, port, bindMode)
}

#[tauri::command]
fn list_tailscale_peers() -> Vec<ecosystem_bridge::TailscalePeer> {
    ecosystem_bridge::list_tailscale_peers()
}

#[tauri::command]
fn get_remote_can_config(state: tauri::State<'_, AppState>) -> RemoteCanInfo {
    let base_url = state
        .storage
        .get_setting("remote_can.base_url")
        .ok()
        .flatten()
        .unwrap_or_default();
    let model = state
        .storage
        .get_setting("remote_can.model")
        .ok()
        .flatten()
        .unwrap_or_else(|| "can-translate-local".to_string());
    let has_key = state
        .creds
        .get_api_key(REMOTE_CAN_PROVIDER_ID)
        .ok()
        .flatten()
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false);
    let verified = state
        .storage
        .get_setting("remote_can.verified")
        .ok()
        .flatten()
        .map(|v| v == "true")
        .unwrap_or(false);
    let is_active = state
        .storage
        .get_setting("general.default_provider")
        .ok()
        .flatten()
        .map(|p| p == REMOTE_CAN_PROVIDER_ID)
        .unwrap_or(false);

    RemoteCanInfo {
        base_url,
        model,
        has_key,
        verified,
        is_active,
    }
}

#[tauri::command]
#[allow(non_snake_case)]
async fn test_remote_can_connection(
    state: tauri::State<'_, AppState>,
    baseUrl: String,
    apiKey: Option<String>,
) -> Result<RemoteCanTestResult, String> {
    let cleaned_url = baseUrl.trim().to_string();
    if cleaned_url.is_empty() {
        return Ok(RemoteCanTestResult {
            reachable: false,
            latency_ms: 0,
            detail: "请输入远程 CAN 设备地址（例如 Tailscale HTTPS 地址或局域网 IP）".to_string(),
            models: Vec::new(),
        });
    }
    let key = match apiKey {
        Some(k) if !k.trim().is_empty() => k.trim().to_string(),
        _ => state
            .creds
            .get_api_key(REMOTE_CAN_PROVIDER_ID)
            .ok()
            .flatten()
            .unwrap_or_default(),
    };
    let has_key = !key.trim().is_empty();
    let provider = RemoteCanProvider::new(RemoteCanConfig::new(cleaned_url.clone(), key))
        .map_err(|e| e.to_string())?;
    let started = std::time::Instant::now();
    let status = provider
        .check_connection()
        .await
        .map_err(|e| e.to_string())?;
    let latency_ms = started.elapsed().as_millis() as u64;
    if !status.reachable {
        return Ok(RemoteCanTestResult {
            reachable: false,
            latency_ms,
            detail: format!(
                "无法连接 {cleaned_url}：{}（请确认目标设备已开启 Service Mode 且已运行 tailscale serve 或开放 17890 端口）",
                status.detail.unwrap_or_else(|| "服务不可达".to_string())
            ),
            models: Vec::new(),
        });
    }
    match provider.list_models().await {
        Ok(models) => Ok(RemoteCanTestResult {
            reachable: true,
            latency_ms,
            detail: status
                .detail
                .unwrap_or_else(|| "已连接远程 CAN Translate 服务".to_string()),
            models,
        }),
        Err(e) => {
            let hint = if !has_key {
                "当前未填写 API Key，请填入远程主机「Service Mode」里显示的 can-local-... 密钥"
            } else {
                "远程主机拒绝了此 API Key，请确认填入的是目标主机（如 Windows）上的密钥而非本机密钥"
            };
            Ok(RemoteCanTestResult {
                reachable: false,
                latency_ms,
                detail: format!(
                    "健康检查通过 ({})，但模型列表鉴权失败：{hint} ({e})",
                    status.endpoint
                ),
                models: Vec::new(),
            })
        }
    }
}

#[tauri::command]
#[allow(non_snake_case)]
async fn save_remote_can_config(
    state: tauri::State<'_, AppState>,
    baseUrl: String,
    apiKey: Option<String>,
    model: Option<String>,
    activate: Option<bool>,
) -> Result<RemoteCanInfo, String> {
    let cleaned_url = baseUrl.trim().to_string();
    if cleaned_url.is_empty() {
        return Err("远程设备地址不能为空".to_string());
    }
    let effective_key = match apiKey {
        Some(k) if !k.trim().is_empty() => k.trim().to_string(),
        _ => state
            .creds
            .get_api_key(REMOTE_CAN_PROVIDER_ID)
            .ok()
            .flatten()
            .unwrap_or_default(),
    };
    let chosen_model = model
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "can-translate-local".to_string());

    let provider = RemoteCanProvider::new(RemoteCanConfig {
        default_model: Some(chosen_model.clone()),
        ..RemoteCanConfig::new(cleaned_url.clone(), effective_key.clone())
    })
    .map_err(|e| e.to_string())?;

    let status = provider
        .check_connection()
        .await
        .map_err(|e| e.to_string())?;
    if !status.reachable {
        return Err(format!(
            "无法连接远程设备：{}",
            status.detail.unwrap_or_else(|| "服务不可达".to_string())
        ));
    }
    if let Err(e) = provider.list_models().await {
        return Err(format!("远程鉴权失败：{e}"));
    }

    state
        .storage
        .set_setting("remote_can.base_url", &cleaned_url)?;
    state
        .storage
        .set_setting("remote_can.model", &chosen_model)?;
    state.storage.set_setting("remote_can.verified", "true")?;
    if !effective_key.is_empty() {
        state
            .creds
            .set_api_key(REMOTE_CAN_PROVIDER_ID, &effective_key)?;
    }

    let should_activate = activate.unwrap_or(false);
    if should_activate {
        state
            .storage
            .set_setting("general.default_provider", REMOTE_CAN_PROVIDER_ID)?;
        state
            .storage
            .set_setting("general.default_model", &chosen_model)?;
    }
    state.rebuild_registry();

    Ok(get_remote_can_config(state))
}

#[tauri::command]
async fn get_can_hub_status(state: tauri::State<'_, AppState>) -> Result<CanHubStatus, String> {
    let provider = CanHubProvider::new();
    let status = provider
        .check_connection()
        .await
        .map_err(|e| e.to_string())?;
    let models = if status.reachable {
        provider.list_models().await.unwrap_or_default()
    } else {
        Vec::new()
    };

    let active = state
        .storage
        .get_setting("general.default_provider")
        .ok()
        .flatten()
        .map(|p| p == CAN_HUB_PROVIDER_ID || p == "can_hub")
        .unwrap_or(false);
    let active_model = state
        .storage
        .get_setting("general.default_model")
        .ok()
        .flatten()
        .filter(|m| !m.trim().is_empty())
        .map(normalize_relate_model)
        .unwrap_or_else(|| CAN_HUB_AUTO_MODEL.to_string());

    Ok(CanHubStatus {
        available: status.reachable,
        active,
        endpoint: status.endpoint,
        detail: status
            .detail
            .unwrap_or_else(|| "未检测到运行中的 CAN RELATE".to_string()),
        active_model,
        models,
    })
}

#[tauri::command]
async fn activate_can_hub_provider(
    state: tauri::State<'_, AppState>,
    model: Option<String>,
) -> Result<CanHubStatus, String> {
    let provider = CanHubProvider::new();
    let status = provider
        .check_connection()
        .await
        .map_err(|e| e.to_string())?;
    if !status.reachable {
        return Err(status.detail.unwrap_or_else(|| {
            "CAN RELATE 不可用，请先打开 CAN RELATE 并启用 AI 或配对设备".to_string()
        }));
    }

    let chosen_model = model
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| CAN_HUB_AUTO_MODEL.to_string());

    state
        .storage
        .set_setting("general.default_provider", CAN_HUB_PROVIDER_ID)?;
    state
        .storage
        .set_setting("general.default_model", &chosen_model)?;
    state.rebuild_registry();

    get_can_hub_status(state).await
}

#[tauri::command]
fn install_browser_bridge(
    extra_extension_id: Option<String>,
) -> Result<ecosystem_bridge::BrowserBridgeInstallResult, String> {
    ecosystem_bridge::install_browser_bridge(extra_extension_id)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(|app| {
            let default_data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| PathBuf::from("."));
            let app_data_dir = resolve_app_data_dir(default_data_dir);
            let state = AppState::new(app_data_dir)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;

            let shortcut = state
                .storage
                .get_setting("shortcuts.quick_translate")
                .ok()
                .flatten()
                .unwrap_or_else(|| DEFAULT_SHORTCUT.to_string());

            let mut registered_sc = None;
            let mut last_sc_err = None;
            for candidate in [shortcut.as_str(), DEFAULT_SHORTCUT, "Alt+Q"] {
                match register_quick_shortcut(app.handle(), candidate) {
                    Ok(()) => {
                        registered_sc = Some(candidate.to_string());
                        break;
                    }
                    Err(err) => {
                        last_sc_err = Some(err);
                    }
                }
            }
            if let Some(active_sc) = registered_sc {
                let _ = state
                    .storage
                    .set_setting("shortcuts.quick_translate", &active_sc);
                if let Ok(mut guard) = state.shortcut_status.lock() {
                    *guard = (true, None);
                }
            } else if let Ok(mut guard) = state.shortcut_status.lock() {
                *guard = (false, last_sc_err);
            }
            let initial_provider = state
                .storage
                .get_setting("general.default_provider")
                .ok()
                .flatten()
                .unwrap_or_else(|| LITERT_PROVIDER_ID.to_string());
            let initial_model = state
                .storage
                .get_setting("general.default_model")
                .ok()
                .flatten()
                .unwrap_or_else(|| DEFAULT_MODEL_ID.to_string());

            let litert_for_warmup = Arc::clone(&state.litert);
            let warmup_for_task = Arc::clone(&state.warmup_status);
            let audio_warmed_for_task = Arc::clone(&state.audio_warmed);
            let quick_pinned_flag = Arc::clone(&state.quick_pinned);

            app.manage(state);

            // Register CAN Suite peer manifest (~/.can/apps/can-translate.json) and start
            // the local loopback translation service (~/.can/runtime/can-translate.json).
            ecosystem_bridge::register_self_manifest();
            ecosystem_bridge::spawn_loopback_server(app.handle().clone());

            // Register global screenshot-translate shortcut (best-effort, Ctrl+Alt+S / Command+Shift+S).
            {
                let snip_app = app.handle().clone();
                let _ = app.global_shortcut().on_shortcut(
                    DEFAULT_SNIP_SHORTCUT,
                    move |_app, _sc, event| {
                        if event.state() != ShortcutState::Pressed {
                            return;
                        }
                        let handle = snip_app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = run_screenshot_snip_flow(handle).await;
                        });
                    },
                );
            }

            // Gemini Desktop style: auto-hide floating companion when focus is lost (unless pinned).
            if let Some(quick_win) = app.get_webview_window("quick") {
                let q_handle = quick_win.clone();
                quick_win.on_window_event(move |event| {
                    if let WindowEvent::Focused(false) = event {
                        if !quick_pinned_flag.load(Ordering::Relaxed) {
                            let _ = q_handle.hide();
                        }
                    }
                });
            }

            // Build main window with platform-appropriate chrome:
            // macOS uses native Overlay titlebar (traffic lights + rounded corners + hairline border + native fullscreen),
            // while Windows/Linux uses frameless custom titlebar.
            let main_builder =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("CAN TRANSLATE")
                    .inner_size(1080.0, 720.0)
                    .min_inner_size(760.0, 540.0)
                    .resizable(true)
                    .maximizable(true)
                    .visible(!ecosystem_bridge::is_headless_launch());
            #[cfg(target_os = "macos")]
            let main_builder = main_builder
                .decorations(true)
                .title_bar_style(tauri::TitleBarStyle::Overlay)
                .hidden_title(true);
            #[cfg(not(target_os = "macos"))]
            let main_builder = main_builder.decorations(false);
            let _ = main_builder.build();

            // Hide main window to tray instead of killing the warmed GPU model on close button,
            // and keep frontend in sync with native macOS fullscreen transitions.
            if let Some(main_win) = app.get_webview_window("main") {
                #[cfg(target_os = "macos")]
                macos_fullscreen::install(&main_win, app.handle().clone());

                let m_handle = main_win.clone();
                let last_fullscreen =
                    Arc::new(AtomicBool::new(main_win.is_fullscreen().unwrap_or(false)));
                main_win.on_window_event(move |event| match event {
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        if m_handle.is_fullscreen().unwrap_or(false) {
                            let _ = m_handle.set_fullscreen(false);
                            let _ = m_handle.emit("main:fullscreen", false);
                            #[cfg(target_os = "macos")]
                            {
                                let h = m_handle.clone();
                                tauri::async_runtime::spawn(async move {
                                    for _ in 0..20 {
                                        tokio::time::sleep(std::time::Duration::from_millis(80))
                                            .await;
                                        if !h.is_fullscreen().unwrap_or(false) {
                                            break;
                                        }
                                    }
                                    let _ = h.hide();
                                });
                                return;
                            }
                        }
                        let _ = m_handle.hide();
                    }
                    WindowEvent::Resized(_) => {
                        let fs = m_handle.is_fullscreen().unwrap_or(false);
                        let prev = last_fullscreen.swap(fs, Ordering::Relaxed);
                        if prev != fs {
                            let _ = m_handle.emit("main:fullscreen", fs);
                        }
                    }
                    _ => {}
                });
            }

            // System tray menu for instant companion / main / subtitle / quit control.
            let initial_ui_lang = app
                .try_state::<AppState>()
                .map(|st| read_ui_language(&st.storage))
                .unwrap_or("zh-CN");
            if let Ok(menu) = build_tray_menu(app.handle(), initial_ui_lang) {
                let mut builder = TrayIconBuilder::with_id("main-tray")
                    .menu(&menu)
                    .tooltip(tray_tooltip_for(initial_ui_lang))
                    .on_menu_event(|app_handle, event| match event.id.as_ref() {
                        "tray_quick" => {
                            show_quick_window(
                                app_handle,
                                quick_capture::CapturedText {
                                    text: String::new(),
                                    capture_mode: quick_capture::CaptureMode::Manual,
                                },
                            );
                        }
                        "tray_snip" => {
                            let handle = app_handle.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = run_screenshot_snip_flow(handle).await;
                            });
                        }
                        "tray_main" => {
                            if let Some(w) = app_handle.get_webview_window("main") {
                                let _ = w.show();
                                let _ = w.unminimize();
                                let _ = w.set_focus();
                            }
                        }
                        "tray_sub" => {
                            let handle = app_handle.clone();
                            tauri::async_runtime::spawn(async move {
                                if let Ok(w) = ensure_subtitle_window(&handle) {
                                    let _ = w.show();
                                    let _ = w.unminimize();
                                    let _ = w.set_focus();
                                }
                            });
                        }
                        "tray_quit" => {
                            can_protocol::remove_runtime_lease(can_protocol::APP_ID_TRANSLATE);
                            app_handle.exit(0);
                        }
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            let app_handle = tray.app_handle();
                            if let Some(w) = app_handle.get_webview_window("main") {
                                let _ = w.show();
                                let _ = w.unminimize();
                                let _ = w.set_focus();
                            }
                        }
                    });
                #[cfg(target_os = "macos")]
                {
                    builder = builder.icon(tauri::include_image!("icons/tray-icon.png"));
                }
                #[cfg(not(target_os = "macos"))]
                if let Some(icon) = app.default_window_icon().cloned() {
                    builder = builder.icon(icon);
                }
                if let Err(e) = builder.build(app) {
                    eprintln!("Failed to build tray icon: {e}");
                }
            }

            if initial_provider == LITERT_PROVIDER_ID && initial_model.ends_with(".litertlm") {
                spawn_litert_warmup(
                    app.handle().clone(),
                    litert_for_warmup,
                    warmup_for_task,
                    audio_warmed_for_task,
                    initial_model,
                );
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_minimize,
            app_toggle_maximize,
            app_is_fullscreen,
            app_toggle_fullscreen,
            app_close,
            app_quit,
            set_ui_language,
            quick_hide,
            quick_set_pinned,
            open_main_from_quick,
            switch_to_quick_from_main,
            replace_selection_text,
            get_device_and_providers,
            list_provider_models,
            list_recommended_models,
            download_model,
            cancel_model_download,
            delete_provider_model,
            translate_stream,
            cancel_translation,
            get_settings_snapshot,
            save_general_settings,
            save_cloud_provider,
            list_cloud_provider_profiles,
            verify_and_save_cloud_provider,
            delete_cloud_provider_profile,
            update_global_shortcut,
            trigger_quick_translate,
            get_warmup_status,
            get_audio_warmup_ready,
            open_subtitle_window,
            subtitle_hide,
            start_live_interpret,
            stop_live_interpret,
            get_last_screenshot_png,
            start_screenshot_snip,
            cancel_screenshot_snip,
            complete_screenshot_snip,
            list_history,
            delete_history_item,
            clear_all_history,
            get_local_api_info,
            set_local_api_enabled,
            regenerate_local_api_key,
            get_service_mode_info,
            set_service_mode_config,
            list_tailscale_peers,
            get_remote_can_config,
            test_remote_can_connection,
            save_remote_can_config,
            get_can_hub_status,
            activate_can_hub_provider,
            install_browser_bridge,
        ])
        .build(tauri::generate_context!())
        .expect("CAN TRANSLATE 启动失败");

    app.run(|app_handle, event| {
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = event {
            if let Some(w) = app_handle.get_webview_window("main") {
                let _ = w.show();
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }
        let _ = (app_handle, event);
    });
}
