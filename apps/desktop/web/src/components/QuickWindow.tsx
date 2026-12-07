import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { getLanguageOptions, getMessages, useSyncedUiLanguage } from "../i18n";
import {
  cancelTranslation,
  getSettingsSnapshot,
  openMainFromQuick,
  openSubtitleWindow,
  quickHide,
  quickSetPinned,
  replaceSelectionText,
  startScreenshotSnip,
  startTranslation,
} from "../tauri";
import type { QuickPayload } from "../types";

export function QuickWindow() {
  const [uiLang] = useSyncedUiLanguage();
  const q = getMessages(uiLang).quick;
  const languages = getLanguageOptions(uiLang);
  const isMac =
    typeof navigator !== "undefined" &&
    /Mac/i.test(navigator.platform || navigator.userAgent);

  const [sourceText, setSourceText] = useState("");
  const [captureMode, setCaptureMode] = useState<string>("manual");
  const [translatedText, setTranslatedText] = useState("");
  const [targetLang, setTargetLang] = useState(() => (uiLang === "en" ? "en" : "zh-CN"));
  const [modelLabel, setModelLabel] = useState("gemma-4-E2B-it.litertlm");
  const [pinned, setPinned] = useState(false);
  const [translating, setTranslating] = useState(false);
  const [copied, setCopied] = useState(false);
  const [errorMsg, setErrorMsg] = useState("");
  const activeReqRef = useRef<string | null>(null);
  const inputRef = useRef<HTMLTextAreaElement | null>(null);
  const userChangedTargetRef = useRef(false);

  useEffect(() => {
    if (!userChangedTargetRef.current) {
      setTargetLang(uiLang === "en" ? "en" : "zh-CN");
    }
  }, [uiLang]);

  const runQuickTranslate = async (text: string, toLang: string) => {
    if (!text.trim()) return;
    if (activeReqRef.current) {
      await cancelTranslation(activeReqRef.current).catch(() => {});
      activeReqRef.current = null;
    }

    setTranslating(true);
    setTranslatedText("");
    setErrorMsg("");

    try {
      const settings = await getSettingsSnapshot();
      setModelLabel(settings.default_model);
      const reqId = await startTranslation(
        {
          sourceText: text,
          sourceLanguage: "auto",
          targetLanguage: toLang,
          mode: settings.default_mode || "faithful",
          providerId: settings.default_provider,
          modelId: settings.default_model,
        },
        (ev) => {
          if (ev.event === "token") {
            setTranslatedText((prev) => prev + ev.payload);
          } else if (ev.event === "completed") {
            setTranslatedText(ev.payload.translated_text);
            setTranslating(false);
            activeReqRef.current = null;
          } else if (ev.event === "failed") {
            setErrorMsg(`${ev.payload.message} (${ev.payload.suggestion})`);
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
      setErrorMsg(String(err));
      setTranslating(false);
    }
  };

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        void quickHide();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  useEffect(() => {
    const unlistenPromise = listen<QuickPayload>("quick-translate:open", (event) => {
      const payload = event.payload;
      setSourceText(payload.text);
      setCaptureMode(payload.capture_mode);
      setErrorMsg("");
      setTimeout(() => inputRef.current?.focus(), 30);
      if (payload.text.trim()) {
        void runQuickTranslate(payload.text, targetLang);
      } else {
        setTranslatedText("");
      }
    });
    return () => {
      void unlistenPromise.then((fn) => fn());
    };
  }, [targetLang]);

  return (
    <div
      className="cans-quick"
      style={{
        height: "100vh",
        display: "flex",
        flexDirection: "column",
        padding: 12,
        gap: 10,
        background: "var(--p-cans-paper)",
        border: "1px solid var(--p-cans-border)",
        borderRadius: 12,
        overflow: "hidden",
      }}
    >
      {/* Gemini-style companion header (draggable) */}
      <div
        className="cans-quick-bar"
        data-tauri-drag-region
        style={
          {
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 8,
            WebkitAppRegion: "drag",
          } as React.CSSProperties
        }
      >
        <div style={{ display: "flex", alignItems: "center", gap: 8, pointerEvents: "none" }}>
          <strong style={{ fontSize: 13, letterSpacing: -0.3 }}>CAN</strong>
          <span className="cans-pill" style={{ fontSize: 11, padding: "2px 8px" }}>
            {captureMode === "selection"
              ? q.modeSelection
              : captureMode === "clipboard"
                ? q.modeClipboard
                : q.modeManual}{" "}
            · {modelLabel.replace(".litertlm", "")}
          </span>
        </div>

        <div
          style={
            {
              display: "flex",
              alignItems: "center",
              gap: 4,
              WebkitAppRegion: "no-drag",
            } as React.CSSProperties
          }
        >
          <select
            className="cans-select"
            style={{ padding: "3px 8px", fontSize: 12 }}
            value={targetLang}
            onChange={(e) => {
              const next = e.target.value;
              userChangedTargetRef.current = true;
              setTargetLang(next);
              if (sourceText.trim()) void runQuickTranslate(sourceText, next);
            }}
          >
            {languages
              .filter((l) => l.code !== "auto")
              .map((l) => (
                <option key={l.code} value={l.code}>
                  → {l.label}
                </option>
              ))}
          </select>

          <button
            className="cans-icon-btn"
            style={{ padding: "4px 8px", fontSize: 12 }}
            title={q.snipTitle(isMac)}
            onClick={() => void startScreenshotSnip()}
          >
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M4 8V6a2 2 0 0 1 2-2h2" />
              <path d="M16 4h2a2 2 0 0 1 2 2v2" />
              <path d="M20 16v2a2 2 0 0 1-2 2h-2" />
              <path d="M8 20H6a2 2 0 0 1-2-2v-2" />
              <rect x="8" y="9" width="8" height="6" rx="1" />
            </svg>
          </button>

          <button
            className="cans-icon-btn"
            style={{ padding: "4px 8px", fontSize: 12 }}
            title={q.subtitleTitle}
            onClick={() => void openSubtitleWindow()}
          >
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <rect x="9" y="2" width="6" height="11" rx="3" />
              <path d="M5 10a7 7 0 0 0 14 0" />
              <line x1="12" y1="17" x2="12" y2="21" />
            </svg>
          </button>

          <button
            className="cans-icon-btn"
            style={{
              padding: "4px 8px",
              fontSize: 12,
              background: pinned ? "var(--p-cans-soft)" : undefined,
              color: pinned ? "var(--p-cans-ink)" : undefined,
            }}
            title={pinned ? q.pinnedTitle : q.unpinnedTitle}
            onClick={async () => {
              const next = !pinned;
              setPinned(next);
              await quickSetPinned(next);
            }}
          >
            {pinned ? q.pinnedLabel : "📌"}
          </button>

          <button
            className="cans-icon-btn"
            style={{ padding: "4px 8px", fontSize: 12 }}
            title={q.expandTitle}
            onClick={() => void openMainFromQuick(sourceText, translatedText)}
          >
            {q.expandLabel}
          </button>

          <button
            className="cans-icon-btn"
            style={{ padding: "4px 7px", fontSize: 12 }}
            title={q.hideTitle}
            onClick={() => void quickHide()}
          >
            ✕
          </button>
        </div>
      </div>

      {/* Inline Gemini-style prompt/input box */}
      <div
        style={{
          display: "flex",
          gap: 8,
          alignItems: "flex-end",
          background: "var(--p-cans-canvas)",
          borderRadius: 12,
          padding: "8px 10px",
          border: "1px solid var(--p-cans-border)",
        }}
      >
        <textarea
          ref={inputRef}
          rows={2}
          value={sourceText}
          onChange={(e) => setSourceText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              void runQuickTranslate(sourceText, targetLang);
            }
          }}
          placeholder={q.inputPlaceholder}
          style={{
            flex: 1,
            border: "none",
            outline: "none",
            resize: "none",
            background: "transparent",
            fontSize: 13,
            lineHeight: 1.45,
          }}
        />
        {translating ? (
          <button
            className="cans-btn cans-btn-danger"
            style={{ padding: "6px 12px", fontSize: 12 }}
            onClick={async () => {
              if (activeReqRef.current) await cancelTranslation(activeReqRef.current);
            }}
          >
            {q.stopBtn}
          </button>
        ) : (
          <button
            className="cans-btn cans-btn-primary"
            style={{ padding: "6px 12px", fontSize: 12 }}
            disabled={!sourceText.trim()}
            onClick={() => void runQuickTranslate(sourceText, targetLang)}
          >
            {q.translateBtn}
          </button>
        )}
      </div>

      {/* Streaming result area */}
      <div
        style={{
          flex: 1,
          minHeight: 0,
          display: "flex",
          flexDirection: "column",
        }}
      >
        {errorMsg ? (
          <div className="cans-status-banner" style={{ fontSize: 12 }}>
            {errorMsg}
          </div>
        ) : (
          <textarea
            className="cans-quick-dst"
            value={translatedText}
            onChange={(e) => setTranslatedText(e.target.value)}
            placeholder={translating ? q.streamingPlaceholder : q.targetPlaceholder}
            style={{
              flex: 1,
              width: "100%",
              border: "1px solid var(--p-cans-border)",
              borderRadius: 10,
              padding: 10,
              resize: "none",
              background: "#fff",
              fontSize: 14,
              lineHeight: 1.55,
            }}
          />
        )}
      </div>

      {/* Bottom quick actions */}
      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
        <span style={{ fontSize: 11, color: "var(--p-cans-muted)" }}>
          {pinned ? q.footerPinned : q.footerAutoHide}
        </span>
        <div style={{ display: "flex", gap: 6 }}>
          <button
            className="cans-btn cans-btn-soft"
            style={{ padding: "5px 11px", fontSize: 12 }}
            disabled={!translatedText}
            onClick={async () => {
              await navigator.clipboard.writeText(translatedText);
              setCopied(true);
              setTimeout(() => setCopied(false), 1200);
            }}
          >
            {copied ? q.copiedBtn : q.copyBtn}
          </button>
          <button
            className="cans-btn cans-btn-primary"
            style={{ padding: "5px 11px", fontSize: 12 }}
            disabled={!translatedText}
            onClick={async () => {
              await replaceSelectionText(translatedText);
            }}
          >
            {q.replaceBtn}
          </button>
        </div>
      </div>
    </div>
  );
}
