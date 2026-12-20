import { Channel, invoke } from "@tauri-apps/api/core";
import type {
  AppSettingsSnapshot,
  ConnectionStatus,
  DeviceCapabilities,
  DownloadStreamEvent,
  HistoryRecord,
  ModelInfo,
  RecommendedModel,
  TranslationStreamEvent,
} from "./types";

export const LANGUAGES = [
  { code: "auto", label: "自动识别" },
  { code: "zh-CN", label: "简体中文" },
  { code: "zh-TW", label: "繁體中文" },
  { code: "en", label: "English" },
  { code: "ja", label: "日本語" },
  { code: "ko", label: "한국어" },
  { code: "fr", label: "Français" },
  { code: "de", label: "Deutsch" },
  { code: "es", label: "Español" },
] as const;

export const MODES = [
  {
    id: "faithful",
    label: "忠实 (Faithful)",
    desc: "严格忠实原文，不增删语义，适合绝大多数通用翻译",
  },
  {
    id: "natural",
    label: "自然 (Natural)",
    desc: "译文更流畅地道，符合目标语言表达习惯",
  },
  {
    id: "academic",
    label: "学术 (Academic)",
    desc: "正式严谨，保留学术术语与论文文献措辞",
  },
  {
    id: "technical",
    label: "技术 (Technical)",
    desc: "面向工程与技术文档，精准保留 API/代码/专有名词",
  },
  {
    id: "literal",
    label: "直译 (Literal)",
    desc: "尽量贴近原文词序与结构，便于双语对照学习",
  },
] as const;

export function appMinimize(): Promise<void> {
  return invoke("app_minimize");
}

export function appToggleMaximize(): Promise<void> {
  return invoke("app_toggle_maximize");
}

export function appIsFullscreen(): Promise<boolean> {
  return invoke("app_is_fullscreen");
}

export function appToggleFullscreen(): Promise<boolean> {
  return invoke("app_toggle_fullscreen");
}

export function appClose(): Promise<void> {
  return invoke("app_close");
}

export function setUiLanguage(params: {
  language: "zh-CN" | "en";
  completeOnboarding?: boolean;
  updateDefaultTarget?: boolean;
}): Promise<"zh-CN" | "en"> {
  return invoke("set_ui_language", {
    language: params.language,
    completeOnboarding: params.completeOnboarding ?? false,
    updateDefaultTarget: params.updateDefaultTarget ?? false,
  });
}

export function quickHide(): Promise<void> {
  return invoke("quick_hide");
}

export function quickSetPinned(pinned: boolean): Promise<void> {
  return invoke("quick_set_pinned", { pinned });
}

export function openMainFromQuick(
  sourceText?: string,
  translatedText?: string,
): Promise<void> {
  return invoke("open_main_from_quick", {
    sourceText: sourceText ?? null,
    translatedText: translatedText ?? null,
  });
}

export function switchToQuickFromMain(sourceText?: string): Promise<void> {
  return invoke("switch_to_quick_from_main", {
    sourceText: sourceText ?? null,
  });
}

export function replaceSelectionText(text: string): Promise<void> {
  return invoke("replace_selection_text", { text });
}

export function getDeviceAndProviders(): Promise<{
  device: DeviceCapabilities;
  providers: ConnectionStatus[];
}> {
  return invoke("get_device_and_providers");
}

export function listModels(providerId: string): Promise<ModelInfo[]> {
  return invoke("list_provider_models", { providerId });
}

export function listRecommendedModels(): Promise<RecommendedModel[]> {
  return invoke("list_recommended_models");
}

export function startModelDownload(
  providerId: string,
  modelId: string,
  useHuggingFace: boolean,
  onEvent: (ev: DownloadStreamEvent) => void,
): Promise<string> {
  const channel = new Channel<DownloadStreamEvent>();
  channel.onmessage = onEvent;
  return invoke("download_model", {
    providerId,
    modelId,
    useHuggingFace,
    onEvent: channel,
  });
}

export function cancelModelDownload(downloadId: string): Promise<void> {
  return invoke("cancel_model_download", { downloadId });
}

export function deleteModel(providerId: string, modelId: string): Promise<void> {
  return invoke("delete_provider_model", { providerId, modelId });
}

export function startTranslation(
  params: {
    sourceText: string;
    sourceLanguage: string;
    targetLanguage: string;
    mode: string;
    context?: string;
    providerId?: string;
    modelId?: string;
  },
  onEvent: (ev: TranslationStreamEvent) => void,
): Promise<string> {
  const channel = new Channel<TranslationStreamEvent>();
  channel.onmessage = onEvent;
  return invoke("translate_stream", {
    request: params,
    onEvent: channel,
  });
}

export function cancelTranslation(requestId: string): Promise<void> {
  return invoke("cancel_translation", { requestId });
}

export function getSettingsSnapshot(): Promise<AppSettingsSnapshot> {
  return invoke("get_settings_snapshot");
}

export function saveGeneralSettings(params: {
  defaultProvider: string;
  defaultModel: string;
  defaultMode: string;
  ollamaUrl: string;
  historyEnabled: boolean;
}): Promise<void> {
  return invoke("save_general_settings", params);
}

