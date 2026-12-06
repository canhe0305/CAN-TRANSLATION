use async_trait::async_trait;
use base64::Engine as _;
use can_translate_core::{
    ConnectionStatus, ErrorCode, ModelInfo, PreparedTranslationRequest, ProviderError,
    ProviderKind, TranslationError, TranslationEvent, TranslationProvider, TranslationResult,
    TranslationStatus, TranslationStream,
};
use libloading::{Library, Symbol};
use serde::Serialize;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::{mpsc, Mutex as AsyncMutex};
use tokio_util::sync::CancellationToken;

pub const LITERT_PROVIDER_ID: &str = "litert";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiteRtBackend {
    Cpu,
    Gpu,
}

impl LiteRtBackend {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Gpu => "gpu",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "cpu" => Some(Self::Cpu),
            "gpu" => Some(Self::Gpu),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LiteRtConfig {
    pub library_path: Option<PathBuf>,
    pub models_dir: PathBuf,
    pub cache_dir: Option<PathBuf>,
    pub backend: LiteRtBackend,
}

impl Default for LiteRtConfig {
    fn default() -> Self {
        Self {
            library_path: None,
            models_dir: PathBuf::from("models"),
            cache_dir: None,
            backend: LiteRtBackend::Gpu,
        }
    }
}

// =============================================================================
// C ABI 1.1.0 FFI Bindings (litert-lm.dll / liblitert-lm.dylib)
// =============================================================================

#[repr(C)]
struct LiteRtLmEngine {
    _private: [u8; 0],
}
#[repr(C)]
struct LiteRtLmEngineSettings {
    _private: [u8; 0],
}
#[repr(C)]
struct LiteRtLmConversationConfig {
    _private: [u8; 0],
}
#[repr(C)]
struct LiteRtLmConversation {
    _private: [u8; 0],
}
#[repr(C)]
struct LiteRtLmConversationOptionalArgs {
    _private: [u8; 0],
}
#[repr(C)]
struct LiteRtLmThinkingConfig {
    _private: [u8; 0],
}
#[repr(C)]
struct LiteRtLmSessionConfig {
    _private: [u8; 0],
}
#[repr(C)]
struct LiteRtLmSamplerParams {
    _private: [u8; 0],
}
#[repr(C)]
struct LiteRtLmStreamChunk {
    _private: [u8; 0],
}

type StreamCallback = unsafe extern "C" fn(*mut c_void, *const LiteRtLmStreamChunk);

type FnGetApiVersion = unsafe extern "C" fn(*mut c_int, *mut c_int, *mut c_int) -> c_int;
type FnGetLastErrorMessage = unsafe extern "C" fn() -> *const c_char;
type FnEngineSettingsCreate = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *mut *mut LiteRtLmEngineSettings,
) -> c_int;
type FnEngineSettingsSetCacheDir =
    unsafe extern "C" fn(*mut LiteRtLmEngineSettings, *const c_char) -> c_int;
type FnEngineSettingsSetMaxNumTokens =
    unsafe extern "C" fn(*mut LiteRtLmEngineSettings, c_int) -> c_int;
type FnEngineSettingsSetAudioNumThreads =
    unsafe extern "C" fn(*mut LiteRtLmEngineSettings, c_int) -> c_int;
type FnEngineSettingsSetParallelSectionLoading =
    unsafe extern "C" fn(*mut LiteRtLmEngineSettings, bool) -> c_int;
type FnEngineSettingsSetGpuDecodeStepsPerSync =
    unsafe extern "C" fn(*mut LiteRtLmEngineSettings, c_int) -> c_int;
type FnEngineSettingsSetGpuWaitForWeightUploads =
    unsafe extern "C" fn(*mut LiteRtLmEngineSettings, bool) -> c_int;
type FnEngineSettingsDelete = unsafe extern "C" fn(*mut LiteRtLmEngineSettings);
type FnEngineCreate =
    unsafe extern "C" fn(*const LiteRtLmEngineSettings, *mut *mut LiteRtLmEngine) -> c_int;
type FnEngineDelete = unsafe extern "C" fn(*mut LiteRtLmEngine);

type FnConversationConfigCreate =
    unsafe extern "C" fn(*mut *mut LiteRtLmConversationConfig) -> c_int;
type FnSessionConfigCreate = unsafe extern "C" fn(*mut *mut LiteRtLmSessionConfig) -> c_int;
type FnSessionConfigDelete = unsafe extern "C" fn(*mut LiteRtLmSessionConfig);
type FnSamplerParamsCreate =
    unsafe extern "C" fn(c_int, *mut *mut LiteRtLmSamplerParams) -> c_int;
type FnSamplerParamsDelete = unsafe extern "C" fn(*mut LiteRtLmSamplerParams);
type FnSessionConfigSetSamplerParams =
    unsafe extern "C" fn(*mut LiteRtLmSessionConfig, *const LiteRtLmSamplerParams) -> c_int;
type FnConversationConfigSetSessionConfig =
    unsafe extern "C" fn(*mut LiteRtLmConversationConfig, *const LiteRtLmSessionConfig) -> c_int;
type FnOptionalArgsCreate =
    unsafe extern "C" fn(*mut *mut LiteRtLmConversationOptionalArgs) -> c_int;
type FnOptionalArgsDelete = unsafe extern "C" fn(*mut LiteRtLmConversationOptionalArgs);
type FnOptionalArgsSetMaxOutputTokens =
    unsafe extern "C" fn(*mut LiteRtLmConversationOptionalArgs, c_int) -> c_int;
type FnConversationConfigSetSystemMessage =
    unsafe extern "C" fn(*mut LiteRtLmConversationConfig, *const c_char) -> c_int;
type FnConversationConfigSetEnableConstrainedDecoding =
    unsafe extern "C" fn(*mut LiteRtLmConversationConfig, bool) -> c_int;
type FnThinkingConfigCreate = unsafe extern "C" fn(*mut *mut LiteRtLmThinkingConfig) -> c_int;
type FnThinkingConfigSetEnableThinking =
    unsafe extern "C" fn(*mut LiteRtLmThinkingConfig, bool) -> c_int;
type FnThinkingConfigDelete = unsafe extern "C" fn(*mut LiteRtLmThinkingConfig);
type FnConversationConfigSetThinkingConfig =
    unsafe extern "C" fn(*mut LiteRtLmConversationConfig, *const LiteRtLmThinkingConfig) -> c_int;
type FnConversationConfigDelete = unsafe extern "C" fn(*mut LiteRtLmConversationConfig);

type FnConversationCreate = unsafe extern "C" fn(
    *mut LiteRtLmEngine,
    *mut LiteRtLmConversationConfig,
    *mut *mut LiteRtLmConversation,
) -> c_int;
type FnConversationClone =
    unsafe extern "C" fn(*mut LiteRtLmConversation, *mut *mut LiteRtLmConversation) -> c_int;
type FnConversationDelete = unsafe extern "C" fn(*mut LiteRtLmConversation);
type FnConversationSendMessageStream = unsafe extern "C" fn(
    *mut LiteRtLmConversation,
    *const c_char,
    *const c_char,
    *const LiteRtLmConversationOptionalArgs,
    StreamCallback,
    *mut c_void,
) -> c_int;
type FnConversationCancelProcess = unsafe extern "C" fn(*mut LiteRtLmConversation) -> c_int;
type FnConversationWaitUntilDone = unsafe extern "C" fn(*mut LiteRtLmConversation) -> c_int;

type FnStreamChunkGetText =
    unsafe extern "C" fn(*const LiteRtLmStreamChunk, *mut *const c_char) -> c_int;
