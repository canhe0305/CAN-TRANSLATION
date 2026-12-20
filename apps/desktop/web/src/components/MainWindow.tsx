import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  detectSystemUiLanguage,
  getLanguageOptions,
  getMessages,
  getTranslationModes,
  localizeCloudProviderName,
  normalizeUiLanguage,
  useSyncedUiLanguage,
} from "../i18n";
import {
  appClose,
  appIsFullscreen,
  appMinimize,
  appToggleFullscreen,
  appToggleMaximize,
  cancelTranslation,
  getCanHubStatus,
  getDeviceAndProviders,
  getSettingsSnapshot,
  getWarmupStatus,
  listCloudProviderProfiles,
  listModels,
  openSubtitleWindow,
  saveGeneralSettings,
  setUiLanguage,
  startScreenshotSnip,
  startTranslation,
  switchToQuickFromMain,
  type CloudProviderProfile,
} from "../tauri";
import type {
  AppSettingsSnapshot,
  CanHubStatus,
  ConnectionStatus,
  DeviceCapabilities,
  HistoryRecord,
  ModelInfo,
  TranslationMode,
  UiLanguage,
  WarmupStatus,
} from "../types";
import { SettingsModal, type SettingsTabId } from "./SettingsModal";
import { WelcomeView } from "./WelcomeView";

