import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  appClose,
  appMinimize,
  appToggleMaximize,
  cancelTranslation,
  getDeviceAndProviders,
  getSettingsSnapshot,
  LANGUAGES,
  MODES,
  saveGeneralSettings,
  startTranslation,
} from "../tauri";
import type {
  AppSettingsSnapshot,
  ConnectionStatus,
  DeviceCapabilities,
  HistoryRecord,
  TranslationMode,
} from "../types";
import { HistoryDrawer } from "./HistoryDrawer";
import { SettingsModal } from "./SettingsModal";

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
  const [errorBanner, setErrorBanner] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const [device, setDevice] = useState<DeviceCapabilities | null>(null);
  const [providers, setProviders] = useState<ConnectionStatus[]>([]);
  const [settings, setSettings] = useState<AppSettingsSnapshot | null>(null);

  const [historyOpen, setHistoryOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);

  const activeReqRef = useRef<string | null>(null);

  const refreshState = useCallback(async () => {
    try {
      const [info, snap] = await Promise.all([
        getDeviceAndProviders(),
        getSettingsSnapshot(),
      ]);
      setDevice(info.device);
      setProviders(info.providers);
      setSettings(snap);
      setProviderId(snap.default_provider);
      setModelId(snap.default_model);
      setMode(snap.default_mode);
    } catch {
      // Browser preview fallback without Tauri runtime
    }
  }, []);

  useEffect(() => {
    void refreshState();
    const unlisten = listen<{ text: string }>("main:load-text", (ev) => {
      setSourceText(ev.payload.text);
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, [refreshState]);

  const handleTranslate = async () => {
    if (!sourceText.trim() || translating) return;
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
  };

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

  return (
    <div className="cans-shell">
      <header className="cans-titlebar">
        <span className="cans-wordmark">CAN TRANSLATE</span>
        <div className="cans-header-actions">
          <button className="cans-icon-btn" onClick={() => setHistoryOpen(true)}>
            历史记录
          </button>
          <button className="cans-icon-btn" onClick={() => setSettingsOpen(true)}>
            设置
          </button>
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
              <span>{durationMs !== null ? `${durationMs} ms` : ""}</span>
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
            <select
              className="cans-select"
              value={mode}
              onChange={(e) => setMode(e.target.value as TranslationMode)}
            >
              {MODES.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.label}
                </option>
              ))}
            </select>

            <span className="cans-pill" onClick={() => setSettingsOpen(true)} style={{ cursor: "pointer" }}>
              <span className={`cans-dot ${isOnline ? "" : "offline"}`} />
              {providerId}: {modelId}
            </span>

            <select
              className="cans-select"
              style={{ padding: "5px 10px", fontSize: 12 }}
              value={modelId}
              onChange={async (e) => {
                const next = e.target.value;
                const nextProv = next.endsWith(".litertlm") ? "litert" : providerId;
                setProviderId(nextProv);
                setModelId(next);
                if (settings) {
                  await saveGeneralSettings({
                    defaultProvider: nextProv,
                    defaultModel: next,
                    defaultMode: mode,
                    ollamaUrl: settings.ollama_url,
                    historyEnabled: settings.history_enabled,
                  });
                }
              }}
            >
              <option value="gemma-4-E2B-it.litertlm">Gemma 4 E2B (内置推荐)</option>
              <option value="gemma-4-E4B-it.litertlm">Gemma 4 E4B (高质学术)</option>
              {modelId !== "gemma-4-E2B-it.litertlm" &&
                modelId !== "gemma-4-E4B-it.litertlm" && (
                  <option value={modelId}>{modelId}</option>
                )}
            </select>
          </div>

          <div className="cans-controls-right">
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

      <HistoryDrawer
        open={historyOpen}
        onClose={() => setHistoryOpen(false)}
        onSelect={(item: HistoryRecord) => {
          setSourceText(item.source_text);
          setTranslatedText(item.translated_text);
        }}
      />

      <SettingsModal
        open={settingsOpen}
        onClose={() => setSettingsOpen(false)}
        device={device}
        providers={providers}
        settings={settings}
        onRefresh={refreshState}
      />
    </div>
  );
}