type FnStreamChunkIsFinal = unsafe extern "C" fn(*const LiteRtLmStreamChunk, *mut bool) -> c_int;
type FnStreamChunkGetError =
    unsafe extern "C" fn(*const LiteRtLmStreamChunk, *mut *const c_char) -> c_int;

struct LiteRtApi {
    _lib: Library,
    library_path: PathBuf,
    get_api_version: FnGetApiVersion,
    get_last_error_message: FnGetLastErrorMessage,
    engine_settings_create: FnEngineSettingsCreate,
    engine_settings_set_cache_dir: FnEngineSettingsSetCacheDir,
    engine_settings_set_max_num_tokens: Option<FnEngineSettingsSetMaxNumTokens>,
    engine_settings_set_audio_num_threads: Option<FnEngineSettingsSetAudioNumThreads>,
    engine_settings_set_parallel_section_loading: Option<FnEngineSettingsSetParallelSectionLoading>,
    engine_settings_set_gpu_decode_steps_per_sync: Option<FnEngineSettingsSetGpuDecodeStepsPerSync>,
    engine_settings_set_gpu_wait_for_weight_uploads:
        Option<FnEngineSettingsSetGpuWaitForWeightUploads>,
    engine_settings_delete: FnEngineSettingsDelete,
    engine_create: FnEngineCreate,
    engine_delete: FnEngineDelete,
    conversation_config_create: FnConversationConfigCreate,
    session_config_create: Option<FnSessionConfigCreate>,
    session_config_delete: Option<FnSessionConfigDelete>,
    sampler_params_create: Option<FnSamplerParamsCreate>,
    sampler_params_delete: Option<FnSamplerParamsDelete>,
    session_config_set_sampler_params: Option<FnSessionConfigSetSamplerParams>,
    conversation_config_set_session_config: Option<FnConversationConfigSetSessionConfig>,
    optional_args_create: Option<FnOptionalArgsCreate>,
    optional_args_delete: Option<FnOptionalArgsDelete>,
    optional_args_set_max_output_tokens: Option<FnOptionalArgsSetMaxOutputTokens>,
    conversation_config_set_system_message: FnConversationConfigSetSystemMessage,
    conversation_config_set_enable_constrained_decoding:
        Option<FnConversationConfigSetEnableConstrainedDecoding>,
    thinking_config_create: Option<FnThinkingConfigCreate>,
    thinking_config_set_enable_thinking: Option<FnThinkingConfigSetEnableThinking>,
    thinking_config_delete: Option<FnThinkingConfigDelete>,
    conversation_config_set_thinking_config: Option<FnConversationConfigSetThinkingConfig>,
    conversation_config_delete: FnConversationConfigDelete,
    conversation_create: FnConversationCreate,
    conversation_clone: Option<FnConversationClone>,
    conversation_delete: FnConversationDelete,
    conversation_send_message_stream: FnConversationSendMessageStream,
    conversation_cancel_process: FnConversationCancelProcess,
    conversation_wait_until_done: FnConversationWaitUntilDone,
    stream_chunk_get_text: FnStreamChunkGetText,
    stream_chunk_is_final: FnStreamChunkIsFinal,
    stream_chunk_get_error: FnStreamChunkGetError,
}

// Raw function pointers come from a single loaded DLL/dylib whose C API handles
// are synchronized by LiteRtProvider.
unsafe impl Send for LiteRtApi {}
unsafe impl Sync for LiteRtApi {}

unsafe fn load_sym<T: Copy>(lib: &Library, name: &[u8]) -> Result<T, ProviderError> {
    let sym: Symbol<T> = lib.get(name).map_err(|e| ProviderError::InvalidResponse {
        detail: format!(
            "missing LiteRT-LM symbol {}: {e}",
            String::from_utf8_lossy(name).trim_end_matches('\0')
        ),
    })?;
    Ok(*sym)
}

impl LiteRtApi {
    fn load(path: &Path) -> Result<Self, ProviderError> {
        unsafe {
            let lib = Library::new(path).map_err(|e| ProviderError::ServiceNotRunning {
                endpoint: format!("{} ({e})", path.display()),
            })?;

            let api = Self {
                get_api_version: load_sym(&lib, b"litert_lm_get_api_version\0")?,
                get_last_error_message: load_sym(&lib, b"litert_lm_get_last_error_message\0")?,
                engine_settings_create: load_sym(&lib, b"litert_lm_engine_settings_create\0")?,
                engine_settings_set_cache_dir: load_sym(
                    &lib,
                    b"litert_lm_engine_settings_set_cache_dir\0",
                )?,
                engine_settings_set_max_num_tokens: load_sym(
                    &lib,
                    b"litert_lm_engine_settings_set_max_num_tokens\0",
                )
                .ok(),
                engine_settings_set_audio_num_threads: load_sym(
                    &lib,
                    b"litert_lm_engine_settings_set_audio_num_threads\0",
                )
                .ok(),
                engine_settings_set_parallel_section_loading: load_sym(
                    &lib,
                    b"litert_lm_engine_settings_set_parallel_file_section_loading\0",
                )
                .ok(),
                engine_settings_set_gpu_decode_steps_per_sync: load_sym(
                    &lib,
                    b"litert_lm_engine_settings_set_gpu_decode_steps_per_sync\0",
                )
                .ok(),
                engine_settings_set_gpu_wait_for_weight_uploads: load_sym(
                    &lib,
                    b"litert_lm_engine_settings_set_gpu_wait_for_weight_uploads\0",
                )
                .ok(),
                engine_settings_delete: load_sym(&lib, b"litert_lm_engine_settings_delete\0")?,
                engine_create: load_sym(&lib, b"litert_lm_engine_create\0")?,
                engine_delete: load_sym(&lib, b"litert_lm_engine_delete\0")?,
                conversation_config_create: load_sym(
                    &lib,
                    b"litert_lm_conversation_config_create\0",
                )?,
                session_config_create: load_sym(&lib, b"litert_lm_session_config_create\0").ok(),
                session_config_delete: load_sym(&lib, b"litert_lm_session_config_delete\0").ok(),
                sampler_params_create: load_sym(&lib, b"litert_lm_sampler_params_create\0").ok(),
                sampler_params_delete: load_sym(&lib, b"litert_lm_sampler_params_delete\0").ok(),
                session_config_set_sampler_params: load_sym(
                    &lib,
                    b"litert_lm_session_config_set_sampler_params\0",
                )
                .ok(),
                conversation_config_set_session_config: load_sym(
                    &lib,
                    b"litert_lm_conversation_config_set_session_config\0",
                )
                .ok(),
                optional_args_create: load_sym(
                    &lib,
                    b"litert_lm_conversation_optional_args_create\0",
                )
                .ok(),
                optional_args_delete: load_sym(
                    &lib,
                    b"litert_lm_conversation_optional_args_delete\0",
                )
                .ok(),
                optional_args_set_max_output_tokens: load_sym(
                    &lib,
                    b"litert_lm_conversation_optional_args_set_max_output_tokens\0",
                )
                .ok(),
                conversation_config_set_system_message: load_sym(
                    &lib,
                    b"litert_lm_conversation_config_set_system_message\0",
                )?,
                conversation_config_set_enable_constrained_decoding: load_sym(
                    &lib,
                    b"litert_lm_conversation_config_set_enable_constrained_decoding\0",
                )
                .ok(),
                thinking_config_create: load_sym(&lib, b"litert_lm_thinking_config_create\0").ok(),
                thinking_config_set_enable_thinking: load_sym(
                    &lib,
                    b"litert_lm_thinking_config_set_enable_thinking\0",
                )
                .ok(),
                thinking_config_delete: load_sym(&lib, b"litert_lm_thinking_config_delete\0").ok(),
                conversation_config_set_thinking_config: load_sym(
                    &lib,
                    b"litert_lm_conversation_config_set_thinking_config\0",
                )
                .ok(),
                conversation_config_delete: load_sym(
                    &lib,
                    b"litert_lm_conversation_config_delete\0",
                )?,
                conversation_create: load_sym(&lib, b"litert_lm_conversation_create\0")?,
                conversation_clone: load_sym(&lib, b"litert_lm_conversation_clone\0").ok(),
                conversation_delete: load_sym(&lib, b"litert_lm_conversation_delete\0")?,
                conversation_send_message_stream: load_sym(
                    &lib,
                    b"litert_lm_conversation_send_message_stream\0",
                )?,
                conversation_cancel_process: load_sym(
                    &lib,
                    b"litert_lm_conversation_cancel_process\0",
                )?,
                conversation_wait_until_done: load_sym(
                    &lib,
                    b"litert_lm_conversation_wait_until_done\0",
                )?,
                stream_chunk_get_text: load_sym(&lib, b"litert_lm_stream_chunk_get_text\0")?,
                stream_chunk_is_final: load_sym(&lib, b"litert_lm_stream_chunk_is_final\0")?,
                stream_chunk_get_error: load_sym(&lib, b"litert_lm_stream_chunk_get_error\0")?,
                library_path: path.to_path_buf(),
                _lib: lib,
            };

            if let Ok(set_log) = api._lib.get::<unsafe extern "C" fn(c_int) -> c_int>(b"litert_lm_set_min_log_level\0") {
                let _ = set_log(3); // kLiteRtLmLogSeverityError
            }

            let (mut major, mut minor, mut patch) = (0, 0, 0);
            let status = (api.get_api_version)(&mut major, &mut minor, &mut patch);
            if status != 0 || major != 1 {
                return Err(ProviderError::InvalidResponse {
                    detail: format!(
                        "incompatible LiteRT-LM C API version: {major}.{minor}.{patch} (status={status})"
                    ),
                });
            }

            Ok(api)
        }
    }