export function MainWindow() {
  const [uiLang, setUiLang] = useSyncedUiLanguage();
  const [settingsLoaded, setSettingsLoaded] = useState(false);
  const [welcomeForced, setWelcomeForced] = useState(false);
  const [isFullscreen, setIsFullscreen] = useState(false);

  const [sourceLang, setSourceLang] = useState("auto");
  const [targetLang, setTargetLang] = useState(() => (uiLang === "en" ? "en" : "zh-CN"));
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
  const [canHubStatus, setCanHubStatus] = useState<CanHubStatus | null>(null);
  const [warmup, setWarmup] = useState<WarmupStatus | null>(null);

  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsInitialTab, setSettingsInitialTab] = useState<SettingsTabId>("general");

  const activeReqRef = useRef<string | null>(null);
  const targetLangInitializedRef = useRef(false);

  const m = getMessages(uiLang).main;
  const languages = getLanguageOptions(uiLang);
  const modes = getTranslationModes(uiLang);

  const openSettingsTab = (tab: SettingsTabId) => {
    setSettingsInitialTab(tab);
    setSettingsOpen(true);
  };

  const refreshState = useCallback(async () => {
    try {
      const [info, snap, lrt, oll, wu, clouds, hub] = await Promise.all([
        getDeviceAndProviders(),
        getSettingsSnapshot(),
        listModels("litert").catch(() => []),
        listModels("ollama").catch(() => []),
        getWarmupStatus().catch(() => null),
        listCloudProviderProfiles().catch(() => []),
        getCanHubStatus().catch(() => null),
      ]);
      setDevice(info.device);
      setProviders(info.providers);
      setSettings(snap);
      setLitertModels(lrt);
      setOllamaModels(oll);
      setCloudProfiles(clouds);
      setCanHubStatus(hub);
      if (wu) setWarmup(wu);
      setProviderId(snap.default_provider);
      setModelId(snap.default_model);
      setMode(snap.default_mode);
      if (!targetLangInitializedRef.current) {
        targetLangInitializedRef.current = true;
        const resolvedUi = snap.onboarding_completed
          ? normalizeUiLanguage(snap.ui_language)
          : detectSystemUiLanguage();
        setUiLang(resolvedUi);
        setTargetLang(snap.default_target_lang || (resolvedUi === "en" ? "en" : "zh-CN"));
      }
    } catch {
      // Browser preview fallback without Tauri runtime
    } finally {
      setSettingsLoaded(true);
    }
  }, []);

  useEffect(() => {
    void refreshState();
    void appIsFullscreen()
      .then((fs) => setIsFullscreen(fs))
      .catch(() => {});

    const unlistenText = listen<{ text: string; translated?: string }>("main:load-text", (ev) => {
      if (ev.payload.text !== undefined) setSourceText(ev.payload.text);
      if (ev.payload.translated !== undefined) setTranslatedText(ev.payload.translated);
    });
    const unlistenWarmup = listen<WarmupStatus>("litert:warmup", (ev) => {
      setWarmup(ev.payload);
    });
    const unlistenFullscreen = listen<boolean>("main:fullscreen", (ev) => {
      setIsFullscreen(Boolean(ev.payload));
    });
    return () => {
      void unlistenText.then((fn) => fn());
      void unlistenWarmup.then((fn) => fn());
      void unlistenFullscreen.then((fn) => fn());
    };
  }, [refreshState]);

  const handleConfirmWelcome = async (lang: UiLanguage) => {
    setUiLang(lang);
    const nextTarget = lang === "en" ? "en" : "zh-CN";
    setTargetLang(nextTarget);
    if (sourceLang === nextTarget) {
      setSourceLang("auto");
    }
    try {
      await setUiLanguage({
        language: lang,
        completeOnboarding: true,
        updateDefaultTarget: true,
      });
    } catch {
      // Browser preview fallback
    }
    setWelcomeForced(false);
    setSettings((prev) =>
      prev
        ? {
            ...prev,
            ui_language: lang,
            onboarding_completed: true,
            default_target_lang: nextTarget,
          }
        : prev,
    );
    void refreshState();
  };

  const handleUiLanguageChange = async (lang: UiLanguage) => {
    setUiLang(lang);
    const nextTarget = lang === "en" ? "en" : "zh-CN";
    setTargetLang(nextTarget);
    if (sourceLang === nextTarget) {
      setSourceLang("auto");
    }
    try {
      await setUiLanguage({
        language: lang,
        completeOnboarding: true,
        updateDefaultTarget: true,
      });
    } catch {
      // Browser preview fallback
    }
    setSettings((prev) =>
      prev
        ? {
            ...prev,
            ui_language: lang,
            onboarding_completed: true,
            default_target_lang: nextTarget,
          }
        : prev,
    );
  };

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
            setErrorBanner(`${ev.payload.message} (${ev.payload.suggestion})`);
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
  const activeModeInfo = modes.find((item) => item.id === mode) ?? modes[0];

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
  for (const item of litertModels) {
    addOpt("litert", item.id, `LiteRT · ${item.id}`);
  }
  if (litertModels.length === 0) {
    addOpt("litert", "gemma-4-E2B-it.litertlm", `LiteRT · Gemma 4 E2B (${m.builtinSuffix})`);
  }
  for (const item of ollamaModels) {
    addOpt("ollama", item.id, `Ollama · ${item.id}`);
  }
  for (const p of cloudProfiles) {
    if (p.verified && p.has_key) {
      const displayName = localizeCloudProviderName(p.id, p.name, uiLang);
      addOpt(p.id, p.model, `${displayName} · ${p.model}`);
    }
  }
  if (canHubStatus?.available) {
    const autoLabel = uiLang === "en" ? "CAN RELATE · Auto Route" : "CAN RELATE · 自动路由";
    addOpt("can_relate", "can-relate-auto", autoLabel);
    for (const item of canHubStatus.models) {
      if (item.id !== "can-relate-auto" && item.id !== "can-hub-auto") {
        addOpt("can_relate", item.id, `CAN RELATE · ${item.id}`);
      }
    }
  }
  const fallbackLabel =
    providerId === "can_relate" || providerId === "can_hub"
      ? modelId === "can-relate-auto" || modelId === "can-hub-auto"
        ? uiLang === "en"
          ? "CAN RELATE · Auto Route"
          : "CAN RELATE · 自动路由"
        : `CAN RELATE · ${modelId}`
      : `${providerId} · ${modelId}`;
  addOpt(providerId, modelId, fallbackLabel);

  const isMac =
    typeof navigator !== "undefined" &&
    /Mac/i.test(navigator.platform || navigator.userAgent);

  useEffect(() => {
    if (isMac) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "F11") {
        e.preventDefault();
        void appToggleFullscreen()
          .then((next) => setIsFullscreen(next))
          .catch(() => {});
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isMac]);
  const snipShortcut = isMac ? "⌘⇧S" : "Ctrl+Alt+S";
  const formatShortcut = (sc?: string) => {
    if (!sc || !isMac) return sc;
    return sc
      .replace(/Command\+/gi, "⌘")
      .replace(/Shift\+/gi, "⇧")
      .replace(/Alt\+|Option\+/gi, "⌥")
      .replace(/Control\+|Ctrl\+/gi, "⌃");
  };

  const showWelcome =
    settingsLoaded && (welcomeForced || (settings !== null && !settings.onboarding_completed));

  return (
    <div
      className="cans-shell"
      data-macos={isMac ? "true" : undefined}
      data-fullscreen={isFullscreen ? "true" : undefined}
    >
      <header
        className="cans-titlebar"
        data-macos={isMac ? "true" : undefined}
        data-fullscreen={isFullscreen ? "true" : undefined}
        data-tauri-drag-region
        onDoubleClick={(e) => {
          if (isMac && isFullscreen) return;
          if (
            e.target === e.currentTarget ||
            (e.target as HTMLElement)?.classList?.contains("cans-titlebar")
          ) {
            void appToggleMaximize();
          }
        }}
      >
        {!showWelcome && <span data-tauri-drag-region className="cans-wordmark">CAN TRANSLATE</span>}
        <div className="cans-header-actions">
          {!showWelcome && (
            <>
              <button
                className="cans-icon-btn"
                title={m.snipTitle(snipShortcut)}
                onClick={() => {
                  setErrorBanner(null);
                  void startScreenshotSnip().catch((err) => {
                    setErrorBanner(String(err));
                  });
                }}
              >
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <path d="M4 8V6a2 2 0 0 1 2-2h2" />
                  <path d="M16 4h2a2 2 0 0 1 2 2v2" />
                  <path d="M20 16v2a2 2 0 0 1-2 2h-2" />
                  <path d="M8 20H6a2 2 0 0 1-2-2v-2" />
                  <rect x="8" y="9" width="8" height="6" rx="1" />
                </svg>
                {m.snipBtn}
              </button>
              <button
                className="cans-icon-btn"
                title={m.liveTitle}
                onClick={() => void openSubtitleWindow()}
              >
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <rect x="9" y="2" width="6" height="11" rx="3" />
                  <path d="M5 10a7 7 0 0 0 14 0" />
                  <line x1="12" y1="17" x2="12" y2="21" />
                  <line x1="8" y1="21" x2="16" y2="21" />
                </svg>
                {m.liveBtn}
              </button>
              <button
                className="cans-icon-btn"
                title={
                  settings?.shortcut_registered
                    ? m.miniTitleRegistered(formatShortcut(settings.shortcut) || settings.shortcut)
                    : m.miniTitleConflict(settings?.shortcut_error || m.checkConflict)
                }
                onClick={() => void switchToQuickFromMain(sourceText.trim() || undefined)}
              >
                <span
                  className={`cans-dot ${settings?.shortcut_registered ? "" : "offline"}`}
                  style={{ display: "inline-block" }}
                />
                {m.miniBtn}
                {settings ? ` (${formatShortcut(settings.shortcut)})` : ""}
              </button>
              <button className="cans-icon-btn" onClick={() => openSettingsTab("general")}>
                {m.settingsBtn}
              </button>
            </>
          )}

          <button
            className="cans-icon-btn cans-fullscreen-btn"
            style={isMac ? undefined : { padding: "6px 8px" }}
            title={isFullscreen ? m.exitFullscreen(isMac) : m.enterFullscreen(isMac)}
            aria-label={isFullscreen ? m.exitFullscreen(isMac) : m.enterFullscreen(isMac)}
            onClick={() => {
              void appToggleFullscreen()
                .then((next) => setIsFullscreen(next))
                .catch(() => {});
            }}
          >
            {isFullscreen ? (
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                <polyline points="4 14 10 14 10 20" />
                <polyline points="20 10 14 10 14 4" />
                <line x1="14" y1="10" x2="21" y2="3" />
                <line x1="3" y1="21" x2="10" y2="14" />
              </svg>
            ) : (
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                <polyline points="15 3 21 3 21 9" />
                <polyline points="9 21 3 21 3 15" />
                <line x1="21" y1="3" x2="14" y2="10" />
                <line x1="3" y1="21" x2="10" y2="14" />
              </svg>
            )}
          </button>

          {!isMac && (
            <div className="cans-window-controls">
              <button title={m.minimize} onClick={() => void appMinimize()}>
                &#x2013;
              </button>
              <button title={m.maximize} onClick={() => void appToggleMaximize()}>
                &#x25A1;
              </button>
              <button className="close" title={m.close} onClick={() => void appClose()}>
                &#x2715;
              </button>
            </div>
          )}
        </div>
      </header>

      {!settingsLoaded ? (
        <main className="cans-welcome-wrap" />
      ) : showWelcome ? (
        <WelcomeView
          initialLanguage={uiLang}
          onPreviewLanguage={(lang) => setUiLang(lang)}
          onConfirm={handleConfirmWelcome}
        />
      ) : (
        <main className="cans-main">
          <div className="cans-lang-bar">
            <select
              className="cans-select"
              value={sourceLang}
              onChange={(e) => setSourceLang(e.target.value)}
            >
              {languages.map((l) => (
                <option key={l.code} value={l.code}>
                  {l.label}
                  {l.code === "auto" && detectedLabel ? ` (${detectedLabel})` : ""}
                </option>
              ))}
            </select>

            <button
              className="cans-swap-btn"
              title={m.swapTitle}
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
              {languages
                .filter((l) => l.code !== "auto")
                .map((l) => (
                  <option key={l.code} value={l.code}>
                    {l.label}
                  </option>
                ))}
            </select>
          </div>

          {errorBanner && (
            <div className="cans-status-banner">
              <span>{errorBanner}</span>
              <button className="cans-icon-btn" onClick={() => setSettingsOpen(true)}>
                {m.checkSettingsBtn}
              </button>
            </div>
          )}

          <section className="cans-panes">
            <div className="cans-pane">
              <div className="cans-pane-head">
                <span>{m.sourceHeader}</span>
                <span>{m.charsCount(sourceText.length)}</span>
              </div>
              <textarea
                className="cans-textarea"
                placeholder={m.sourcePlaceholder(isMac)}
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
                  {m.pasteBtn}
                </button>
                <button
                  className="cans-icon-btn"
                  onClick={() => {
                    setSourceText("");
                    setTranslatedText("");
                    setErrorBanner(null);
                  }}
                >
                  {m.clearBtn}
                </button>
              </div>
            </div>

            <div className="cans-pane">
              <div className="cans-pane-head">
                <span>{m.targetHeader}</span>
                <span>
                  {durationMs !== null
                    ? durationMs === 0
                      ? m.cachedHit
                      : `${durationMs} ms`
                    : ""}
                </span>
              </div>
              <textarea
                className="cans-textarea"
                placeholder={translating ? m.streamingPlaceholder : m.targetPlaceholder}
                value={translatedText}
                onChange={(e) => setTranslatedText(e.target.value)}
              />
              <div className="cans-pane-foot">
                <span style={{ fontSize: 12 }}>
                  {translating ? m.streamingFoot : m.protectedFoot}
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
                  {copied ? m.copiedBtn : m.copyBtn}
                </button>
              </div>
            </div>
          </section>

          <footer className="cans-bottom-bar">
            <div className="cans-controls-left">
              <label
                style={{
                  display: "flex",
                  alignItems: "center",
                  gap: 6,
                  fontSize: 12,
                  color: "var(--p-cans-muted)",
                }}
                title={activeModeInfo.desc}
              >
                <span>{m.styleLabel}</span>
                <select
                  className="cans-select"
                  style={{ padding: "5px 10px", fontSize: 12 }}
                  value={mode}
                  title={activeModeInfo.desc}
                  onChange={(e) => {
                    void persistSelection(providerId, modelId, e.target.value as TranslationMode);
                  }}
                >
                  {modes.map((item) => (
                    <option key={item.id} value={item.id} title={item.desc}>
                      {item.label}
                    </option>
                  ))}
                </select>
              </label>

              <span
                className="cans-pill"
                title={
                  providerId === "litert" && warmup
                    ? warmup.status === "ready" && warmup.duration_ms !== undefined && warmup.duration_ms !== null
                      ? m.warmupReadyDetail(warmup.duration_ms)
                      : warmup.status === "warming"
                        ? m.warmupWarming
                        : warmup.detail || m.enginePillTitle
                    : m.enginePillTitle
                }
                onClick={() =>
                  openSettingsTab(
                    providerId === "litert" || providerId === "ollama" ? "models" : "providers",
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
                    ? m.warmupWarming
                    : warmup?.status === "ready"
                      ? m.warmupReady
                      : warmup?.status === "error"
                        ? m.warmupError
                        : isOnline
                          ? m.statusReady
                          : m.statusOffline
                  : isOnline
                    ? m.statusReady
                    : m.statusOffline}
              </span>

              <select
                className="cans-select"
                style={{ padding: "5px 10px", fontSize: 12, maxWidth: 280 }}
                value={`${providerId}::${modelId}`}
                title={m.engineSelectTitle}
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
                title={m.liveTypingTitle}
              >
                <input
                  type="checkbox"
                  checked={liveTyping}
                  onChange={(e) => setLiveTyping(e.target.checked)}
                />
                {m.liveTypingLabel}
              </label>
              {translating ? (
                <button className="cans-btn cans-btn-danger" onClick={() => void handleCancel()}>
                  {m.cancelBtn}
                </button>
              ) : (
                <button
                  className="cans-btn cans-btn-primary"
                  disabled={!sourceText.trim()}
                  onClick={() => void handleTranslate()}
                >
                  {m.translateBtn}
                </button>
              )}
            </div>
          </footer>
        </main>
      )}

      <SettingsModal
        open={settingsOpen}
        initialTab={settingsInitialTab}
        uiLang={uiLang}
        onUiLanguageChange={handleUiLanguageChange}
        onOpenWelcome={() => {
          setSettingsOpen(false);
          setWelcomeForced(true);
        }}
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
