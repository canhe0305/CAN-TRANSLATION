export type LanguageCode =
  | "auto"
  | "zh-CN"
  | "zh-TW"
  | "en"
  | "ja"
  | "ko"
  | "fr"
  | "de"
  | "es";

export type TranslationMode =
  | "faithful"
  | "natural"
  | "academic"
  | "technical"
  | "literal";

export interface DeviceCapabilities {
  os: string;
  arch: string;
  total_ram_bytes: number;
  available_ram_bytes: number;
  available_disk_bytes: number;
  memory_tier: "entry8_gb" | "high16_gb_plus";
  recommended_default_model: string;
}

export interface ConnectionStatus {
  provider_id: string;
  kind: "lite_rt" | "ollama" | "open_ai_compatible" | "anthropic";
  endpoint: string;
  reachable: boolean;
  version?: string | null;
  detail?: string | null;
}

export interface ModelInfo {
  id: string;
  name: string;
  provider_id: string;
  size_bytes?: number | null;
  parameter_size?: string | null;
  quantization?: string | null;
  installed: boolean;
}

export interface RecommendedModel {
  id: string;
  display_name: string;
  provider: string;
  tier: string;
  role: string;
  min_ram_gb: number;
  size_bytes: number;
  notes: string;
}

export interface HistoryRecord {
  id: string;
  source_text: string;
  translated_text: string;
  source_language?: string | null;
  target_language?: string | null;
  provider_id?: string | null;
  model_id?: string | null;
  mode?: string | null;
  created_at: string;
}

export interface TranslationErrorPayload {
  code: string;
  message: string;
  suggestion: string;
}

export interface TranslationResultPayload {
  request_id: string;
  source_text: string;
  translated_text: string;
  detected_language?: string | null;
  provider_id: string;
  model_id: string;
  duration_ms: number;
  status: string;
}

export type TranslationStreamEvent =
  | { event: "started" }
  | { event: "token"; payload: string }
  | { event: "completed"; payload: TranslationResultPayload }
  | { event: "failed"; payload: TranslationErrorPayload }
  | { event: "cancelled" };

export type DownloadStreamEvent =
  | { event: "started"; payload: { model_id: string; total_bytes?: number | null } }
  | {
      event: "progress";
      payload: {
        downloaded_bytes: number;
        total_bytes?: number | null;
        percent?: number | null;
      };
    }
  | {
      event: "completed";
      payload: { model_id: string; path: string; total_bytes: number };
    }
  | { event: "cancelled"; payload: { model_id: string; partial_bytes: number } }
  | { event: "failed"; payload: { model_id: string; error: string } };

export type UiLanguage = "zh-CN" | "en";

export interface AppSettingsSnapshot {
  default_provider: string;
  default_model: string;
  default_mode: TranslationMode;
  ui_language: UiLanguage;
  onboarding_completed: boolean;
  default_target_lang: string;
  shortcut: string;
  shortcut_registered: boolean;
  shortcut_error?: string | null;
  cli_path: string;
  history_enabled: boolean;
  ollama_url: string;
  openai_base_url: string;
  openai_model: string;
  openai_has_key: boolean;
  anthropic_model: string;
  anthropic_has_key: boolean;
}

export interface QuickPayload {
  text: string;
  capture_mode: "selection" | "clipboard" | "manual";
}

export interface WarmupStatus {
  status: "idle" | "warming" | "ready" | "error";
  model_id: string;
  duration_ms?: number | null;
  detail?: string | null;
}

export interface SubtitleSegment {
  id: string;
  source_text: string;
  translated_text: string;
  duration_ms: number;
  timestamp: string;
}

export interface LocalApiInfo {
  running: boolean;
  enabled: boolean;
  host: string;
  port: number;
  base_url: string;
  api_key: string;
  model_id: string;
  extension_id: string;
  installed_browsers: string[];
}

export interface BrowserBridgeInstallResult {
  installed_browsers: string[];
  host_binary: string;
  extension_id: string;
}

export interface TailscalePeer {
  hostname: string;
  os: string;
  dns_name?: string | null;
  tailnet_ip?: string | null;
  https_url?: string | null;
  direct_url?: string | null;
  online: boolean;
}

export interface TailscaleStatus {
  installed: boolean;
  running: boolean;
  dns_name?: string | null;
  tailnet_ip?: string | null;
  https_url?: string | null;
}

export interface ServiceModeInfo {
  enabled: boolean;
  running: boolean;
  bind_mode: string;
  bind_host: string;
  port: number;
  local_endpoint: string;
  direct_endpoint?: string | null;
  api_key: string;
  tailscale: TailscaleStatus;
  tailscale_serve_cmd: string;
  active_provider: string;
  active_model: string;
}

export interface RemoteCanInfo {
  base_url: string;
  model: string;
  has_key: boolean;
  verified: boolean;
  is_active: boolean;
}

export interface RemoteCanTestResult {
  reachable: boolean;
  latency_ms: number;
  detail: string;
  models: ModelInfo[];
}

export interface CanHubStatus {
  available: boolean;
  active: boolean;
  endpoint: string;
  detail: string;
  active_model: string;
  models: ModelInfo[];
}