    fn version_string(&self) -> Option<String> {
        let (mut major, mut minor, mut patch) = (0, 0, 0);
        let status = unsafe { (self.get_api_version)(&mut major, &mut minor, &mut patch) };
        (status == 0).then(|| format!("C-API {major}.{minor}.{patch}"))
    }

    fn last_error(&self) -> String {
        unsafe {
            let ptr = (self.get_last_error_message)();
            if ptr.is_null() {
                "unknown LiteRT-LM error".to_string()
            } else {
                CStr::from_ptr(ptr).to_string_lossy().into_owned()
            }
        }
    }
}

struct LoadedEngine {
    model_path: PathBuf,
    backend: LiteRtBackend,
    audio_enabled: bool,
    ptr: *mut LiteRtLmEngine,
    api: Arc<LiteRtApi>,
    cached_base_conv: Option<(String, ConversationHandle)>,
}

unsafe impl Send for LoadedEngine {}

impl Drop for LoadedEngine {
    fn drop(&mut self) {
        // Must drop any cached conversation BEFORE deleting the parent engine.
        self.cached_base_conv = None;
        if !self.ptr.is_null() {
            unsafe { (self.api.engine_delete)(self.ptr) };
            self.ptr = std::ptr::null_mut();
        }
    }
}

struct ConversationHandle {
    ptr: *mut LiteRtLmConversation,
    api: Arc<LiteRtApi>,
}

unsafe impl Send for ConversationHandle {}
unsafe impl Sync for ConversationHandle {}

impl ConversationHandle {
    fn cancel(&self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = (self.api.conversation_cancel_process)(self.ptr);
            }
        }
    }

    fn wait_and_delete(mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = (self.api.conversation_wait_until_done)(self.ptr);
                (self.api.conversation_delete)(self.ptr);
            }
            self.ptr = std::ptr::null_mut();
        }
    }
}

impl Drop for ConversationHandle {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = (self.api.conversation_wait_until_done)(self.ptr);
                (self.api.conversation_delete)(self.ptr);
            }
            self.ptr = std::ptr::null_mut();
        }
    }
}

