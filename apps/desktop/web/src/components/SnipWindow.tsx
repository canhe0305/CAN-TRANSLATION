import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { getMessages, useSyncedUiLanguage } from "../i18n";
import {
  cancelScreenshotSnip,
  completeScreenshotSnip,
  getLastScreenshotPng,
  type TranslatedSnipBox,
} from "../tauri";

interface Point {
  x: number;
  y: number;
}

interface SelectionRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export function SnipWindow() {
  const [uiLang] = useSyncedUiLanguage();
  const sn = getMessages(uiLang).snip;

  const [imageUrl, setImageUrl] = useState<string>("");
  const [startPt, setStartPt] = useState<Point | null>(null);
  const [currPt, setCurrPt] = useState<Point | null>(null);
  const [lockedRect, setLockedRect] = useState<SelectionRect | null>(null);
  const [boxes, setBoxes] = useState<TranslatedSnipBox[]>([]);
  const [showOriginal, setShowOriginal] = useState(false);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);
  const [errorMsg, setErrorMsg] = useState("");

  useEffect(() => {
    const syncLatestImage = () => {
      void getLastScreenshotPng()
        .then((img) => {
          if (img) setImageUrl(img);
        })
        .catch(() => {});
    };
    syncLatestImage();

    const unlisten = listen<{ image: string }>("snip:ready", (ev) => {
      setImageUrl(ev.payload.image);
      setStartPt(null);
      setCurrPt(null);
      setLockedRect(null);
      setBoxes([]);
      setShowOriginal(false);
      setBusy(false);
      setCopied(false);
      setErrorMsg("");
    });
    const unlistenReset = listen("snip:reset", () => {
      setStartPt(null);
      setCurrPt(null);
      setLockedRect(null);
      setBoxes([]);
      setShowOriginal(false);
      setBusy(false);
      setCopied(false);
      setErrorMsg("");
    });
    const onFocus = () => {
      syncLatestImage();
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        void cancelScreenshotSnip();
      }
    };
    window.addEventListener("focus", onFocus);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      void unlisten.then((f) => f());
      void unlistenReset.then((f) => f());
      window.removeEventListener("focus", onFocus);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, []);

  const draggingRect: SelectionRect | null =
    startPt && currPt
      ? {
          left: Math.min(startPt.x, currPt.x),
          top: Math.min(startPt.y, currPt.y),
          width: Math.abs(currPt.x - startPt.x),
          height: Math.abs(currPt.y - startPt.y),
        }
      : null;

  const activeRect = lockedRect ?? draggingRect;

  const handleMouseUp = async () => {
    if (!draggingRect || busy) {
      setStartPt(null);
      setCurrPt(null);
      return;
    }
    if (draggingRect.width < 12 || draggingRect.height < 12) {
      setStartPt(null);
      setCurrPt(null);
      return;
    }
    setLockedRect(draggingRect);
    setStartPt(null);
    setCurrPt(null);
    setBusy(true);
    setErrorMsg("");
    setBoxes([]);

    const w = window.innerWidth || 1;
    const h = window.innerHeight || 1;
    try {
      const result = await completeScreenshotSnip(
        draggingRect.left / w,
        draggingRect.top / h,
        (draggingRect.left + draggingRect.width) / w,
        (draggingRect.top + draggingRect.height) / h,
      );
      setBoxes(result);
    } catch (err) {
      setErrorMsg(String(err));
      setLockedRect(null);
    } finally {
      setBusy(false);
    }
  };

  const resetSelection = () => {
    setLockedRect(null);
    setBoxes([]);
    setShowOriginal(false);
    setErrorMsg("");
    setStartPt(null);
    setCurrPt(null);
  };

  const handleCopyAll = async () => {
    const text = boxes.map((b) => b.translated).join("\n");
    if (!text) return;
    await navigator.clipboard.writeText(text);
    setCopied(true);
    setTimeout(() => setCopied(false), 1400);
  };

  const toolbarBtn: React.CSSProperties = {
    background: "rgba(255,255,255,0.12)",
    color: "#f4f6f4",
    border: "none",
    borderRadius: 6,
    padding: "5px 10px",
    fontSize: 12,
    cursor: "pointer",
  };

  return (
    <div
      onMouseDown={(e) => {
        if (e.button === 2) {
          void cancelScreenshotSnip();
          return;
        }
        if (e.button !== 0 || busy || lockedRect) return;
        setErrorMsg("");
        setStartPt({ x: e.clientX, y: e.clientY });
        setCurrPt({ x: e.clientX, y: e.clientY });
      }}
      onMouseMove={(e) => {
        if (!startPt || busy) return;
        setCurrPt({ x: e.clientX, y: e.clientY });
      }}
      onMouseUp={() => void handleMouseUp()}
      onContextMenu={(e) => {
        e.preventDefault();
        void cancelScreenshotSnip();
      }}
      style={{
        position: "fixed",
        inset: 0,
        cursor: lockedRect ? "default" : "crosshair",
        userSelect: "none",
        overflow: "hidden",
        background: "#000",
      }}
    >
      {imageUrl && (
        <img
          src={imageUrl}
          alt="screenshot"
          draggable={false}
          style={{
            position: "absolute",
            inset: 0,
            width: "100vw",
            height: "100vh",
            objectFit: "fill",
            filter: "brightness(0.55)",
            pointerEvents: "none",
          }}
        />
      )}

      {activeRect && imageUrl && (
        <div
          style={{
            position: "absolute",
            left: activeRect.left,
            top: activeRect.top,
            width: activeRect.width,
            height: activeRect.height,
            overflow: "hidden",
            border: "2px solid #22c55e",
            boxShadow: "0 8px 32px rgba(0,0,0,0.45)",
          }}
        >
          <img
            src={imageUrl}
            alt="selection"
            draggable={false}
            style={{
              position: "absolute",
              left: -activeRect.left,
              top: -activeRect.top,
              width: "100vw",
              height: "100vh",
              objectFit: "fill",
              pointerEvents: "none",
            }}
          />

          {/* In-place translated text overlay directly on top of each OCR line */}
          {!showOriginal &&
            boxes.map((b, idx) => {
              const pxH = Math.max(16, b.h * activeRect.height);
              const pxW = Math.max(40, b.w * activeRect.width);
              const estCharsPerLine = Math.max(6, Math.floor(pxW / 10));
              const linesNeeded = Math.max(1, Math.ceil(b.translated.length / estCharsPerLine));
              const fitFont = Math.floor((pxH * 0.82) / linesNeeded);
              const fontSize = Math.max(11, Math.min(24, Math.min(Math.round(pxH * 0.7), fitFont)));
              return (
                <div
                  key={idx}
                  title={b.original}
                  style={{
                    position: "absolute",
                    left: `${b.x * 100}%`,
                    top: `${b.y * 100}%`,
                    width: `${Math.min(1 - b.x, Math.max(b.w, 0.12)) * 100}%`,
                    minHeight: `${b.h * 100}%`,
                    boxSizing: "border-box",
                    background: "rgba(248, 250, 248, 0.95)",
                    backdropFilter: "blur(4px)",
                    color: "#141614",
                    fontSize,
                    lineHeight: 1.2,
                    fontWeight: 500,
                    padding: "2px 5px",
                    borderRadius: 4,
                    boxShadow: "0 1px 4px rgba(0,0,0,0.28)",
                    whiteSpace: "pre-wrap",
                    wordBreak: "break-word",
                    overflowWrap: "anywhere",
                    userSelect: "text",
                    zIndex: idx + 1,
                  }}
                >
                  {b.translated}
                </div>
              );
            })}
        </div>
      )}

      {/* Floating mini toolbar right below the selected region */}
      {lockedRect && (
        <div
          onMouseDown={(e) => e.stopPropagation()}
          style={{
            position: "fixed",
            left: Math.max(12, Math.min(lockedRect.left, window.innerWidth - 340)),
            top:
              lockedRect.top + lockedRect.height + 52 < window.innerHeight
                ? lockedRect.top + lockedRect.height + 10
                : Math.max(12, lockedRect.top - 46),
            display: "flex",
            alignItems: "center",
            gap: 6,
            background: "rgba(18, 20, 22, 0.92)",
            padding: "6px 10px",
            borderRadius: 10,
            border: "1px solid rgba(255,255,255,0.16)",
            boxShadow: "0 6px 24px rgba(0,0,0,0.4)",
          }}
        >
          {busy ? (
            <span style={{ fontSize: 12, color: "#a3e635", padding: "0 6px" }}>
              {sn.translating}
            </span>
          ) : (
            <>
              <button
                style={{
                  ...toolbarBtn,
                  background: showOriginal ? "#22c55e" : "rgba(255,255,255,0.12)",
                }}
                onClick={() => setShowOriginal((v) => !v)}
              >
                {showOriginal ? sn.showTranslated : sn.showOriginal}
              </button>
              <button style={toolbarBtn} onClick={() => void handleCopyAll()}>
                {copied ? sn.copiedBtn : sn.copyBtn}
              </button>
              <button style={toolbarBtn} onClick={resetSelection}>
                {sn.reselectBtn}
              </button>
              <button
                style={{ ...toolbarBtn, background: "#dc2626" }}
                onClick={() => void cancelScreenshotSnip()}
              >
                {sn.doneBtn}
              </button>
            </>
          )}
        </div>
      )}

      {!lockedRect && (
        <div
          onMouseDown={(e) => e.stopPropagation()}
          style={{
            position: "fixed",
            top: 18,
            left: "50%",
            transform: "translateX(-50%)",
            display: "flex",
            alignItems: "center",
            gap: 10,
            background: "rgba(18, 20, 22, 0.90)",
            color: "#f4f6f4",
            padding: "7px 14px",
            borderRadius: 999,
            fontSize: 13,
            border: "1px solid rgba(255,255,255,0.16)",
            zIndex: 999,
          }}
        >
          <span style={{ pointerEvents: "none" }}>
            {errorMsg ? sn.errorBanner(errorMsg) : sn.guideBanner}
          </span>
          <button
            onClick={() => void cancelScreenshotSnip()}
            style={{
              background: "rgba(220, 38, 38, 0.85)",
              color: "#fff",
              border: "none",
              borderRadius: 999,
              padding: "3px 10px",
              fontSize: 12,
              cursor: "pointer",
            }}
          >
            ESC
          </button>
        </div>
      )}
    </div>
  );
}
