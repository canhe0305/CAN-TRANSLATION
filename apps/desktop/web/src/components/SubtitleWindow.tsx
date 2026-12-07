import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { getLanguageOptions, getMessages, useSyncedUiLanguage } from "../i18n";
import {
  getAudioWarmupReady,
  startLiveInterpret,
  stopLiveInterpret,
  subtitleHide,
} from "../tauri";
import type { SubtitleSegment } from "../types";

export function SubtitleWindow() {
  const [uiLang] = useSyncedUiLanguage();
  const sub = getMessages(uiLang).subtitle;
  const languages = getLanguageOptions(uiLang);

  const [running, setRunning] = useState(false);
  const [processing, setProcessing] = useState(false);
  const [audioReady, setAudioReady] = useState(false);
  const [source, setSource] = useState<"loopback" | "mic">("loopback");
  const [sourceLang, setSourceLang] = useState(() => (uiLang === "en" ? "auto" : "en"));
  const [targetLang, setTargetLang] = useState(() => (uiLang === "en" ? "en" : "zh-CN"));
  const [bilingual, setBilingual] = useState(true);
  const [fontSize, setFontSize] = useState<number>(() => {
    const saved = Number(localStorage.getItem("can_subtitle_font_size"));
    return Number.isFinite(saved) && saved >= 12 && saved <= 34 ? saved : 17;
  });
  const [level, setLevel] = useState(0);
  const [segments, setSegments] = useState<SubtitleSegment[]>([]);
  const [errorMsg, setErrorMsg] = useState("");
  const [copied, setCopied] = useState(false);
  const bottomRef = useRef<HTMLDivElement | null>(null);
  const userChangedLangRef = useRef(false);

  useEffect(() => {
    if (!running && !userChangedLangRef.current) {
      setSourceLang(uiLang === "en" ? "auto" : "en");
      setTargetLang(uiLang === "en" ? "en" : "zh-CN");
    }
  }, [uiLang, running]);

  const adjustFontSize = (delta: number) => {
    setFontSize((prev) => {
      const next = Math.max(12, Math.min(34, prev + delta));
      localStorage.setItem("can_subtitle_font_size", String(next));
      return next;
    });
  };

  useEffect(() => {
    void getAudioWarmupReady().then(setAudioReady).catch(() => {});
    const u0 = listen<{ status: string }>("litert:audio-warmup", (ev) => {
      if (ev.payload.status === "ready") setAudioReady(true);
      if (ev.payload.status === "warming") setAudioReady(false);
    });
    const u1 = listen<{ running: boolean }>("subtitle:state", (ev) => {
      setRunning(Boolean(ev.payload.running));
      if (!ev.payload.running) {
        setLevel(0);
        setProcessing(false);
      }
    });
    const u2 = listen<number>("subtitle:level", (ev) => {
      setLevel(ev.payload);
    });
    const u3 = listen<boolean>("subtitle:processing", (ev) => {
      setProcessing(ev.payload);
    });
    const u4 = listen<SubtitleSegment>("subtitle:segment", (ev) => {
      const seg = ev.payload;
      setSegments((prev) => {
        const idx = prev.findIndex((p) => p.id === seg.id);
        if (idx >= 0) {
          const next = [...prev];
          next[idx] = seg;
          return next;
        }
        return [...prev.slice(-49), seg];
      });
      setErrorMsg("");
    });
    const u5 = listen<string>("subtitle:error", (ev) => {
      setErrorMsg(ev.payload);
    });
    return () => {
      void u0.then((f) => f());
      void u1.then((f) => f());
      void u2.then((f) => f());
      void u3.then((f) => f());
      void u4.then((f) => f());
      void u5.then((f) => f());
    };
  }, []);

  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [segments]);

  const handleToggle = async () => {
    setErrorMsg("");
    if (running) {
      await stopLiveInterpret();
    } else {
      try {
        await startLiveInterpret(source, sourceLang, targetLang, bilingual);
      } catch (err) {
        setErrorMsg(String(err));
      }
    }
  };

  const handleExportCopy = async () => {
    const text = segments
      .map((s) =>
        s.source_text && s.translated_text
          ? `[${s.timestamp}] ${s.source_text}\n→ ${s.translated_text}`
          : `[${s.timestamp}] ${s.translated_text || s.source_text}`,
      )
      .join("\n\n");
    if (!text) return;
    await navigator.clipboard.writeText(text);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };

  const selectStyle: React.CSSProperties = {
    background: "#272a2e",
    color: "#f4f6f4",
    border: "1px solid rgba(255,255,255,0.14)",
    borderRadius: 6,
    padding: "3px 6px",
    fontSize: 12,
  };

  const subtleBtnStyle: React.CSSProperties = {
    background: "rgba(255,255,255,0.1)",
    color: "#f4f6f4",
    border: "none",
    borderRadius: 6,
    padding: "4px 7px",
    fontSize: 12,
    cursor: "pointer",
  };

  return (
    <div
      style={{
        height: "100vh",
        display: "flex",
        flexDirection: "column",
        background: "rgba(18, 20, 22, 0.94)",
        color: "#f4f6f4",
        fontFamily: "var(--p-cans-font, system-ui, sans-serif)",
        border: "1px solid rgba(255,255,255,0.12)",
        borderRadius: 12,
        overflow: "hidden",
      }}
    >
      <div
        data-tauri-drag-region
        style={
          {
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            padding: "7px 12px",
            borderBottom: "1px solid rgba(255,255,255,0.08)",
            gap: 6,
            flexWrap: "wrap",
            WebkitAppRegion: "drag",
          } as React.CSSProperties
        }
      >
        <div style={{ display: "flex", alignItems: "center", gap: 8, pointerEvents: "none" }}>
          <span
            style={{
              width: 8,
              height: 8,
              borderRadius: "50%",
              background: running ? "#22c55e" : "#71717a",
              boxShadow: running ? "0 0 8px #22c55e" : "none",
            }}
          />
          <strong style={{ fontSize: 13 }}>{sub.title}</strong>
          <div
            style={{
              width: 44,
              height: 6,
              borderRadius: 99,
              background: "rgba(255,255,255,0.12)",
              overflow: "hidden",
            }}
            title={sub.levelTitle}
          >
            <div
              style={{
                width: `${Math.round(level * 100)}%`,
                height: "100%",
                background: "#22c55e",
                transition: "width 80ms linear",
              }}
            />
          </div>
          {processing ? (
            <span style={{ fontSize: 11, color: "#a3e635" }}>{sub.interpreting}</span>
          ) : (
            <span style={{ fontSize: 11, color: audioReady ? "#86efac" : "#fbbf24" }}>
              {audioReady ? sub.warmed : sub.warming}
            </span>
          )}
        </div>

        <div
          style={
            {
              display: "flex",
              alignItems: "center",
              gap: 5,
              flexWrap: "wrap",
              WebkitAppRegion: "no-drag",
            } as React.CSSProperties
          }
        >
          <select
            value={source}
            disabled={running}
            onChange={(e) => setSource(e.target.value as "loopback" | "mic")}
            style={selectStyle}
            title={sub.sourceTitle}
          >
            <option value="loopback">{sub.sourceSystem}</option>
            <option value="mic">{sub.sourceMic}</option>
          </select>

          <select
            value={sourceLang}
            disabled={running}
            onChange={(e) => {
              userChangedLangRef.current = true;
              setSourceLang(e.target.value);
            }}
            style={selectStyle}
            title={sub.sourceLangTitle}
          >
            {languages.map((l) => (
              <option key={l.code} value={l.code}>
                {sub.sourceLangPrefix}
                {l.label}
              </option>
            ))}
          </select>

          <select
            value={targetLang}
            disabled={running}
            onChange={(e) => {
              userChangedLangRef.current = true;
              setTargetLang(e.target.value);
            }}
            style={selectStyle}
            title={sub.targetLangTitle}
          >
            {languages
              .filter((l) => l.code !== "auto")
              .map((l) => (
                <option key={l.code} value={l.code}>
                  {sub.targetLangPrefix}
                  {l.label}
                </option>
              ))}
          </select>

          <button
            onClick={() => setBilingual((b) => !b)}
            style={{
              ...subtleBtnStyle,
              background: bilingual ? "rgba(34,197,94,0.22)" : "rgba(255,255,255,0.1)",
              color: bilingual ? "#86efac" : "#d4d4d8",
            }}
            title={sub.bilingualTitle}
          >
            {bilingual ? sub.bilingualOn : sub.bilingualOff}
          </button>

          <button
            onClick={() => adjustFontSize(-2)}
            style={subtleBtnStyle}
            title={sub.fontSmallerTitle}
          >
            A-
          </button>
          <span style={{ fontSize: 11, color: "#a1a1aa", minWidth: 26, textAlign: "center" }}>
            {fontSize}
          </span>
          <button
            onClick={() => adjustFontSize(2)}
            style={subtleBtnStyle}
            title={sub.fontLargerTitle}
          >
            A+
          </button>

          <button
            onClick={() => void handleToggle()}
            style={{
              background: running ? "#dc2626" : "#22c55e",
              color: "#fff",
              border: "none",
              borderRadius: 6,
              padding: "4px 10px",
              fontSize: 12,
              fontWeight: 600,
              cursor: "pointer",
            }}
          >
            {running ? sub.stopBtn : sub.startBtn}
          </button>

          <button
            onClick={() => void handleExportCopy()}
            disabled={segments.length === 0}
            style={subtleBtnStyle}
          >
            {copied ? sub.copiedBtn : sub.exportBtn}
          </button>

          <button onClick={() => setSegments([])} style={subtleBtnStyle}>
            {sub.clearBtn}
          </button>

          <button
            onClick={() => void subtitleHide()}
            style={{
              background: "transparent",
              color: "#a1a1aa",
              border: "none",
              fontSize: 14,
              cursor: "pointer",
              padding: "2px 5px",
            }}
            title={sub.closeTitle}
          >
            ✕
          </button>
        </div>
      </div>

      <div
        style={{
          flex: 1,
          overflowY: "auto",
          padding: "10px 16px",
          display: "flex",
          flexDirection: "column",
          gap: 10,
        }}
      >
        {errorMsg && <div style={{ color: "#f87171", fontSize: 12 }}>{errorMsg}</div>}
        {segments.length === 0 ? (
          <div
            style={{
              color: "#a1a1aa",
              fontSize: 13,
              margin: "auto",
              textAlign: "center",
              lineHeight: 1.7,
            }}
          >
            {running ? sub.listeningHint : sub.idleHint}
          </div>
        ) : (
          segments.map((seg) => (
            <div key={seg.id} style={{ lineHeight: 1.45 }}>
              {bilingual && seg.source_text && (
                <div
                  style={{
                    fontSize: Math.max(11, fontSize - 4),
                    color: "#a1a1aa",
                    marginBottom: 2,
                  }}
                >
                  [{seg.timestamp}] {seg.source_text}
                </div>
              )}
              <div style={{ fontSize, fontWeight: 600, color: "#ffffff" }}>
                {seg.translated_text || (
                  <span
                    style={{
                      color: "#a3e635",
                      fontSize: Math.max(12, fontSize - 3),
                      fontWeight: 400,
                    }}
                  >
                    {sub.translatingSegment}
                  </span>
                )}{" "}
                {seg.duration_ms > 0 && (
                  <span style={{ fontSize: 11, fontWeight: 400, color: "#71717a" }}>
                    ({seg.duration_ms} ms)
                  </span>
                )}
              </div>
            </div>
          ))
        )}
        <div ref={bottomRef} />
      </div>
    </div>
  );
}