pub struct LiteRtProvider {
    config: LiteRtConfig,
    api: Mutex<Option<Arc<LiteRtApi>>>,
    engine_lock: Arc<AsyncMutex<Option<LoadedEngine>>>,
    active_tasks: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl LiteRtProvider {
    pub fn new(config: LiteRtConfig) -> Self {
        Self {
            config,
            api: Mutex::new(None),
            engine_lock: Arc::new(AsyncMutex::new(None)),
            active_tasks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn unload_engine(&self) {
        if let Ok(mut guard) = self.engine_lock.try_lock() {
            *guard = None;
        }
    }

    pub fn loaded_model_id(&self) -> Option<String> {
        self.engine_lock.try_lock().ok().and_then(|g| {
            g.as_ref().and_then(|e| {
                e.model_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|s| s.to_string())
            })
        })
    }

    /// Pre-load the LiteRT-LM runtime and compile/load the model into GPU/CPU memory
    /// so the very first translation has near-zero cold-start latency.
    pub async fn warmup(&self, model_id: &str) -> Result<u64, ProviderError> {
        let start = Instant::now();
        let api = self.get_or_load_api()?;
        let model_path = self.resolve_model_path(model_id)?;
        let backend = self.config.backend;
        let cache_dir = self.config.cache_dir.clone();

        let mut engine_guard = self.engine_lock.lock().await;
        let needs_load = match engine_guard.as_ref() {
            Some(existing) => existing.model_path != model_path || existing.backend != backend,
            None => true,
        };

        if needs_load {
            *engine_guard = None;
            // Fast text-only startup (~1.5s): skip the heavy audio encoder until Live Meeting is opened.
            let loaded = tokio::task::spawn_blocking(move || {
                create_engine_blocking(&api, &model_path, backend, cache_dir.as_deref(), false)
            })
            .await
            .map_err(|e| ProviderError::InvalidResponse {
                detail: format!("LiteRT-LM warmup task join error: {e}"),
            })??;
            *engine_guard = Some(loaded);
        }

        Ok(start.elapsed().as_millis() as u64)
    }

    /// Warm up the audio encoder graph with a tiny 0.2s silent 16kHz mono WAV
    /// so the very first spoken sentence in Live Meeting mode has zero JIT/init stall.
    pub async fn warmup_audio(&self, model_id: &str) -> Result<u64, ProviderError> {
        let start = Instant::now();
        let silent_wav = build_silent_wav_16k_mono(3200); // 200 ms of silence
        let _ = self.transcribe_audio_wav(model_id, &silent_wav, "en").await?;
        Ok(start.elapsed().as_millis() as u64)
    }

    /// Transcribe a 16 kHz mono WAV audio clip verbatim via Gemma 4's native audio encoder.
    /// Keeping ASR strictly separate from translation prevents 2B models from leaking prompts,
    /// skipping translation, or generating chatty preambles.
    pub async fn transcribe_audio_wav(
        &self,
        model_id: &str,
        wav_bytes: &[u8],
        source_language: &str,
    ) -> Result<(String, u64), ProviderError> {
        let start = Instant::now();
        let api = self.get_or_load_api()?;
        let model_path = self.resolve_model_path(model_id)?;
        let backend = self.config.backend;
        let cache_dir = self.config.cache_dir.clone();

        let mut engine_guard = self.engine_lock.lock().await;
        let needs_load = match engine_guard.as_ref() {
            Some(existing) => {
                existing.model_path != model_path
                    || existing.backend != backend
                    || !existing.audio_enabled
            }
            None => true,
        };
        if needs_load {
            *engine_guard = None;
            let loaded = tokio::task::spawn_blocking({
                let api = Arc::clone(&api);
                let model_path = model_path.clone();
                move || {
                    create_engine_blocking(&api, &model_path, backend, cache_dir.as_deref(), true)
                }
            })
            .await
            .map_err(|e| ProviderError::InvalidResponse {
                detail: format!("LiteRT-LM audio engine join error: {e}"),
            })??;
            *engine_guard = Some(loaded);
        }

        let engine_mut = engine_guard
            .as_mut()
            .ok_or_else(|| ProviderError::InvalidResponse {
                detail: "LiteRT-LM engine missing after warmup".to_string(),
            })?;

        let src_label = match source_language {
            "auto" => "the spoken language",
            "zh-CN" => "Simplified Chinese",
            "zh-TW" => "Traditional Chinese",
            "en" => "English",
            "ja" => "Japanese",
            "ko" => "Korean",
            "fr" => "French",
            "de" => "German",
            "es" => "Spanish",
            other => other,
        };
        let b64 = base64::engine::general_purpose::STANDARD.encode(wav_bytes);
        let system_prompt = format!(
            "You are a strict speech-to-text transcriber for {src_label}. \
             Output ONLY the exact spoken words in {src_label}. \
             Do NOT translate, do NOT explain, do NOT add greetings or prefixes. \
             If the audio has no clear human speech, output only: [SILENCE]"
        );
        let user_json = serde_json::json!({
            "role": "user",
            "content": [
                { "type": "audio", "blob": b64 },
                { "type": "text", "text": format!("Transcribe the {src_label} speech verbatim:") }
            ]
        })
        .to_string();
        let user_c = to_cstring(&user_json)?;

        let conv = get_or_clone_conversation_blocking(&api, engine_mut, &system_prompt)?;
        let (raw_tx, mut raw_rx) = mpsc::unbounded_channel::<RawChunkEvent>();
        let cb_ptr = SendCallbackPtr::new(CallbackContext {
            api: Arc::clone(&api),
            tx: raw_tx,
        });

        let send_status = {
            let mut opt_args: *mut LiteRtLmConversationOptionalArgs = std::ptr::null_mut();
            if let (Some(oa_new), Some(oa_set_max)) = (
                api.optional_args_create,
                api.optional_args_set_max_output_tokens,
            ) {
                unsafe {
                    if oa_new(&mut opt_args) == 0 && !opt_args.is_null() {
                        // A <=3s speech clip is at most ~30 words; cap output at 96 tokens to prevent stalls.
                        let _ = oa_set_max(opt_args, 96);
                    }
                }
            }
            let st = unsafe {
                (api.conversation_send_message_stream)(
                    conv.ptr,
                    user_c.as_ptr(),
                    std::ptr::null(),
                    opt_args,
                    on_stream_chunk,
                    cb_ptr.as_void(),
                )
            };
            if !opt_args.is_null() {
                if let Some(oa_del) = api.optional_args_delete {
                    unsafe { oa_del(opt_args) };
                }
            }
            st
        };
        if send_status != 0 {
            let err = api.last_error();
            unsafe { cb_ptr.free() };
            conv.wait_and_delete();
            return Err(ProviderError::InvalidResponse {
                detail: format!("audio send_message_stream failed ({send_status}): {err}"),
            });
        }

        let mut full = String::new();
        while let Some(ev) = raw_rx.recv().await {
            match ev {
                RawChunkEvent::Text(t) => full.push_str(&t),
                RawChunkEvent::Final => break,
                RawChunkEvent::Error(e) => {
                    conv.wait_and_delete();
                    unsafe { cb_ptr.free() };
                    return Err(ProviderError::InvalidResponse { detail: e });
                }
            }
        }
        conv.wait_and_delete();
        unsafe { cb_ptr.free() };

        let elapsed = start.elapsed().as_millis() as u64;
        let cleaned = sanitize_asr_transcript(&full);
        Ok((cleaned, elapsed))
    }

    /// Single-pass streaming Speech-to-Translation via Gemma 4's native audio encoder.
    /// - When `bilingual == false`: outputs ONLY target translation (fastest ~300ms, 96 token cap).
    /// - When `bilingual == true`: outputs `translation || source_transcript` (Translation-First!)
    ///   so Chinese appears immediately at ~150ms TTFT without waiting for the source transcript first.
    pub async fn interpret_audio_stream<F>(
        &self,
        model_id: &str,
        wav_bytes: &[u8],
        source_language: &str,
        target_language: &str,
        bilingual: bool,
        mut on_update: F,
    ) -> Result<(String, String, u64), ProviderError>
    where
        F: FnMut(&str, &str),
    {
        let start = Instant::now();
        let api = self.get_or_load_api()?;
        let model_path = self.resolve_model_path(model_id)?;
        let backend = self.config.backend;
        let cache_dir = self.config.cache_dir.clone();

        let mut engine_guard = self.engine_lock.lock().await;
        let needs_load = match engine_guard.as_ref() {
            Some(existing) => {
                existing.model_path != model_path
                    || existing.backend != backend
                    || !existing.audio_enabled
            }
            None => true,
        };
        if needs_load {
            *engine_guard = None;
            let loaded = tokio::task::spawn_blocking({
                let api = Arc::clone(&api);
                let model_path = model_path.clone();
                move || {
                    create_engine_blocking(&api, &model_path, backend, cache_dir.as_deref(), true)
                }
            })
            .await
            .map_err(|e| ProviderError::InvalidResponse {
                detail: format!("LiteRT-LM audio engine join error: {e}"),
            })??;
            *engine_guard = Some(loaded);
        }

        let engine_mut = engine_guard
            .as_mut()
            .ok_or_else(|| ProviderError::InvalidResponse {
                detail: "LiteRT-LM engine missing after warmup".to_string(),
            })?;

        let lang_name = |code: &str| -> String {
            match code {
                "auto" => "the spoken language".to_string(),
                "zh-CN" => "Simplified Chinese".to_string(),
                "zh-TW" => "Traditional Chinese".to_string(),
                "en" => "English".to_string(),
                "ja" => "Japanese".to_string(),
                "ko" => "Korean".to_string(),
                "fr" => "French".to_string(),
                "de" => "German".to_string(),
                "es" => "Spanish".to_string(),
                other => other.to_string(),
            }
        };

        let src_label = lang_name(source_language);
        let dst_label = lang_name(target_language);

        let (system_prompt, user_directive, max_tokens) = if bilingual {
            (
                format!(
                    "You are a real-time simultaneous interpreter. \
                     Listen to the audio in {src_label}. \
                     Output ONLY one line in this exact format: <natural {dst_label} translation> || <verbatim {src_label} transcript>\n\
                     Put the {dst_label} translation FIRST before ||. No prefixes, no labels, no explanations. \
                     If there is no clear human speech, output only: [SILENCE]"
                ),
                format!(
                    "Translate the {src_label} audio to {dst_label} FIRST, then || and the {src_label} transcript (`translation || transcript`):"
                ),
                160,
            )
        } else {
            (
                format!(
                    "You are a real-time simultaneous interpreter. \
                     Listen to the audio in {src_label} and translate it directly into natural {dst_label}. \
                     Output ONLY the {dst_label} translation with no prefixes, no explanations, and no original transcript. \
                     If there is no clear human speech, output only: [SILENCE]"
                ),
                format!("Translate the {src_label} speech into {dst_label} (output ONLY the translation):"),
                96,
            )
        };

        let b64 = base64::engine::general_purpose::STANDARD.encode(wav_bytes);
        let user_json = serde_json::json!({
            "role": "user",
            "content": [
                { "type": "audio", "blob": b64 },
                { "type": "text", "text": user_directive }
            ]
        })
        .to_string();
        let user_c = to_cstring(&user_json)?;

        let conv = get_or_clone_conversation_blocking(&api, engine_mut, &system_prompt)?;
        let (raw_tx, mut raw_rx) = mpsc::unbounded_channel::<RawChunkEvent>();
        let cb_ptr = SendCallbackPtr::new(CallbackContext {
            api: Arc::clone(&api),
            tx: raw_tx,
        });

        let send_status = {
            let mut opt_args: *mut LiteRtLmConversationOptionalArgs = std::ptr::null_mut();
            if let (Some(oa_new), Some(oa_set_max)) = (
                api.optional_args_create,
                api.optional_args_set_max_output_tokens,
            ) {
                unsafe {
                    if oa_new(&mut opt_args) == 0 && !opt_args.is_null() {
                        let _ = oa_set_max(opt_args, max_tokens);
                    }
                }
            }
            let st = unsafe {
                (api.conversation_send_message_stream)(
                    conv.ptr,
                    user_c.as_ptr(),
                    std::ptr::null(),
                    opt_args,
                    on_stream_chunk,
                    cb_ptr.as_void(),
                )
            };
            if !opt_args.is_null() {
                if let Some(oa_del) = api.optional_args_delete {
                    unsafe { oa_del(opt_args) };
                }
            }
            st
        };

        if send_status != 0 {
            let err = api.last_error();
            unsafe { cb_ptr.free() };
            conv.wait_and_delete();
            return Err(ProviderError::InvalidResponse {
                detail: format!("audio interpret stream failed ({send_status}): {err}"),
            });
        }

        let mut full = String::new();
        let mut streaming_unlocked = false;
        while let Some(ev) = raw_rx.recv().await {
            match ev {
                RawChunkEvent::Text(t) => {
                    full.push_str(&t);
                    let check = full.trim();
                    if !streaming_unlocked {
                        if check.chars().count() >= 6 {
                            if is_filler_or_silence(check) {
                                continue;
                            }
                            streaming_unlocked = true;
                        }
                    }
                    if streaming_unlocked {
                        if bilingual {
                            let (dst, src) = split_translation_first_pair(&full);
                            on_update(&src, &dst);
                        } else {
                            on_update("", full.trim());
                        }
                    }
                }
                RawChunkEvent::Final => break,
                RawChunkEvent::Error(e) => {
                    conv.wait_and_delete();
                    unsafe { cb_ptr.free() };
                    return Err(ProviderError::InvalidResponse { detail: e });
                }
            }
        }
        conv.wait_and_delete();
        unsafe { cb_ptr.free() };

        let elapsed = start.elapsed().as_millis() as u64;
        let cleaned = sanitize_asr_transcript(&full);
        if cleaned.is_empty() {
            return Ok((String::new(), String::new(), elapsed));
        }
        let (src, dst) = if bilingual {
            let (d, s) = split_translation_first_pair(&cleaned);
            (s, d)
        } else {
            (String::new(), cleaned)
        };
        if !streaming_unlocked && (!src.is_empty() || !dst.is_empty()) {
            on_update(&src, &dst);
        }
        Ok((src, dst, elapsed))
    }

    fn resolve_library_path(&self) -> Option<PathBuf> {
        let filename = platform_lib_filename();
        if let Some(explicit) = &self.config.library_path {
            if explicit.exists() {
                return Some(explicit.clone());
            }
        }
        if let Ok(env_path) = std::env::var("LITERT_LM_LIB_PATH") {
            let p = PathBuf::from(env_path);
            if p.exists() {
                return Some(p);
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                for candidate in [
                    dir.join(filename),
                    dir.join("resources").join(filename),
                ] {
                    if candidate.exists() {
                        return Some(candidate);
                    }
                }
                // macOS .app bundle: Contents/MacOS/<exe> -> Contents/Resources/<dylib>
                if let Some(contents_dir) = dir.parent() {
                    for candidate in [
                        contents_dir.join("Resources").join(filename),
                        contents_dir.join("Resources").join("resources").join(filename),
                    ] {
                        if candidate.exists() {
                            return Some(candidate);
                        }
                    }
                }
            }
        }
        for candidate in fallback_library_candidates(filename) {
            if candidate.exists() {
                return Some(candidate);
            }
        }
        None
    }

    fn get_or_load_api(&self) -> Result<Arc<LiteRtApi>, ProviderError> {
        let mut guard = self.api.lock().map_err(|_| ProviderError::InvalidResponse {
            detail: "LiteRT-LM API lock poisoned".to_string(),
        })?;
        if let Some(api) = guard.as_ref() {
            return Ok(Arc::clone(api));
        }

        let path = self
            .resolve_library_path()
            .ok_or_else(|| ProviderError::ServiceNotRunning {
                endpoint: format!(
                    "未找到 LiteRT-LM 运行时库（{}），请设置 LITERT_LM_LIB_PATH 或随应用放置动态库",
                    platform_lib_filename()
                ),
            })?;

        let api = Arc::new(LiteRtApi::load(&path)?);
        *guard = Some(Arc::clone(&api));
        Ok(api)
    }

    fn resolve_model_path(&self, model_id: &str) -> Result<PathBuf, ProviderError> {
        let candidate = PathBuf::from(model_id);
        if candidate.is_file() {
            return Ok(candidate);
        }
        let in_dir = self.config.models_dir.join(model_id);
        if in_dir.is_file() {
            return Ok(in_dir);
        }
        let with_ext = self.config.models_dir.join(format!("{model_id}.litertlm"));
        if with_ext.is_file() {
            return Ok(with_ext);
        }
        Err(ProviderError::ModelNotFound {
            model: model_id.to_string(),
        })
    }
}

fn platform_lib_filename() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "litert-lm.dll"
    }
    #[cfg(target_os = "macos")]
    {
        "liblitert-lm.dylib"
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        "liblitert-lm.so"
    }
}

