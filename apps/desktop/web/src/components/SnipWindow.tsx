import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import {
  cancelScreenshotSnip,
  completeScreenshotSnip,
  getLastScreenshotPng,
} from "../tauri";

interface Point {
  x: number;
  y: number;
}

export function SnipWindow() {
  const [imageUrl, setImageUrl] = useState<string>("");
  const [startPt, setStartPt] = useState<Point | null>(null);
  const [currPt, setCurrPt] = useState<Point | null>(null);
  const [busy, setBusy] = useState(false);
  const [errorMsg, setErrorMsg] = useState("");

  useEffect(() => {
    // Pull the already-captured PNG immediately on mount (zero event race).
    void getLastScreenshotPng()
      .then((img) => {
        if (img) setImageUrl(img);
      })
      .catch(() => {});

    const unlisten = listen<{ image: string }>("snip:ready", (ev) => {
      setImageUrl(ev.payload.image);
      setStartPt(null);
      setCurrPt(null);
      setBusy(false);
      setErrorMsg("");
    });
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        void cancelScreenshotSnip();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      void unlisten.then((f) => f());
      window.removeEventListener("keydown", onKeyDown);
    };
  }, []);

  const rect =
    startPt && currPt
      ? {
          left: Math.min(startPt.x, currPt.x),
          top: Math.min(startPt.y, currPt.y),
          width: Math.abs(currPt.x - startPt.x),
          height: Math.abs(currPt.y - startPt.y),
        }
      : null;

  const handleMouseUp = async () => {
    if (!rect || busy) {
      setStartPt(null);
      setCurrPt(null);
      return;
    }
    if (rect.width < 10 || rect.height < 10) {
      setStartPt(null);
      setCurrPt(null);
      return;
    }
    setBusy(true);
    const w = window.innerWidth || 1;
    const h = window.innerHeight || 1;
    try {
      await completeScreenshotSnip(
        rect.left / w,
        rect.top / h,
        (rect.left + rect.width) / w,
        (rect.top + rect.height) / h,
      );
    } catch (err) {
      setErrorMsg(String(err));
      setBusy(false);
      setStartPt(null);
      setCurrPt(null);
    }
  };

  return (
    <div
      onMouseDown={(e) => {
        if (e.button === 2) {
          void cancelScreenshotSnip();
          return;
        }
        if (e.button !== 0 || busy) return;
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
        cursor: "crosshair",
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

      {rect && imageUrl && (
        <div
          style={{
            position: "absolute",
            left: rect.left,
            top: rect.top,
            width: rect.width,
            height: rect.height,
            overflow: "hidden",
            border: "2px solid #22c55e",
            boxShadow: "0 0 0 1px rgba(0,0,0,0.45)",
            pointerEvents: "none",
          }}
        >
          <img
            src={imageUrl}
            alt="selection"
            draggable={false}
            style={{
              position: "absolute",
              left: -rect.left,
              top: -rect.top,
              width: "100vw",
              height: "100vh",
              objectFit: "fill",
            }}
          />
        </div>
      )}

      <div
        style={{
          position: "fixed",
          top: 18,
          left: "50%",
          transform: "translateX(-50%)",
          background: "rgba(18, 20, 22, 0.88)",
          color: "#f4f6f4",
          padding: "7px 14px",
          borderRadius: 999,
          fontSize: 13,
          border: "1px solid rgba(255,255,255,0.16)",
          pointerEvents: "none",
        }}
      >
        {busy
          ? "正在离线识别文字并呼出翻译..."
          : errorMsg
            ? `提示：${errorMsg}（请重新框选或按 Esc 退出）`
            : "拖动鼠标框选屏幕任意文字区域 · 松手即离线 OCR 翻译 · 右键或 Esc 取消"}
      </div>
    </div>
  );
}