export interface CloudProviderProfile {
  id: string;
  name: string;
  protocol: "openai" | "anthropic";
  base_url: string;
  model: string;
  suggested_models: string[];
  has_key: boolean;
  verified: boolean;
  is_active: boolean;
}

export interface CloudTestResult {
  reachable: boolean;
  latency_ms: number;
  detail: string;
}

export function listCloudProviderProfiles(): Promise<CloudProviderProfile[]> {
  return invoke("list_cloud_provider_profiles");
}

export function verifyAndSaveCloudProvider(params: {
  providerId: string;
  baseUrl: string;
  modelId: string;
  apiKey?: string;
  activate: boolean;
}): Promise<CloudTestResult> {
  return invoke("verify_and_save_cloud_provider", params);
}

export function deleteCloudProviderProfile(providerId: string): Promise<void> {
  return invoke("delete_cloud_provider_profile", { providerId });
}

export function saveCloudProvider(params: {
  providerId: string;
  baseUrl?: string;
  modelId: string;
  apiKey?: string;
}): Promise<ConnectionStatus> {
  return invoke("save_cloud_provider", params);
}

export function updateGlobalShortcut(shortcut: string): Promise<void> {
  return invoke("update_global_shortcut", { shortcut });
}

export function triggerQuickTranslate(text?: string): Promise<void> {
  return invoke("trigger_quick_translate", { text: text || null });
}

export function getWarmupStatus(): Promise<import("./types").WarmupStatus> {
  return invoke("get_warmup_status");
}

export function getAudioWarmupReady(): Promise<boolean> {
  return invoke("get_audio_warmup_ready");
}

export function getLastScreenshotPng(): Promise<string | null> {
  return invoke("get_last_screenshot_png");
}

export function startScreenshotSnip(): Promise<void> {
  return invoke("start_screenshot_snip");
}

export function cancelScreenshotSnip(): Promise<void> {
  return invoke("cancel_screenshot_snip");
}

export interface TranslatedSnipBox {
  original: string;
  translated: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

export function completeScreenshotSnip(
  x0: number,
  y0: number,
  x1: number,
  y1: number,
  targetLanguage?: string,
): Promise<TranslatedSnipBox[]> {
  return invoke("complete_screenshot_snip", {
    x0,
    y0,
    x1,
    y1,
    targetLanguage: targetLanguage || null,
  });
}

export function openSubtitleWindow(): Promise<void> {
  return invoke("open_subtitle_window");
}

export function subtitleHide(): Promise<void> {
  return invoke("subtitle_hide");
}

export function startLiveInterpret(
  source: "loopback" | "mic",
  sourceLanguage: string,
  targetLanguage: string,
  bilingual: boolean,
  modelId?: string,
): Promise<void> {
  return invoke("start_live_interpret", {
    source,
    sourceLanguage,
    targetLanguage,
    bilingual,
    modelId: modelId || null,
  });
}

export function stopLiveInterpret(): Promise<void> {
  return invoke("stop_live_interpret");
}

export function listHistory(query?: string): Promise<HistoryRecord[]> {
  return invoke("list_history", { query: query || null });
}

export function deleteHistoryItem(id: string): Promise<void> {
  return invoke("delete_history_item", { id });
}

export function clearAllHistory(): Promise<void> {
  return invoke("clear_all_history");
}

export function getLocalApiInfo(): Promise<import("./types").LocalApiInfo> {
  return invoke("get_local_api_info");
}

export function setLocalApiEnabled(enabled: boolean): Promise<import("./types").LocalApiInfo> {
  return invoke("set_local_api_enabled", { enabled });
}

export function regenerateLocalApiKey(): Promise<import("./types").LocalApiInfo> {
  return invoke("regenerate_local_api_key");
}

export function installBrowserBridge(
  extraExtensionId?: string,
): Promise<import("./types").BrowserBridgeInstallResult> {
  return invoke("install_browser_bridge", {
    extraExtensionId: extraExtensionId?.trim() || null,
  });
}

export function getServiceModeInfo(): Promise<import("./types").ServiceModeInfo> {
  return invoke("get_service_mode_info");
}

export function setServiceModeConfig(params: {
  enabled: boolean;
  port?: number;
  bindMode?: string;
}): Promise<import("./types").ServiceModeInfo> {
  return invoke("set_service_mode_config", params);
}

export function listTailscalePeers(): Promise<import("./types").TailscalePeer[]> {
  return invoke("list_tailscale_peers");
}

export function getRemoteCanConfig(): Promise<import("./types").RemoteCanInfo> {
  return invoke("get_remote_can_config");
}

export function testRemoteCanConnection(params: {
  baseUrl: string;
  apiKey?: string;
}): Promise<import("./types").RemoteCanTestResult> {
  return invoke("test_remote_can_connection", params);
}

export function saveRemoteCanConfig(params: {
  baseUrl: string;
  apiKey?: string;
  model?: string;
  activate?: boolean;
}): Promise<import("./types").RemoteCanInfo> {
  return invoke("save_remote_can_config", params);
}

export function getCanHubStatus(): Promise<import("./types").CanHubStatus> {
  return invoke("get_can_hub_status");
}

export function activateCanHubProvider(
  model?: string,
): Promise<import("./types").CanHubStatus> {
  return invoke("activate_can_hub_provider", { model: model || null });
}