fn fallback_library_candidates(filename: &str) -> Vec<PathBuf> {
    #[allow(unused_mut)]
    let mut paths = vec![PathBuf::from("runtime").join(filename)];
    #[cfg(target_os = "macos")]
    {
        paths.push(PathBuf::from("../Frameworks").join(filename));
    }
    paths
}

#[derive(Serialize)]
struct LiteRtMessage<'a> {
    role: &'a str,
    content: [LiteRtTextPart<'a>; 1],
}

#[derive(Serialize)]
struct LiteRtTextPart<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    text: &'a str,
}

fn build_message_json(role: &str, text: &str) -> Result<CString, ProviderError> {
    let payload = LiteRtMessage {
        role,
        content: [LiteRtTextPart { kind: "text", text }],
    };
    let json = serde_json::to_string(&payload).map_err(|e| ProviderError::InvalidResponse {
        detail: format!("failed to serialize LiteRT message JSON: {e}"),
    })?;
    CString::new(json).map_err(|e| ProviderError::InvalidResponse {
        detail: format!("message contains interior NUL byte: {e}"),
    })
}

fn to_cstring(s: &str) -> Result<CString, ProviderError> {
    CString::new(s).map_err(|e| ProviderError::InvalidResponse {
        detail: format!("string contains interior NUL byte: {e}"),
    })
}

enum RawChunkEvent {
    Text(String),
    Error(String),
    Final,
}

struct CallbackContext {
    api: Arc<LiteRtApi>,
    tx: mpsc::UnboundedSender<RawChunkEvent>,
}

struct SendCallbackPtr(*mut CallbackContext);
unsafe impl Send for SendCallbackPtr {}

impl SendCallbackPtr {
    fn new(ctx: CallbackContext) -> Self {
        Self(Box::into_raw(Box::new(ctx)))
    }

