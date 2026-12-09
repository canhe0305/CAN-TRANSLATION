(() => {
  let triggerEl = null;
  let cardEl = null;
  let pageActive = false;
  let pageRunId = 0;
  let selectionPopupEnabled = true;
  let defaultMode = "natural";
  let observer = null;
  const translatedNodes = new WeakSet();

  chrome.runtime.sendMessage({ type: "CAN_GET_SETTINGS" }, (resp) => {
    if (resp?.ok && resp.data) {
      selectionPopupEnabled = resp.data.selectionPopup !== false;
      defaultMode = resp.data.mode || "natural";
    }
  });

  chrome.storage.onChanged.addListener((changes) => {
    if (changes.selectionPopup) {
      selectionPopupEnabled = changes.selectionPopup.newValue !== false;
      if (!selectionPopupEnabled) removeTrigger();
    }
    if (changes.mode) {
      defaultMode = changes.mode.newValue || "natural";
    }
  });

  function removeTrigger() {
    if (triggerEl) {
      triggerEl.remove();
      triggerEl = null;
    }
  }

  function removeCard() {
    if (cardEl) {
      cardEl.remove();
      cardEl = null;
    }
  }

  function clampPosition(x, y, width, height) {
    const pad = 12;
    const left = Math.max(pad, Math.min(x, window.innerWidth - width - pad));
    const top = Math.max(pad, Math.min(y, window.innerHeight - height - pad));
    return { left, top };
  }

  function showCard(text, x, y) {
    removeTrigger();
    removeCard();

    let currentMode = defaultMode;
    let currentTarget = undefined;

    const card = document.createElement("div");
    card.className = "can-tr-card";
    const pos = clampPosition(x, y, 400, 260);
    card.style.left = `${pos.left}px`;
    card.style.top = `${pos.top}px`;

    const head = document.createElement("div");
    head.className = "can-tr-card-head";
    const title = document.createElement("span");
    title.textContent = "CAN TRANSLATE";

    const actions = document.createElement("div");
    actions.className = "can-tr-card-actions";

    const modeSelect = document.createElement("select");
    modeSelect.className = "can-tr-mini-select";
    [
      ["natural", "自然"],
      ["faithful", "信实"],
      ["academic", "学术"],
      ["technical", "技术"],
    ].forEach(([val, label]) => {
      const opt = document.createElement("option");
      opt.value = val;
      opt.textContent = label;
      if (val === currentMode) opt.selected = true;
      modeSelect.appendChild(opt);
    });

    const langSelect = document.createElement("select");
    langSelect.className = "can-tr-mini-select";
    [
      ["", "自动"],
      ["zh-CN", "中文"],
      ["en", "EN"],
      ["ja", "日本語"],
      ["ko", "한국어"],
    ].forEach(([val, label]) => {
      const opt = document.createElement("option");
      opt.value = val;
      opt.textContent = label;
      langSelect.appendChild(opt);
    });

    const copyBtn = document.createElement("button");
    copyBtn.className = "can-tr-mini-btn";
    copyBtn.textContent = "复制";
    const closeBtn = document.createElement("button");
    closeBtn.className = "can-tr-mini-btn";
    closeBtn.textContent = "×";
    closeBtn.onclick = removeCard;

    actions.append(modeSelect, langSelect, copyBtn, closeBtn);
    head.append(title, actions);

    const body = document.createElement("div");
    body.className = "can-tr-card-body is-loading";
    body.textContent = "本地推理中…";

    const foot = document.createElement("div");
    foot.className = "can-tr-card-foot";
    foot.innerHTML = "<span>Local · Gemma 4</span><span></span>";

    card.append(head, body, foot);
    document.documentElement.appendChild(card);
    cardEl = card;

    let reqSeq = 0;
    function runTranslate() {
      const seq = ++reqSeq;
      body.className = "can-tr-card-body is-loading";
      body.textContent = "本地推理中…";
      chrome.runtime.sendMessage(
        {
          type: "CAN_TRANSLATE",
          text,
          targetLang: currentTarget || undefined,
          mode: currentMode,
        },
        (resp) => {
          if (!card.isConnected || seq !== reqSeq) return;
          if (resp?.ok && resp.data) {
            body.className = "can-tr-card-body";
            body.textContent = resp.data.translated_text || "";
            const ms = resp.data.duration_ms ? `${resp.data.duration_ms} ms` : "";
            const transport = resp.data.transport === "native" ? "Native Bridge" : "Local HTTP";
            foot.innerHTML = `<span>${transport} · ${resp.data.target_language || ""}</span><span>${ms}</span>`;
            copyBtn.onclick = async () => {
              await navigator.clipboard.writeText(resp.data.translated_text || "");
              copyBtn.textContent = "已复制";
              setTimeout(() => {
                copyBtn.textContent = "复制";
              }, 1200);
            };
          } else {
            body.className = "can-tr-card-body is-error";
            body.textContent = resp?.error || "无法连接到本地 CAN TRANSLATE";
            foot.innerHTML = "<span>Offline</span><span></span>";
          }
        }
      );
    }

    modeSelect.onchange = () => {
      currentMode = modeSelect.value;
      runTranslate();
    };
    langSelect.onchange = () => {
      currentTarget = langSelect.value || undefined;
      runTranslate();
    };

    runTranslate();
  }

  document.addEventListener("mouseup", (ev) => {
    if (!selectionPopupEnabled) return;
    if (cardEl?.contains(ev.target) || triggerEl?.contains(ev.target)) return;

    setTimeout(() => {
      const sel = window.getSelection();
      const text = sel ? sel.toString().trim() : "";
      if (!text || text.length < 2 || text.length > 4000) {
        removeTrigger();
        return;
      }
      const range = sel.rangeCount > 0 ? sel.getRangeAt(0) : null;
      const rect = range ? range.getBoundingClientRect() : null;
      const x = rect ? rect.left : ev.clientX;
      const y = rect ? rect.bottom + 8 : ev.clientY + 12;

      removeTrigger();
      const btn = document.createElement("button");
      btn.className = "can-tr-trigger";
      btn.innerHTML = '<span class="can-tr-dot"></span><span>译</span>';
      const pos = clampPosition(x, y, 64, 30);
      btn.style.left = `${pos.left}px`;
      btn.style.top = `${pos.top}px`;
      btn.onmousedown = (e) => {
        e.preventDefault();
        e.stopPropagation();
        showCard(text, pos.left, pos.top);
      };
      document.documentElement.appendChild(btn);
      triggerEl = btn;
    }, 10);
  });

  document.addEventListener("mousedown", (ev) => {
    if (triggerEl && !triggerEl.contains(ev.target)) removeTrigger();
    if (cardEl && !cardEl.contains(ev.target)) removeCard();
  });

  document.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape") {
      removeTrigger();
      removeCard();
    }
  });

  function collectTranslatableBlocks(root = document) {
    const selector = "p, h1, h2, h3, h4, h5, h6, li, blockquote, figcaption";
    const nodes = Array.from(root.querySelectorAll(selector));
    const filtered = [];
    for (const el of nodes) {
      if (translatedNodes.has(el)) continue;
      if (el.closest("pre, code, nav, footer, script, style, noscript, .can-tr-card, .can-tr-bilingual")) continue;
      if (el.querySelector(".can-tr-bilingual")) continue;
      const text = (el.innerText || "").trim();
      if (text.length < 12 || text.length > 2000) continue;
      if (el.tagName === "LI" && el.querySelector("p")) continue;
      const rect = el.getBoundingClientRect();
      if (rect.width === 0 || rect.height === 0) continue;
      translatedNodes.add(el);
      filtered.push({ el, text, top: Math.abs(rect.top) });
    }
    filtered.sort((a, b) => a.top - b.top);
    return filtered;
  }

  function stopObserver() {
    if (observer) {
      observer.disconnect();
      observer = null;
    }
  }

  function clearPageTranslations() {
    pageActive = false;
    pageRunId += 1;
    stopObserver();
    document.querySelectorAll(".can-tr-bilingual").forEach((n) => n.remove());
  }

  function translateBlockBatch(blocks, runId) {
    let cursor = 0;
    const concurrency = 2;

    async function worker() {
      while (cursor < blocks.length && runId === pageRunId) {
        const item = blocks[cursor++];
        if (!item.el.isConnected) continue;
        const slot = document.createElement("span");
        slot.className = "can-tr-bilingual is-pending";
        slot.textContent = "…";
        item.el.appendChild(slot);

        const resp = await new Promise((resolve) => {
          chrome.runtime.sendMessage(
            { type: "CAN_TRANSLATE", text: item.text, mode: defaultMode },
            resolve
          );
        });

        if (runId !== pageRunId || !slot.isConnected) return;
        if (resp?.ok && resp.data?.translated_text) {
          slot.className = "can-tr-bilingual";
          slot.textContent = resp.data.translated_text;
        } else {
          slot.className = "can-tr-bilingual is-error";
          slot.textContent = resp?.error || "翻译失败";
          if (
            String(resp?.error || "").includes("未安装") ||
            String(resp?.error || "").includes("未找到")
          ) {
            break;
          }
        }
      }
    }

    for (let i = 0; i < concurrency; i++) {
      void worker();
    }
  }

  async function togglePageTranslate() {
    if (pageActive) {
      clearPageTranslations();
      return { active: false };
    }
    pageActive = true;
    const runId = ++pageRunId;
    const blocks = collectTranslatableBlocks(document);
    if (blocks.length > 0) {
      translateBlockBatch(blocks, runId);
    }

    // Watch dynamically loaded paragraphs (e.g., X/Twitter, Reddit, infinite feeds)
    let pendingTimer = null;
    observer = new MutationObserver(() => {
      if (!pageActive || runId !== pageRunId) return;
      clearTimeout(pendingTimer);
      pendingTimer = setTimeout(() => {
        if (!pageActive || runId !== pageRunId) return;
        const fresh = collectTranslatableBlocks(document);
        if (fresh.length > 0) {
          translateBlockBatch(fresh, runId);
        }
      }, 600);
    });
    if (document.body) {
      observer.observe(document.body, { childList: true, subtree: true });
    }

    return { active: true, count: blocks.length };
  }

  chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    if (msg?.type === "CAN_TOGGLE_PAGE_TRANSLATE") {
      togglePageTranslate().then(sendResponse);
      return true;
    }
    if (msg?.type === "CAN_GET_PAGE_STATE") {
      sendResponse({ active: pageActive });
      return false;
    }
    if (msg?.type === "CAN_TRANSLATE_SELECTION" && msg.text) {
      showCard(msg.text, window.innerWidth / 2 - 200, 96);
      sendResponse({ ok: true });
      return false;
    }
  });
})();
