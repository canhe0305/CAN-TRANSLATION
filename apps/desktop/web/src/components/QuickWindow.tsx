import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import {
  cancelTranslation,
  getSettingsSnapshot,
  LANGUAGES,
  openMainFromQuick,
  quickHide,
  quickSetPinned,
  replaceSelectionText,
  startTranslation,
} from "../tauri";
import type { QuickPayload } from "../types";

export function QuickWindow() {
  const [sourceText, setSourceText] = useState("");
  const [captureMode, setCaptureMode] = useState<string>("selection");
  const [translatedText, setTranslatedText] = useState("");
  const [targetLang, setTargetLang] = useState("zh-CN");
  const [modelLabel, setModelLabel] = useState("gemma-4-E2B-it.litertlm");
  const [pinned, setPinned] = useState(false);
  const [translating, setTranslating] = useState(false);
  const [errorMsg, setErrorMsg] = useState("");
  const activeReqRef = useRef<string | null>(null);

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
            setErrorMsg(`${ev.payload.message}（${ev.payload.suggestion}）`);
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
    const unlistenPromise = listen<QuickPayload>("quick-translate:open", (event) => {
      const payload = event.payload;
      setSourceText(payload.text);
      setCaptureMode(payload.capture_mode);
      void runQuickTranslate(payload.text, targetLang);
    });
    return () => {
      void unlistenPromise.then((fn) => fn());
    };
  }, [targetLang]);

  return (
    <div className="cans-quick">
      <div className="cans-quick-bar">
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <strong style={{ fontSize: 13 }}>CAN Quick</strong>
          <span className="cans-pill" style={{ fontSize: 11 }}>
            {captureMode === "selection" ? "划词" : captureMode === "clipboard" ? "剪贴板" : "手动"} · {modelLabel}
          </span>
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: 4 }}>
          <select
            className="cans-select"
            style={{ padding: "3px 8px", fontSize: 12 }}
            value={targetLang}
            onChange={(e) => {
              const next = e.target.value;
              setTargetLang(next);
              if (sourceText.trim()) void runQuickTranslate(sourceText, next);
            }}
          >
            {LANGUAGES.filter((l) => l.code !== "auto").map((l) => (
              <option key={l.code} value={l.code}>
                {l.label}
              </option>
            ))}
          </select>
          <button
            className="cans-icon-btn"
            style={{ padding: "4px 8px", fontSize: 12 }}
            onClick={async () => {
              const next = !pinned;
              setPinned(next);
              await quickSetPinned(next);
            }}
          >
            {pinned ? "已固定" : "固定"}
          </button>
          <button
            className="cans-icon-btn"
            style={{ padding: "4px 8px", fontSize: 12 }}
            onClick={() => void quickHide()}
          >
            关闭
          </button>
        </div>
      </div>

      <div className="cans-quick-box">
        <div className="cans-quick-src">{sourceText || "等待选中文字或剪贴板输入..."}</div>
        {errorMsg ? (
          <div className="cans-status-banner" style={{ fontSize: 12 }}>
            {errorMsg}
          </div>
        ) : (
          <textarea
            className="cans-quick-dst"
            value={translatedText}
            onChange={(e) => setTranslatedText(e.target.value)}
            placeholder={translating ? "正在翻译..." : "译文将在此实时显示"}
          />
        )}
      </div>

      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
        <div style={{ display: "flex", gap: 6 }}>
          {translating ? (
            <button
              className="cans-btn cans-btn-danger"
              style={{ padding: "6px 12px", fontSize: 12 }}
              onClick={async () => {
                if (activeReqRef.current) await cancelTranslation(activeReqRef.current);
              }}
            >
              取消
            </button>
          ) : (
            <button
              className="cans-btn cans-btn-soft"
              style={{ padding: "6px 12px", fontSize: 12 }}
              onClick={() => void runQuickTranslate(sourceText, targetLang)}
            >
              重译
            </button>
          )}
          <button
            className="cans-btn cans-btn-soft"
            style={{ padding: "6px 12px", fontSize: 12 }}
            disabled={!translatedText}
            onClick={() => void navigator.clipboard.writeText(translatedText)}
          >
            复制
          </button>
          <button
            className="cans-btn cans-btn-primary"
            style={{ padding: "6px 12px", fontSize: 12 }}
            disabled={!translatedText}
            onClick={async () => {
              await replaceSelectionText(translatedText);
            }}
          >
            替换
          </button>
        </div>
        <button
          className="cans-icon-btn"
          style={{ fontSize: 12 }}
          onClick={() => void openMainFromQuick()}
        >
          打开主窗口
        </button>
      </div>
    </div>
  );
}
