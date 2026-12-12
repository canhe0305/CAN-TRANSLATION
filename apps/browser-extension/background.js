const NATIVE_HOST = "app.can.translate";
const DEFAULT_HTTP_BASE = "http://127.0.0.1:17890";

const DEFAULT_SETTINGS = {
  targetLang: "auto-zh-en",
  mode: "natural",
  selectionPopup: true,
  httpBaseUrl: DEFAULT_HTTP_BASE,
  httpApiKey: "",
};

async function getSettings() {
  const stored = await chrome.storage.local.get(Object.keys(DEFAULT_SETTINGS));
  return { ...DEFAULT_SETTINGS, ...stored };
}

function sendNative(payload) {
  return new Promise((resolve, reject) => {
    try {
      chrome.runtime.sendNativeMessage(NATIVE_HOST, payload, (response) => {
        if (chrome.runtime.lastError) {
          reject(new Error(chrome.runtime.lastError.message));
          return;
        }
        resolve(response);
      });
    } catch (err) {
      reject(err);
    }
  });
}

function resolveTargetLang(text, pref) {
  if (pref && pref !== "auto-zh-en") {
    return pref;
  }
  const cjkCount = (text.match(/[\u4e00-\u9fff]/g) || []).length;
  const ratio = text.length > 0 ? cjkCount / text.length : 0;
  return ratio > 0.25 ? "en" : "zh-CN";
}

async function healthViaHttp(settings) {
  const base = (settings.httpBaseUrl || DEFAULT_HTTP_BASE).replace(/\/+$/, "");
  // Without a key the service only reports whether it is ready (no version/model).
  const apiKey = (settings.httpApiKey || "").trim();
  const headers = apiKey ? { Authorization: `Bearer ${apiKey}` } : {};
  const res = await fetch(`${base}/v1/health`, { method: "GET", headers });
  if (!res.ok) {
    throw new Error(`HTTP ${res.status}`);
  }
  const json = await res.json();
  if (!json.ok || !json.data) {
    throw new Error(json.error || "Local health check failed");
  }
  return {
    transport: "http",
    running: true,
    ready: Boolean(json.data.ready),
    version: json.data.version,
    provider: json.data.provider,
    model: json.data.model,
  };
}

async function translateViaHttp(settings, text, targetLang, mode) {
  const base = (settings.httpBaseUrl || DEFAULT_HTTP_BASE).replace(/\/+$/, "");
  const apiKey = (settings.httpApiKey || "").trim();
  if (!apiKey) {
    throw new Error(
      "未安装浏览器桥接，且未填写本地 API Key。请在 CAN TRANSLATE 设置 → 集成中点击「一键安装浏览器桥接」，或在弹窗中填入本地 API Key。"
    );
  }
  const res = await fetch(`${base}/v1/translate`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Authorization: `Bearer ${apiKey}`,
    },
    body: JSON.stringify({
      text,
      source_language: "auto",
      target_language: targetLang,
      mode: mode || "natural",
    }),
  });
  const json = await res.json().catch(() => ({}));
  if (!res.ok || !json.ok) {
    const msg =
      (typeof json.error === "string" ? json.error : json.error?.message) ||
      `HTTP ${res.status}`;
    throw new Error(msg);
  }
  return {
    transport: "http",
    ...json.data,
  };
}

async function checkHealth(wake = false) {
  const settings = await getSettings();
  const extVersion = chrome.runtime.getManifest().version;
  try {
    const resp = await sendNative({ action: "health", wake });
    if (resp && resp.ok && resp.data) {
      return {
        transport: "native",
        bridgeInstalled: true,
        extensionVersion: extVersion,
        ...resp.data,
      };
    }
  } catch (nativeErr) {
    try {
      const httpHealth = await healthViaHttp(settings);
      return {
        bridgeInstalled: false,
        extensionVersion: extVersion,
        nativeError: nativeErr.message,
        ...httpHealth,
      };
    } catch {
      return {
        transport: "none",
        bridgeInstalled: false,
        extensionVersion: extVersion,
        running: false,
        ready: false,
        nativeError: nativeErr.message,
      };
    }
  }
  return {
    transport: "none",
    bridgeInstalled: false,
    extensionVersion: extVersion,
    running: false,
    ready: false,
  };
}

async function translateText(text, explicitTarget, explicitMode) {
  const settings = await getSettings();
  const targetLang = resolveTargetLang(text, explicitTarget || settings.targetLang);
  const mode = explicitMode || settings.mode || "natural";

  try {
    const resp = await sendNative({
      action: "translate",
      text,
      from: "auto",
      to: targetLang,
      mode,
    });
    if (resp && resp.ok && resp.data) {
      return {
        transport: "native",
        mode,
        ...resp.data,
      };
    }
    if (resp && resp.error) {
      throw new Error(resp.error);
    }
  } catch (nativeErr) {
    const msg = String(nativeErr?.message || "");
    const bridgeMissing =
      msg.includes("not found") ||
      msg.includes("forbidden") ||
      msg.includes("exited") ||
      msg.includes("Specified native messaging host");
    if (!bridgeMissing) {
      throw nativeErr;
    }
    const res = await translateViaHttp(settings, text, targetLang, mode);
    return { mode, ...res };
  }

  throw new Error("翻译未返回有效结果");
}

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: "can-translate-selection",
      title: "CAN Translate：翻译选中文字",
      contexts: ["selection"],
    });
    chrome.contextMenus.create({
      id: "can-translate-page",
      title: "CAN Translate：双语对照当前网页",
      contexts: ["page", "selection"],
    });
  });
});

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  if (!tab?.id) return;
  if (info.menuItemId === "can-translate-selection" && info.selectionText) {
    chrome.tabs.sendMessage(tab.id, {
      type: "CAN_TRANSLATE_SELECTION",
      text: info.selectionText,
    });
  } else if (info.menuItemId === "can-translate-page") {
    chrome.tabs.sendMessage(tab.id, { type: "CAN_TOGGLE_PAGE_TRANSLATE" });
  }
});

chrome.commands.onCommand.addListener(async (command) => {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  if (!tab?.id) return;
  if (command === "toggle-page-translate") {
    chrome.tabs.sendMessage(tab.id, { type: "CAN_TOGGLE_PAGE_TRANSLATE" });
  }
});

chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  (async () => {
    try {
      switch (message?.type) {
        case "CAN_HEALTH": {
          const data = await checkHealth(Boolean(message.wake));
          sendResponse({ ok: true, data });
          break;
        }
        case "CAN_OPEN_APP": {
          const resp = await sendNative({ action: "open_app" });
          sendResponse({ ok: Boolean(resp?.ok), error: resp?.error });
          break;
        }
        case "CAN_TRANSLATE": {
          const data = await translateText(
            message.text || "",
            message.targetLang,
            message.mode
          );
          sendResponse({ ok: true, data });
          break;
        }
        case "CAN_GET_SETTINGS": {
          const data = await getSettings();
          sendResponse({ ok: true, data });
          break;
        }
        default:
          sendResponse({ ok: false, error: "Unknown message type" });
      }
    } catch (err) {
      sendResponse({ ok: false, error: err?.message || String(err) });
    }
  })();
  return true;
});