    fn as_void(&self) -> *mut c_void {
        self.0 as *mut c_void
    }

    unsafe fn free(self) {
        drop(Box::from_raw(self.0));
    }
}

#[derive(serde::Deserialize)]
struct StreamChunkJson {
    #[serde(default)]
    content: Vec<StreamChunkPart>,
}

#[derive(serde::Deserialize)]
struct StreamChunkPart {
    #[serde(default)]
    text: Option<String>,
}

fn extract_chunk_text(raw: &str) -> String {
    if raw.starts_with('{') {
        if let Ok(parsed) = serde_json::from_str::<StreamChunkJson>(raw) {
            let mut out = String::new();
            for part in parsed.content {
                if let Some(t) = part.text {
                    out.push_str(&t);
                }
            }
            return out;
        }
    }
    raw.to_string()
}

unsafe extern "C" fn on_stream_chunk(
    callback_data: *mut c_void,
    chunk: *const LiteRtLmStreamChunk,
) {
    if callback_data.is_null() || chunk.is_null() {
        return;
    }
    let ctx = &*(callback_data as *const CallbackContext);

    let mut err_ptr: *const c_char = std::ptr::null();
    if (ctx.api.stream_chunk_get_error)(chunk, &mut err_ptr) == 0 && !err_ptr.is_null() {
        let msg = CStr::from_ptr(err_ptr).to_string_lossy().into_owned();
        let _ = ctx.tx.send(RawChunkEvent::Error(msg));
        return;
    }

    let mut text_ptr: *const c_char = std::ptr::null();
    if (ctx.api.stream_chunk_get_text)(chunk, &mut text_ptr) == 0 && !text_ptr.is_null() {
        let raw = CStr::from_ptr(text_ptr).to_string_lossy();
        let text = extract_chunk_text(&raw);
        if !text.is_empty() {
            let _ = ctx.tx.send(RawChunkEvent::Text(text));
        }
    }

    let mut is_final = false;
    if (ctx.api.stream_chunk_is_final)(chunk, &mut is_final) == 0 && is_final {
        let _ = ctx.tx.send(RawChunkEvent::Final);
    }
}

fn create_engine_blocking(
    api: &Arc<LiteRtApi>,
    model_path: &Path,
    backend: LiteRtBackend,
    cache_dir: Option<&Path>,
    enable_audio: bool,
) -> Result<LoadedEngine, ProviderError> {
    let model_c = to_cstring(&model_path.to_string_lossy())?;
    let backend_c = to_cstring(backend.as_str())?;
    let audio_gpu_c = to_cstring("gpu")?;
    let audio_cpu_c = to_cstring("cpu")?;

    let try_create = |audio_backend: Option<&CString>| -> Result<LoadedEngine, ProviderError> {
        unsafe {
            let mut settings: *mut LiteRtLmEngineSettings = std::ptr::null_mut();
            let audio_ptr = audio_backend
                .map(|c| c.as_ptr())
                .unwrap_or(std::ptr::null());
            // Never load unused vision encoder (we use fast native WinRT OCR instead).
            let st = (api.engine_settings_create)(
                model_c.as_ptr(),
                backend_c.as_ptr(),
                std::ptr::null(),
                audio_ptr,
                &mut settings,
            );
            if st != 0 || settings.is_null() {
                return Err(ProviderError::InvalidResponse {
                    detail: format!("engine_settings_create failed ({st}): {}", api.last_error()),
                });
            }

            // Strip Google chatbot overhead: cap KV cache to 2048 tokens, parallelize section loading,
            // batch GPU decode syncs, avoid blocking on weight uploads, and use 6 threads for CPU audio.
            if let Some(f) = api.engine_settings_set_max_num_tokens {
                let _ = f(settings, 2048);
            }
            if let Some(f) = api.engine_settings_set_audio_num_threads {
                let _ = f(settings, 6);
            }
            if let Some(f) = api.engine_settings_set_parallel_section_loading {
                let _ = f(settings, true);
            }
            if let Some(f) = api.engine_settings_set_gpu_decode_steps_per_sync {
                let _ = f(settings, 4);
            }
            if let Some(f) = api.engine_settings_set_gpu_wait_for_weight_uploads {
                let _ = f(settings, false);
            }

            if let Some(dir) = cache_dir {
                let _ = std::fs::create_dir_all(dir);
                if let Ok(dir_c) = to_cstring(&dir.to_string_lossy()) {
                    let _ = (api.engine_settings_set_cache_dir)(settings, dir_c.as_ptr());
                }
            }

            let mut engine_ptr: *mut LiteRtLmEngine = std::ptr::null_mut();
            let st2 = (api.engine_create)(settings, &mut engine_ptr);
            (api.engine_settings_delete)(settings);

            if st2 != 0 || engine_ptr.is_null() {
                return Err(ProviderError::InvalidResponse {
                    detail: format!("engine_create failed ({st2}): {}", api.last_error()),
                });
            }

            Ok(LoadedEngine {
                model_path: model_path.to_path_buf(),
                backend,
                audio_enabled: audio_backend.is_some(),
                ptr: engine_ptr,
                api: Arc::clone(api),
                cached_base_conv: None,
            })
        }
    };

    if enable_audio {
        // Try GPU audio first on GPU backend for 5-10x faster audio encoding, falling back to 6-thread CPU.
        if backend == LiteRtBackend::Gpu {
            try_create(Some(&audio_gpu_c))
                .or_else(|_| try_create(Some(&audio_cpu_c)))
                .or_else(|_| try_create(None))
        } else {
            try_create(Some(&audio_cpu_c)).or_else(|_| try_create(None))
        }
    } else {
        try_create(None)
    }
}

