const statusPill = document.getElementById("status-pill");
const statusMeta = document.getElementById("status-meta");
const versionBanner = document.getElementById("version-banner");
const btnTogglePage = document.getElementById("btn-toggle-page");
const targetLangEl = document.getElementById("target-lang");
const modeEl = document.getElementById("translate-mode");
const selectionPopupEl = document.getElementById("selection-popup");
const btnOpenApp = document.getElementById("btn-open-app");
const btnWake = document.getElementById("btn-wake");
const httpUrlEl = document.getElementById("http-url");
const httpKeyEl = document.getElementById("http-key");
const btnSaveHttp = document.getElementById("btn-save-http");

function renderHealth(data) {
  versionBanner.hidden = true;
  if (!data) {
    statusPill.textContent = "未连接";
    statusPill.className = "pill warn";
    statusMeta.textContent = "未检测到本地 CAN TRANSLATE 服务。";
    return;
  }
  if (data.running) {
    statusPill.textContent = data.transport === "native" ? "桥接在线" : "HTTP 在线";
    statusPill.className = "pill ok";
    const model = data.model || "Gemma 4 E2B";
    statusMeta.textContent = `本地引擎就绪 · ${model}${data.ready ? "" : "（模型预热中）"}`;
    if (data.version && data.extensionVersion && data.version !== data.extensionVersion) {
      versionBanner.hidden = false;
      versionBanner.textContent = `桌面端已更新至 v${data.version}（当前插件 v${data.extensionVersion}），将新版 .crx 拖入 chrome://extensions 即可原地覆盖升级。`;
    }
  } else if (data.bridgeInstalled) {
    statusPill.textContent = "待唤醒";
    statusPill.className = "pill";
    statusMeta.textContent = "桥接已安装，翻译时会自动在后台拉起 CAN TRANSLATE。";
  } else {
    statusPill.textContent = "未桥接";
    statusPill.className = "pill warn";
    statusMeta.textContent =
      "请打开 CAN TRANSLATE → 设置 → 集成，点击「一键安装 Chrome / Dia 浏览器桥接」。";
  }
}

async function refreshHealth(wake = false) {
  statusPill.textContent = wake ? "唤醒中" : "检测中";
  statusPill.className = "pill";
  const resp = await chrome.runtime.sendMessage({ type: "CAN_HEALTH", wake });
  renderHealth(resp?.data);
}

async function init() {
  const settingsResp = await chrome.runtime.sendMessage({ type: "CAN_GET_SETTINGS" });
  if (settingsResp?.ok && settingsResp.data) {
    targetLangEl.value = settingsResp.data.targetLang || "auto-zh-en";
    modeEl.value = settingsResp.data.mode || "natural";
    selectionPopupEl.checked = settingsResp.data.selectionPopup !== false;
    httpUrlEl.value = settingsResp.data.httpBaseUrl || "http://127.0.0.1:17890";
    httpKeyEl.value = settingsResp.data.httpApiKey || "";
  }

  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  if (tab?.id) {
    chrome.tabs.sendMessage(tab.id, { type: "CAN_GET_PAGE_STATE" }, (res) => {
      if (chrome.runtime.lastError) return;
      if (res?.active) {
        btnTogglePage.textContent = "还原当前网页原文";
        btnTogglePage.classList.add("active");
      }
    });
  }

  await refreshHealth(false);
}

targetLangEl.addEventListener("change", () => {
  chrome.storage.local.set({ targetLang: targetLangEl.value });
});

modeEl.addEventListener("change", () => {
  chrome.storage.local.set({ mode: modeEl.value });
});

selectionPopupEl.addEventListener("change", () => {
  chrome.storage.local.set({ selectionPopup: selectionPopupEl.checked });
});

btnTogglePage.addEventListener("click", async () => {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  if (!tab?.id) return;
  chrome.tabs.sendMessage(tab.id, { type: "CAN_TOGGLE_PAGE_TRANSLATE" }, (res) => {
    if (chrome.runtime.lastError) {
      statusMeta.textContent = "当前标签页不支持内容脚本（例如浏览器内置设置页）。";
      return;
    }
    if (res?.active) {
      btnTogglePage.textContent = "还原当前网页原文";
      btnTogglePage.classList.add("active");
    } else {
      btnTogglePage.textContent = "双语对照当前网页";
      btnTogglePage.classList.remove("active");
    }
  });
});

btnOpenApp.addEventListener("click", async () => {
  const resp = await chrome.runtime.sendMessage({ type: "CAN_OPEN_APP" });
  if (!resp?.ok) {
    statusMeta.textContent = resp?.error || "请先在桌面端安装浏览器桥接。";
  }
});

btnWake.addEventListener("click", () => refreshHealth(true));

btnSaveHttp.addEventListener("click", async () => {
  await chrome.storage.local.set({
    httpBaseUrl: httpUrlEl.value.trim() || "http://127.0.0.1:17890",
    httpApiKey: httpKeyEl.value.trim(),
  });
  await refreshHealth(false);
});

init();
