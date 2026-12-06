import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import {
  getAudioWarmupReady,
  LANGUAGES,
  startLiveInterpret,
  stopLiveInterpret,
  subtitleHide,
} from "../tauri";
import type { SubtitleSegment } from "../types";

export function SubtitleWindow() {
  const [running, setRunning] = useState(false);
  const [processing, setProcessing] = useState(false);
  const [audioReady, setAudioReady] = useState(false);
  const [source, setSource] = useState<"loopback" | "mic">("loopback");
  const [targetLang, setTargetLang] = useState("zh-CN");
  const [level, setLevel] = useState(0);
  const [segments, setSegments] = useState<SubtitleSegment[]>([]);
  const [errorMsg, setErrorMsg] = useState("");
  const [copied, setCopied] = useState(false);
  const bottomRef = useRef<HTMLDivElement | null>(null);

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
        await startLiveInterpret(source, targetLang);
      } catch (err) {
        setErrorMsg(String(err));
      }
    }
  };

  const handleExportCopy = async () => {
    const text = segments
      .map((s) =>
        s.source_text
          ? `[${s.timestamp}] ${s.source_text}\n→ ${s.translated_text}`
          : `[${s.timestamp}] ${s.translated_text}`,
      )
      .join("\n\n");
    if (!text) return;
    await navigator.clipboard.writeText(text);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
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
      }}
    >
      <div
        data-tauri-drag-region
        style={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          padding: "8px 12px",
          borderBottom: "1px solid rgba(255,255,255,0.08)",
          gap: 8,
          WebkitAppRegion: "drag",
        } as React.CSSProperties}
      >
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <span
            style={{
              width: 8,
              height: 8,
              borderRadius: "50%",
              background: running ? "#22c55e" : "#71717a",
              boxShadow: running ? "0 0 8px #22c55e" : "none",
            }}
          />
          <strong style={{ fontSize: 13 }}>CAN 同声传译字幕</strong>
          <div
            style={{
              width: 56,
              height: 6,
              borderRadius: 99,
              background: "rgba(255,255,255,0.12)",
              overflow: "hidden",
            }}
            title="实时音量电平"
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
            <span style={{ fontSize: 11, color: "#a3e635" }}>本地识别翻译中...</span>
          ) : (
            <span style={{ fontSize: 11, color: audioReady ? "#86efac" : "#fbbf24" }}>
              {audioReady ? "音频引擎已预热" : "音频预热中..."}
            </span>
          )}
        </div>

        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: 6,
            WebkitAppRegion: "no-drag",
          } as React.CSSProperties}
        >
          <select
            value={source}
            disabled={running}
            onChange={(e) => setSource(e.target.value as "loopback" | "mic")}
            style={{
              background: "#272a2e",
              color: "#f4f6f4",
              border: "1px solid rgba(255,255,255,0.14)",
              borderRadius: 6,
              padding: "3px 8px",
              fontSize: 12,
            }}
          >
            <option value="loopback">系统声音 (会议/视频内录)</option>
            <option value="mic">本机麦克风</option>
          </select>

          <select
            value={targetLang}
            disabled={running}
            onChange={(e) => setTargetLang(e.target.value)}
            style={{
              background: "#272a2e",
              color: "#f4f6f4",
              border: "1px solid rgba(255,255,255,0.14)",
              borderRadius: 6,
              padding: "3px 8px",
              fontSize: 12,
            }}
          >
            {LANGUAGES.filter((l) => l.code !== "auto").map((l) => (
              <option key={l.code} value={l.code}>
                → {l.label}
              </option>
            ))}
          </select>

          <button
            onClick={() => void handleToggle()}
            style={{
              background: running ? "#dc2626" : "#22c55e",
              color: "#fff",
              border: "none",
              borderRadius: 6,
              padding: "4px 12px",
              fontSize: 12,
              fontWeight: 600,
              cursor: "pointer",
            }}
          >
            {running ? "停止" : "开始收音"}
          </button>

          <button
            onClick={() => void handleExportCopy()}
            disabled={segments.length === 0}
            style={{
              background: "rgba(255,255,255,0.1)",
              color: "#f4f6f4",
              border: "none",
              borderRadius: 6,
              padding: "4px 8px",
              fontSize: 12,
              cursor: "pointer",
            }}
          >
            {copied ? "已复制" : "导出"}
          </button>

          <button
            onClick={() => setSegments([])}
            style={{
              background: "rgba(255,255,255,0.1)",
              color: "#f4f6f4",
              border: "none",
              borderRadius: 6,
              padding: "4px 8px",
              fontSize: 12,
              cursor: "pointer",
            }}
          >
            清屏
          </button>

          <button
            onClick={() => void subtitleHide()}
            style={{
              background: "transparent",
              color: "#a1a1aa",
              border: "none",
              fontSize: 14,
              cursor: "pointer",
              padding: "2px 6px",
            }}
            title="关闭字幕条"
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
        {errorMsg && (
          <div style={{ color: "#f87171", fontSize: 12 }}>{errorMsg}</div>
        )}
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
            {running
              ? "正在监听语音，停顿约 0.65 秒后自动通过本地 Gemma 4 音频引擎直出双语字幕..."
              : "选择「系统声音（会议/视频内录）」或「本机麦克风」，点击「开始收音」即可体验纯离线同声传译。"}
          </div>
        ) : (
          segments.map((seg) => (
            <div key={seg.id} style={{ lineHeight: 1.5 }}>
              {seg.source_text && (
                <div style={{ fontSize: 12, color: "#a1a1aa" }}>
                  [{seg.timestamp}] {seg.source_text}
                </div>
              )}
              <div style={{ fontSize: 16, fontWeight: 600, color: "#ffffff" }}>
                {seg.translated_text || (
                  <span style={{ color: "#a3e635", fontSize: 13, fontWeight: 400 }}>
                    正在翻译...
                  </span>
                )}{" "}
                <span style={{ fontSize: 11, fontWeight: 400, color: "#71717a" }}>
                  ({seg.duration_ms} ms)
                </span>
              </div>
            </div>
          ))
        )}
        <div ref={bottomRef} />
      </div>
    </div>
  );
}
