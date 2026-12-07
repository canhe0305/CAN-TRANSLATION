import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  appClose,
  appMinimize,
  appToggleMaximize,
  cancelTranslation,
  getDeviceAndProviders,
  getSettingsSnapshot,
  getWarmupStatus,
  LANGUAGES,
  listCloudProviderProfiles,
  listModels,
  MODES,
  openSubtitleWindow,
  saveGeneralSettings,
  startScreenshotSnip,
  startTranslation,
  switchToQuickFromMain,
  type CloudProviderProfile,
} from "../tauri";
import type {
  AppSettingsSnapshot,
  ConnectionStatus,
  DeviceCapabilities,
  HistoryRecord,
  ModelInfo,
  TranslationMode,
  WarmupStatus,
} from "../types";
import { SettingsModal, type SettingsTabId } from "./SettingsModal";

export function MainWindow() {
  const [sourceLang, setSourceLang] = useState("auto");
  const [targetLang, setTargetLang] = useState("zh-CN");
  const [detectedLabel, setDetectedLabel] = useState<string | null>(null);

  const [sourceText, setSourceText] = useState("");
  const [translatedText, setTranslatedText] = useState("");
  const [mode, setMode] = useState<TranslationMode>("faithful");

  const [providerId, setProviderId] = useState("litert");
  const [modelId, setModelId] = useState("gemma-4-E2B-it.litertlm");
  const [durationMs, setDurationMs] = useState<number | null>(null);

  const [translating, setTranslating] = useState(false);
  const [liveTyping, setLiveTyping] = useState(true);
  const [errorBanner, setErrorBanner] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const [device, setDevice] = useState<DeviceCapabilities | null>(null);
  const [providers, setProviders] = useState<ConnectionStatus[]>([]);
  const [settings, setSettings] = useState<AppSettingsSnapshot | null>(null);
  const [litertModels, setLitertModels] = useState<ModelInfo[]>([]);
  const [ollamaModels, setOllamaModels] = useState<ModelInfo[]>([]);
  const [cloudProfiles, setCloudProfiles] = useState<CloudProviderProfile[]>([]);
  const [warmup, setWarmup] = useState<WarmupStatus | null>(null);

  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsInitialTab, setSettingsInitialTab] = useState<SettingsTabId>("general");

  const activeReqRef = useRef<string | null>(null);

  const openSettingsTab = (tab: SettingsTabId) => {
    setSettingsInitialTab(tab);
    setSettingsOpen(true);
  };

  const refreshState = useCallback(async () => {
    try {
      const [info, snap, lrt, oll, wu, clouds] = await Promise.all([
        getDeviceAndProviders(),
        getSettingsSnapshot(),
        listModels("litert").catch(() => []),
        listModels("ollama").catch(() => []),
        getWarmupStatus().catch(() => null),
        listCloudProviderProfiles().catch(() => []),
      ]);
      setDevice(info.device);
      setProviders(info.providers);
      setSettings(snap);
      setLitertModels(lrt);
      setOllamaModels(oll);
      setCloudProfiles(clouds);
      if (wu) setWarmup(wu);
      setProviderId(snap.default_provider);
      setModelId(snap.default_model);
      setMode(snap.default_mode);
    } catch {
      // Browser preview fallback without Tauri runtime
    }
  }, []);

  useEffect(() => {
    void refreshState();
    const unlistenText = listen<{ text: string; translated?: string }>("main:load-text", (ev) => {
      if (ev.payload.text !== undefined) setSourceText(ev.payload.text);
      if (ev.payload.translated !== undefined) setTranslatedText(ev.payload.translated);
    });
    const unlistenWarmup = listen<WarmupStatus>("litert:warmup", (ev) => {
      setWarmup(ev.payload);
    });
    return () => {
      void unlistenText.then((fn) => fn());
      void unlistenWarmup.then((fn) => fn());
    };
  }, [refreshState]);

  const handleTranslate = useCallback(async () => {
    if (!sourceText.trim()) return;
    if (activeReqRef.current) {
      await cancelTranslation(activeReqRef.current).catch(() => {});
      activeReqRef.current = null;
    }
    setTranslating(true);
    setTranslatedText("");
    setErrorBanner(null);
    setDetectedLabel(null);
    setDurationMs(null);

    try {
      const reqId = await startTranslation(
        {
          sourceText,
          sourceLanguage: sourceLang,
          targetLanguage: targetLang,
          mode,
          providerId,
          modelId,
        },
        (ev) => {
          if (ev.event === "token") {
            setTranslatedText((prev) => prev + ev.payload);
          } else if (ev.event === "completed") {
            setTranslatedText(ev.payload.translated_text);
            setDetectedLabel(ev.payload.detected_language ?? null);
            setDurationMs(ev.payload.duration_ms);
            setTranslating(false);
            activeReqRef.current = null;
          } else if (ev.event === "failed") {
            setErrorBanner(`${ev.payload.message}（${ev.payload.suggestion}）`);
            setTranslating(false);
            activeReqRef.current = null;
          } else if (ev.event === "cancelled") {
            setTranslating(false);
            activeReqRef.current = null;
          }
        },
      );
      activeReqRef.current = reqId;
    } catch (err) {
      setErrorBanner(String(err));
      setTranslating(false);
    }
  }, [sourceText, sourceLang, targetLang, mode, providerId, modelId]);

  useEffect(() => {
    if (!liveTyping) return;
    if (!sourceText.trim()) {
      setTranslatedText("");
      setDurationMs(null);
      return;
    }
    const timer = setTimeout(() => {
      void handleTranslate();
    }, 380);
    return () => clearTimeout(timer);
  }, [sourceText, sourceLang, targetLang, mode, providerId, modelId, liveTyping, handleTranslate]);

  const handleCancel = async () => {
    if (activeReqRef.current) {
      await cancelTranslation(activeReqRef.current).catch(() => {});
    }
  };

  const handleSwap = () => {
    if (sourceLang === "auto") return;
    const prevSrc = sourceLang;
    setSourceLang(targetLang);
    setTargetLang(prevSrc);
    if (translatedText.trim()) {
      setSourceText(translatedText);
      setTranslatedText("");
    }
  };

  const activeProviderStatus = providers.find((p) => p.provider_id === providerId);
  const isOnline = activeProviderStatus?.reachable ?? true;
  const activeModeInfo = MODES.find((m) => m.id === mode) ?? MODES[0];

  const persistSelection = async (
    nextProvider: string,
    nextModel: string,
    nextMode: TranslationMode,
  ) => {
    setProviderId(nextProvider);
    setModelId(nextModel);
    setMode(nextMode);
    if (settings) {
      setSettings({
        ...settings,
        default_provider: nextProvider,
        default_model: nextModel,
        default_mode: nextMode,
      });
      void saveGeneralSettings({
        defaultProvider: nextProvider,
        defaultModel: nextModel,
        defaultMode: nextMode,
        ollamaUrl: settings.ollama_url,
        historyEnabled: settings.history_enabled,
      });
    }
  };

  const engineOptions: { value: string; label: string }[] = [];
  const seen = new Set<string>();
  const addOpt = (prov: string, model: string, label: string) => {
    const key = `${prov}::${model}`;
    if (!seen.has(key)) {
      seen.add(key);
      engineOptions.push({ value: key, label });
    }
  };
  for (const m of litertModels) {
    addOpt("litert", m.id, `LiteRT · ${m.id}`);
  }
  if (litertModels.length === 0) {
    addOpt("litert", "gemma-4-E2B-it.litertlm", "LiteRT · Gemma 4 E2B (内置)");
  }
  for (const m of ollamaModels) {
    addOpt("ollama", m.id, `Ollama · ${m.id}`);
  }
  for (const p of cloudProfiles) {
    if (p.verified && p.has_key) {
      addOpt(p.id, p.model, `${p.name} · ${p.model}`);
    }
  }
  addOpt(providerId, modelId, `${providerId} · ${modelId}`);

  const isMac =
    typeof navigator !== "undefined" &&
    /Mac/i.test(navigator.platform || navigator.userAgent);
  const snipShortcut = isMac ? "⌘⇧S" : "Ctrl+Alt+S";
  const formatShortcut = (sc?: string) => {
    if (!sc || !isMac) return sc;
    return sc
      .replace(/Command\+/gi, "⌘")
      .replace(/Shift\+/gi, "⇧")
      .replace(/Alt\+|Option\+/gi, "⌥")
      .replace(/Control\+|Ctrl\+/gi, "⌃");
  };

  return (
    <div className="cans-shell" data-macos={isMac ? "true" : undefined}>
      <header
        className="cans-titlebar"
        data-macos={isMac ? "true" : undefined}
        data-tauri-drag-region
        onDoubleClick={(e) => {
          if (
            e.target === e.currentTarget ||
            (e.target as HTMLElement)?.classList?.contains("cans-titlebar")
          ) {
            void appToggleMaximize();
          }
        }}
      >
        <span className="cans-wordmark">CAN TRANSLATE</span>
        <div className="cans-header-actions">
          <button
            className="cans-icon-btn"
            title={`框选屏幕任意区域进行离线 OCR 识别并即时翻译（快捷键 ${snipShortcut}）`}
            onClick={() => void startScreenshotSnip()}
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M4 8V6a2 2 0 0 1 2-2h2" />
              <path d="M16 4h2a2 2 0 0 1 2 2v2" />
              <path d="M20 16v2a2 2 0 0 1-2 2h-2" />
              <path d="M8 20H6a2 2 0 0 1-2-2v-2" />
              <rect x="8" y="9" width="8" height="6" rx="1" />
            </svg>
            截屏翻译
          </button>
          <button
            className="cans-icon-btn"
            title="打开悬浮双语同声传译字幕条（支持系统声音内录与麦克风，纯离线 Gemma 4 音频直译）"
            onClick={() => void openSubtitleWindow()}
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <rect x="9" y="2" width="6" height="11" rx="3" />
              <path d="M5 10a7 7 0 0 0 14 0" />
              <line x1="12" y1="17" x2="12" y2="21" />
              <line x1="8" y1="21" x2="16" y2="21" />
            </svg>
            同声传译
          </button>
          <button
            className="cans-icon-btn"
            title={
              settings?.shortcut_registered
                ? `切换到迷你悬浮条（快捷键 ${settings.shortcut} 随时呼出，失焦自动收起）`
                : `切换到迷你悬浮条（全局快捷键未生效：${settings?.shortcut_error || "请检查冲突"}）`
            }
            onClick={() => void switchToQuickFromMain(sourceText.trim() || undefined)}
          >
            <span
              className={`cans-dot ${settings?.shortcut_registered ? "" : "offline"}`}
              style={{ display: "inline-block" }}
            />
            迷你模式{settings ? ` (${formatShortcut(settings.shortcut)})` : ""}
          </button>
          <button className="cans-icon-btn" onClick={() => openSettingsTab("general")}>
            设置
          </button>
          {!isMac && (
            <div className="cans-window-controls">
              <button title="最小化" onClick={() => void appMinimize()}>
                &#x2013;
              </button>
              <button title="最大化" onClick={() => void appToggleMaximize()}>
                &#x25A1;
              </button>
              <button className="close" title="关闭" onClick={() => void appClose()}>
                &#x2715;
              </button>
            </div>
          )}
        </div>
      </header>

      <main className="cans-main">
        <div className="cans-lang-bar">
          <select
            className="cans-select"
            value={sourceLang}
            onChange={(e) => setSourceLang(e.target.value)}
          >
            {LANGUAGES.map((l) => (
              <option key={l.code} value={l.code}>
                {l.label}
                {l.code === "auto" && detectedLabel ? ` (${detectedLabel})` : ""}
              </option>
            ))}
          </select>

          <button
            className="cans-swap-btn"
            title="互换语言"
            disabled={sourceLang === "auto"}
            onClick={handleSwap}
          >
            ⇄
          </button>

          <select
            className="cans-select"
            value={targetLang}
            onChange={(e) => setTargetLang(e.target.value)}
          >
            {LANGUAGES.filter((l) => l.code !== "auto").map((l) => (
              <option key={l.code} value={l.code}>
                {l.label}
              </option>
            ))}
          </select>
        </div>

        {errorBanner && (
          <div className="cans-status-banner">
            <span>{errorBanner}</span>
            <button
              className="cans-icon-btn"
              onClick={() => setSettingsOpen(true)}
            >
              检查模型与设置
            </button>
          </div>
        )}

        <section className="cans-panes">
          <div className="cans-pane">
            <div className="cans-pane-head">
              <span>原文</span>
              <span>{sourceText.length} 字符</span>
            </div>
            <textarea
              className="cans-textarea"
              placeholder="输入或粘贴待翻译文本（Ctrl+Enter 翻译）..."
              value={sourceText}
              onChange={(e) => setSourceText(e.target.value)}
              onKeyDown={(e) => {
                if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
                  e.preventDefault();
                  void handleTranslate();
                }
              }}
            />
            <div className="cans-pane-foot">
              <button
                className="cans-icon-btn"
                onClick={async () => {
                  const text = await navigator.clipboard.readText();
                  if (text) setSourceText(text);
                }}
              >
                粘贴并填入
              </button>
              <button
                className="cans-icon-btn"
                onClick={() => {
                  setSourceText("");
                  setTranslatedText("");
                  setErrorBanner(null);
                }}
              >
                清空
              </button>
            </div>
          </div>

          <div className="cans-pane">
            <div className="cans-pane-head">
              <span>译文（可直接编辑）</span>
              <span>
                {durationMs !== null
                  ? durationMs === 0
                    ? "0 ms (缓存秒出)"
                    : `${durationMs} ms`
                  : ""}
              </span>
            </div>
            <textarea
              className="cans-textarea"
              placeholder={translating ? "正在流式生成译文..." : "译文将在此显示"}
              value={translatedText}
              onChange={(e) => setTranslatedText(e.target.value)}
            />
            <div className="cans-pane-foot">
              <span style={{ fontSize: 12 }}>
                {translating ? "流式输出中..." : "忠实语义 · 代码与链接自动保护"}
              </span>
              <button
                className="cans-icon-btn"
                disabled={!translatedText}
                onClick={async () => {
                  await navigator.clipboard.writeText(translatedText);
                  setCopied(true);
                  setTimeout(() => setCopied(false), 1200);
                }}
              >
                {copied ? "已复制" : "复制译文"}
              </button>
            </div>
          </div>
        </section>

        <footer className="cans-bottom-bar">
          <div className="cans-controls-left">
            <label
              style={{ display: "flex", alignItems: "center", gap: 6, fontSize: 12, color: "var(--p-cans-muted)" }}
              title={activeModeInfo.desc}
            >
              <span>风格</span>
              <select
                className="cans-select"
                style={{ padding: "5px 10px", fontSize: 12 }}
                value={mode}
                title={activeModeInfo.desc}
                onChange={(e) => {
                  void persistSelection(providerId, modelId, e.target.value as TranslationMode);
                }}
              >
                {MODES.map((m) => (
                  <option key={m.id} value={m.id} title={m.desc}>
                    {m.label}
                  </option>
                ))}
              </select>
            </label>

            <span
              className="cans-pill"
              title={
                providerId === "litert" && warmup?.detail
                  ? warmup.detail
                  : "当前生效引擎与模型（与设置实时同步）；点击进入配置"
              }
              onClick={() =>
                openSettingsTab(
                  providerId === "openai" || providerId === "anthropic" ? "providers" : "models",
                )
              }
              style={{ cursor: "pointer" }}
            >
              <span
                className={`cans-dot ${
                  providerId === "litert"
                    ? warmup?.status === "ready"
                      ? ""
                      : "offline"
                    : isOnline
                      ? ""
                      : "offline"
                }`}
              />
              {providerId === "litert"
                ? warmup?.status === "warming"
                  ? "预热显存中..."
                  : warmup?.status === "ready"
                    ? "已常驻显存"
                    : warmup?.status === "error"
                      ? "预热失败"
                      : isOnline
                        ? "就绪"
                        : "未就绪"
                : isOnline
                  ? "就绪"
                  : "未就绪"}
            </span>

            <select
              className="cans-select"
              style={{ padding: "5px 10px", fontSize: 12, maxWidth: 280 }}
              value={`${providerId}::${modelId}`}
              title="切换当前使用的本地模型或云端 API（自动同步到全局设置与悬浮窗）"
              onChange={(e) => {
                const [nextProv, nextModel] = e.target.value.split("::");
                if (nextProv && nextModel) {
                  void persistSelection(nextProv, nextModel, mode);
                }
              }}
            >
              {engineOptions.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
            </select>
          </div>

          <div className="cans-controls-right" style={{ display: "flex", alignItems: "center", gap: 10 }}>
            <label
              style={{
                display: "flex",
                alignItems: "center",
                gap: 5,
                fontSize: 12,
                color: "var(--p-cans-muted)",
                cursor: "pointer",
              }}
              title="开启后输入或粘贴停顿 0.38 秒自动开始流式翻译（类 DeepL 体验）"
            >
              <input
                type="checkbox"
                checked={liveTyping}
                onChange={(e) => setLiveTyping(e.target.checked)}
              />
              边打边译
            </label>
            {translating ? (
              <button className="cans-btn cans-btn-danger" onClick={() => void handleCancel()}>
                取消翻译
              </button>
            ) : (
              <button
                className="cans-btn cans-btn-primary"
                disabled={!sourceText.trim()}
                onClick={() => void handleTranslate()}
              >
                翻译
              </button>
            )}
          </div>
        </footer>
      </main>

      <SettingsModal
        open={settingsOpen}
        initialTab={settingsInitialTab}
        onClose={() => setSettingsOpen(false)}
        device={device}
        providers={providers}
        settings={settings}
        onRefresh={refreshState}
        onSelectHistory={(item: HistoryRecord) => {
          setSourceText(item.source_text);
          setTranslatedText(item.translated_text);
          setSettingsOpen(false);
        }}
      />
    </div>
  );
}