fn build_silent_wav_16k_mono(num_samples: usize) -> Vec<u8> {
    let sample_rate: u32 = 16_000;
    let channels: u16 = 1;
    let bits: u16 = 16;
    let byte_rate = sample_rate * u32::from(channels) * u32::from(bits / 8);
    let block_align = channels * (bits / 8);
    let data_bytes = (num_samples * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    out.resize(44 + data_bytes as usize, 0);
    out
}

fn split_translation_first_pair(raw: &str) -> (String, String) {
    let cleaned = raw.replace('\n', " ");
    if let Some((left, right)) = cleaned.split_once("||") {
        (left.trim().to_string(), right.trim().to_string())
    } else {
        (cleaned.trim().to_string(), String::new())
    }
}

fn is_filler_or_silence(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    const REJECT_PATTERNS: &[&str] = &[
        "[silence]",
        "silence",
        "no clear human speech",
        "no speech",
        "transcribe verbatim",
        "transcribe and translate",
        "please provide the audio",
        "请提供音频",
        "请提供语音",
        "请您提供",
        "请提供您希望",
        "好的，请提供",
        "好的，请",
        "请上传音频",
        "请发送音频",
        "语音助手",
        "无法识别",
        "没有检测到语音",
        "没有听到",
    ];
    REJECT_PATTERNS.iter().any(|p| lower.contains(p))
}

fn sanitize_asr_transcript(raw: &str) -> String {
    let text = raw
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .replace('\n', " ")
        .trim()
        .to_string();
    if text.len() < 2 {
        return String::new();
    }
    if is_filler_or_silence(&text) {
        return String::new();
    }
    text
}

fn create_conversation_blocking(
    api: &Arc<LiteRtApi>,
    engine: &LoadedEngine,
    system_prompt: &str,
) -> Result<ConversationHandle, ProviderError> {
    let sys_json = build_message_json("system", system_prompt)?;
    unsafe {
        let mut cfg: *mut LiteRtLmConversationConfig = std::ptr::null_mut();
        let st = (api.conversation_config_create)(&mut cfg);
        if st != 0 || cfg.is_null() {
            return Err(ProviderError::InvalidResponse {
                detail: format!("conversation_config_create failed ({st}): {}", api.last_error()),
            });
        }

        // Use pure Greedy decoding (argmax, kLiteRtLmSamplerTypeGreedy = 3) for deterministic,
        // faster, zero-drift translation without softmax sorting or RNG overhead.
        if let (Some(sc_new), Some(sc_del), Some(sp_new), Some(sp_del), Some(sc_set_sp), Some(cc_set_sc)) = (
            api.session_config_create,
            api.session_config_delete,
            api.sampler_params_create,
            api.sampler_params_delete,
            api.session_config_set_sampler_params,
            api.conversation_config_set_session_config,
        ) {
            let mut sc: *mut LiteRtLmSessionConfig = std::ptr::null_mut();
            let mut sp: *mut LiteRtLmSamplerParams = std::ptr::null_mut();
            if sc_new(&mut sc) == 0 && !sc.is_null() {
                if sp_new(3, &mut sp) == 0 && !sp.is_null() {
                    let _ = sc_set_sp(sc, sp);
                    sp_del(sp);
                }
                let _ = cc_set_sc(cfg, sc);
                sc_del(sc);
            }
        }

        // Disable unnecessary chatbot features: constrained decoding FSM & thinking channel.
        if let Some(f) = api.conversation_config_set_enable_constrained_decoding {
            let _ = f(cfg, false);
        }
        if let (Some(t_create), Some(t_set), Some(t_apply), Some(t_del)) = (
            api.thinking_config_create,
            api.thinking_config_set_enable_thinking,
            api.conversation_config_set_thinking_config,
            api.thinking_config_delete,
        ) {
            let mut t_cfg: *mut LiteRtLmThinkingConfig = std::ptr::null_mut();
            if t_create(&mut t_cfg) == 0 && !t_cfg.is_null() {
                let _ = t_set(t_cfg, false);
                let _ = t_apply(cfg, t_cfg);
                t_del(t_cfg);
            }
        }

        let st_sys = (api.conversation_config_set_system_message)(cfg, sys_json.as_ptr());
        if st_sys != 0 {
            (api.conversation_config_delete)(cfg);
            return Err(ProviderError::InvalidResponse {
                detail: format!("set_system_message failed ({st_sys}): {}", api.last_error()),
            });
        }

        let mut conv_ptr: *mut LiteRtLmConversation = std::ptr::null_mut();
        let st_conv = (api.conversation_create)(engine.ptr, cfg, &mut conv_ptr);
        (api.conversation_config_delete)(cfg);

        if st_conv != 0 || conv_ptr.is_null() {
            return Err(ProviderError::InvalidResponse {
                detail: format!("conversation_create failed ({st_conv}): {}", api.last_error()),
            });
        }

        Ok(ConversationHandle {
            ptr: conv_ptr,
            api: Arc::clone(api),
        })
    }
}

/// Reuse a pre-configured base Conversation via `litert_lm_conversation_clone` when the
/// system prompt matches, avoiding repeated config/template/prefill setup on every translation.
fn get_or_clone_conversation_blocking(
    api: &Arc<LiteRtApi>,
    engine: &mut LoadedEngine,
    system_prompt: &str,
) -> Result<ConversationHandle, ProviderError> {
    if let Some(clone_fn) = api.conversation_clone {
        let needs_rebuild = match engine.cached_base_conv.as_ref() {
            Some((cached_prompt, _)) => cached_prompt != system_prompt,
            None => true,
        };
        if needs_rebuild {
            engine.cached_base_conv = None;
            let base = create_conversation_blocking(api, engine, system_prompt)?;
            engine.cached_base_conv = Some((system_prompt.to_string(), base));
        }
        if let Some((_, base)) = engine.cached_base_conv.as_ref() {
            let mut cloned_ptr: *mut LiteRtLmConversation = std::ptr::null_mut();
            let st = unsafe { clone_fn(base.ptr, &mut cloned_ptr) };
            if st == 0 && !cloned_ptr.is_null() {
                return Ok(ConversationHandle {
                    ptr: cloned_ptr,
                    api: Arc::clone(api),
                });
            }
        }
    }
    create_conversation_blocking(api, engine, system_prompt)
}

fn remove_active_task(
    active_tasks: &Arc<Mutex<HashMap<String, CancellationToken>>>,
    request_id: &str,
) {
    if let Ok(mut guard) = active_tasks.lock() {
        guard.remove(request_id);
    }
}

#[async_trait]
impl TranslationProvider for LiteRtProvider {
    fn provider_id(&self) -> &str {
        LITERT_PROVIDER_ID
    }

    async fn check_connection(&self) -> Result<ConnectionStatus, ProviderError> {
        match self.get_or_load_api() {
            Ok(api) => Ok(ConnectionStatus {
                provider_id: LITERT_PROVIDER_ID.to_string(),
                kind: ProviderKind::LiteRt,
                endpoint: format!(
                    "{} ({})",
                    api.library_path.display(),
                    self.config.backend.as_str()
                ),
                reachable: true,
                version: api.version_string(),
                detail: Some(format!("models_dir={}", self.config.models_dir.display())),
            }),
            Err(ProviderError::ServiceNotRunning { endpoint }) => Ok(ConnectionStatus {
                provider_id: LITERT_PROVIDER_ID.to_string(),
                kind: ProviderKind::LiteRt,
                endpoint,
                reachable: false,
                version: None,
                detail: Some("未找到 LiteRT-LM 动态库".to_string()),
            }),
            Err(err) => Err(err),
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        if !self.config.models_dir.exists() {
            return Ok(Vec::new());
        }

        let mut models = Vec::new();
        let entries = std::fs::read_dir(&self.config.models_dir).map_err(|e| {
            ProviderError::InvalidResponse {
                detail: format!("failed to read models dir: {e}"),
            }
        })?;

        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("litertlm") {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let size_bytes = entry.metadata().ok().map(|m| m.len());
            models.push(ModelInfo {
                id: name.to_string(),
                name: name.to_string(),
                provider_id: LITERT_PROVIDER_ID.to_string(),
                size_bytes,
                parameter_size: infer_param_size(name),
                quantization: Some("litertlm".to_string()),
                installed: true,
            });
        }

        models.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(models)
    }

    async fn translate(
        &self,
        prepared: PreparedTranslationRequest,
    ) -> Result<TranslationStream, ProviderError> {
        let api = self.get_or_load_api()?;
        let model_path = self.resolve_model_path(&prepared.model_id)?;

        let request_id = prepared.request.id.clone();
        let cancel_token = CancellationToken::new();
        {
            let mut guard = self
                .active_tasks
                .lock()
                .map_err(|_| ProviderError::InvalidResponse {
                    detail: "active task lock poisoned".to_string(),
                })?;
            guard.insert(request_id.clone(), cancel_token.clone());
        }

        let (tx, rx) = mpsc::channel(64);
        let active_tasks = Arc::clone(&self.active_tasks);
        let engine_lock = Arc::clone(&self.engine_lock);
        let task_cancel = cancel_token.clone();
        let backend = self.config.backend;
        let cache_dir = self.config.cache_dir.clone();
        let task_req_id = request_id.clone();

        tokio::spawn(async move {
            let started_at = Instant::now();
            let _ = tx.send(TranslationEvent::Started).await;

            let outcome = run_litert_inference(
                api,
                engine_lock,
                model_path,
                backend,
                cache_dir,
                prepared,
                &tx,
                &task_cancel,
                started_at,
            )
            .await;

            remove_active_task(&active_tasks, &task_req_id);

            match outcome {
                Ok(result) => {
                    let _ = tx.send(TranslationEvent::Completed(result)).await;
                }
                Err(err) if err.code == ErrorCode::Cancelled => {
                    let _ = tx.send(TranslationEvent::Cancelled).await;
                }
                Err(err) => {
                    let _ = tx.send(TranslationEvent::Failed(err)).await;
                }
            }
        });

        Ok(TranslationStream::new(request_id, rx, cancel_token))
    }

    async fn cancel(&self, request_id: &str) -> Result<(), ProviderError> {
        let token = {
            let guard = self
                .active_tasks
                .lock()
                .map_err(|_| ProviderError::InvalidResponse {
                    detail: "active task lock poisoned".to_string(),
                })?;
            guard.get(request_id).cloned()
        };
        if let Some(t) = token {
            t.cancel();
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_litert_inference(
    api: Arc<LiteRtApi>,
    engine_lock: Arc<AsyncMutex<Option<LoadedEngine>>>,
    model_path: PathBuf,
    backend: LiteRtBackend,
    cache_dir: Option<PathBuf>,
    prepared: PreparedTranslationRequest,
    tx: &mpsc::Sender<TranslationEvent>,
    cancel_token: &CancellationToken,
    started_at: Instant,
) -> Result<TranslationResult, TranslationError> {
    if cancel_token.is_cancelled() {
        return Err(TranslationError::from(ProviderError::Cancelled));
    }

    let mut engine_guard = engine_lock.lock().await;
    let needs_reload = match engine_guard.as_ref() {
        Some(loaded) => loaded.model_path != model_path || loaded.backend != backend,
        None => true,
    };

    if needs_reload {
        // Drop previous engine first so VRAM is freed before loading the next model.
        *engine_guard = None;
        let api_clone = Arc::clone(&api);
        let mp = model_path.clone();
        let cd = cache_dir.clone();
        let loaded = tokio::task::spawn_blocking(move || {
            create_engine_blocking(&api_clone, &mp, backend, cd.as_deref(), false)
        })
        .await
        .map_err(|e| {
            TranslationError::from(ProviderError::InvalidResponse {
                detail: format!("engine load task panicked: {e}"),
            })
        })?
        .map_err(TranslationError::from)?;
        *engine_guard = Some(loaded);
    }

    let engine_mut = engine_guard.as_mut().ok_or_else(|| {
        TranslationError::from(ProviderError::InvalidResponse {
            detail: "engine missing after load".to_string(),
        })
    })?;

    let conv = get_or_clone_conversation_blocking(&api, engine_mut, &prepared.system_prompt)
        .map_err(TranslationError::from)?;
    let user_msg = build_message_json("user", &prepared.user_prompt)
        .map_err(TranslationError::from)?;

    let (raw_tx, mut raw_rx) = mpsc::unbounded_channel();
    let cb_ptr = SendCallbackPtr(Box::into_raw(Box::new(CallbackContext {
        api: Arc::clone(&api),
        tx: raw_tx,
    })));

    let start_status = {
        let max_out_tokens =
            ((prepared.request.source_text.chars().count() as i32) * 3).clamp(128, 1536);
        let mut opt_args: *mut LiteRtLmConversationOptionalArgs = std::ptr::null_mut();
        if let (Some(oa_new), Some(oa_set_max)) = (
            api.optional_args_create,
            api.optional_args_set_max_output_tokens,
        ) {
            unsafe {
                if oa_new(&mut opt_args) == 0 && !opt_args.is_null() {
                    let _ = oa_set_max(opt_args, max_out_tokens);
                }
            }
        }
        let st = unsafe {
            (api.conversation_send_message_stream)(
                conv.ptr,
                user_msg.as_ptr(),
                std::ptr::null(),
                opt_args,
                on_stream_chunk,
                cb_ptr.as_void(),
            )
        };
        if !opt_args.is_null() {
            if let Some(oa_del) = api.optional_args_delete {
                unsafe { oa_del(opt_args) };
            }
        }
        st
    };

    if start_status != 0 {
        conv.wait_and_delete();
        unsafe { cb_ptr.free() };
        return Err(TranslationError::from(ProviderError::InvalidResponse {
            detail: format!(
                "send_message_stream failed ({start_status}): {}",
                api.last_error()
            ),
        }));
    }

    let mut accumulated = String::new();
    let mut cancelled = false;
    let mut stream_err: Option<String> = None;

    loop {
        let ev = tokio::select! {
            _ = cancel_token.cancelled() => {
                conv.cancel();
                cancelled = true;
                break;
            }
            msg = raw_rx.recv() => msg,
        };

        let Some(chunk) = ev else {
            break;
        };

        match chunk {
            RawChunkEvent::Text(text) => {
                accumulated.push_str(&text);
                let _ = tx.send(TranslationEvent::Token(text)).await;
            }
            RawChunkEvent::Error(err) => {
                stream_err = Some(err);
                break;
            }
            RawChunkEvent::Final => break,
        }
    }

    // Wait for LiteRT-LM's internal callback thread to finish before freeing
    // `conv` and `cb_ptr` so there is never a use-after-free.
    let conv_task = tokio::task::spawn_blocking(move || conv.wait_and_delete());
    let _ = conv_task.await;
    unsafe { cb_ptr.free() };

    if cancelled {
        return Err(TranslationError::from(ProviderError::Cancelled));
    }
    if let Some(err) = stream_err {
        return Err(TranslationError::from(ProviderError::InvalidResponse {
            detail: err,
        }));
    }

    let translated_text = accumulated.trim().to_string();
    if translated_text.is_empty() {
        return Err(TranslationError::new(
            ErrorCode::EmptyOutput,
            "模型返回了空译文",
            "请重试翻译，或检查模型文件是否完整。",
        ));
    }

    Ok(TranslationResult {
        request_id: prepared.request.id,
        source_text: prepared.request.source_text,
        translated_text,
        detected_language: None,
        provider_id: LITERT_PROVIDER_ID.to_string(),
        model_id: prepared.model_id,
        duration_ms: started_at.elapsed().as_millis() as u64,
        status: TranslationStatus::Completed,
    })
}

fn infer_param_size(filename: &str) -> Option<String> {
    let upper = filename.to_ascii_uppercase();
    if upper.contains("E2B") {
        Some("E2B".to_string())
    } else if upper.contains("E4B") {
        Some("E4B".to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_backend_names() {
        assert_eq!(LiteRtBackend::from_name("cpu"), Some(LiteRtBackend::Cpu));
        assert_eq!(LiteRtBackend::from_name("GPU"), Some(LiteRtBackend::Gpu));
        assert_eq!(LiteRtBackend::from_name("npu"), None);
    }

    #[test]
    fn infers_model_parameter_size_from_filename() {
        assert_eq!(infer_param_size("gemma-4-E2B-it.litertlm").as_deref(), Some("E2B"));
        assert_eq!(infer_param_size("gemma-4-E4B-it.litertlm").as_deref(), Some("E4B"));
    }

    #[test]
    fn builds_valid_litert_message_json() {
        let cstr = build_message_json("system", "Translate faithfully.").unwrap();
        let parsed: serde_json::Value = serde_json::from_str(cstr.to_str().unwrap()).unwrap();
        assert_eq!(parsed["role"], "system");
        assert_eq!(parsed["content"][0]["type"], "text");
        assert_eq!(parsed["content"][0]["text"], "Translate faithfully.");
    }

    #[test]
    fn extracts_text_from_litert_stream_chunk_json() {
        let raw = r#"{"role":"assistant","content":[{"type":"text","text":"你好"}]}"#;
        assert_eq!(extract_chunk_text(raw), "你好");
        assert_eq!(extract_chunk_text("plain fallback"), "plain fallback");
    }
}
