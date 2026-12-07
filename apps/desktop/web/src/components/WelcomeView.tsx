import { useEffect, useState } from "react";
import { getMessages } from "../i18n";
import type { UiLanguage } from "../types";

interface WelcomeViewProps {
  initialLanguage: UiLanguage;
  onPreviewLanguage: (lang: UiLanguage) => void;
  onConfirm: (lang: UiLanguage) => Promise<void>;
}

export function WelcomeView({
  initialLanguage,
  onPreviewLanguage,
  onConfirm,
}: WelcomeViewProps) {
  const [selected, setSelected] = useState<UiLanguage>(initialLanguage);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    setSelected(initialLanguage);
  }, [initialLanguage]);

  const m = getMessages(selected).welcome;

  const choose = (lang: UiLanguage) => {
    setSelected(lang);
    onPreviewLanguage(lang);
  };

  const enterWith = async (lang: UiLanguage) => {
    if (submitting) return;
    setSelected(lang);
    onPreviewLanguage(lang);
    setSubmitting(true);
    try {
      await onConfirm(lang);
    } finally {
      setSubmitting(false);
    }
  };

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "ArrowLeft") {
        choose("zh-CN");
      } else if (e.key === "ArrowRight") {
        choose("en");
      } else if (e.key === "Enter") {
        const tag = (e.target as HTMLElement | null)?.tagName;
        if (tag === "BUTTON") return;
        e.preventDefault();
        void enterWith(selected);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [selected, submitting]);

  return (
    <main className="cans-welcome-wrap">
      <div className="cans-welcome-stage">
        <div className="cans-welcome-brand">
          <img className="cans-welcome-logo" src="/logo.png" alt="CAN TRANSLATE" />
          <span className="cans-welcome-wordmark">CAN TRANSLATE</span>
          <h1 className="cans-welcome-tagline">{m.tagline}</h1>
        </div>

        <div className="cans-welcome-actions" role="group" aria-label={m.prompt}>
          <button
            type="button"
            disabled={submitting}
            className={`cans-lang-pill ${selected === "zh-CN" ? "primary" : ""}`}
            onMouseEnter={() => choose("zh-CN")}
            onFocus={() => choose("zh-CN")}
            onClick={() => void enterWith("zh-CN")}
          >
            <span>中文</span>
            <span className="cans-lang-pill-arrow" aria-hidden="true">→</span>
          </button>

          <button
            type="button"
            disabled={submitting}
            className={`cans-lang-pill ${selected === "en" ? "primary" : ""}`}
            onMouseEnter={() => choose("en")}
            onFocus={() => choose("en")}
            onClick={() => void enterWith("en")}
          >
            <span>English</span>
            <span className="cans-lang-pill-arrow" aria-hidden="true">→</span>
          </button>
        </div>
      </div>
    </main>
  );
}
