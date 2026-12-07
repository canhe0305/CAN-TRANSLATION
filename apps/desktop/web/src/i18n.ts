import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { getSettingsSnapshot } from "./tauri";
import type { RecommendedModel, TranslationMode, UiLanguage } from "./types";

const STORAGE_KEY = "can_translate_ui_language";

export function normalizeUiLanguage(raw?: string | null): UiLanguage {
  if (!raw) return "zh-CN";
  const lower = raw.toLowerCase();
  if (lower === "en" || lower.startsWith("en-")) return "en";
  return "zh-CN";
}

export function detectSystemUiLanguage(): UiLanguage {
  if (typeof navigator !== "undefined") {
    const lang = (navigator.language || "").toLowerCase();
    if (lang.startsWith("zh")) return "zh-CN";
    if (lang) return "en";
  }
  return "zh-CN";
}

export function getCachedUiLanguage(): UiLanguage {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (saved === "zh-CN" || saved === "en") return saved;
  } catch {
    // ignore storage errors
  }
  return detectSystemUiLanguage();
}

export function setCachedUiLanguage(lang: UiLanguage) {
  try {
    localStorage.setItem(STORAGE_KEY, lang);
  } catch {
    // ignore storage errors
  }
  if (typeof document !== "undefined") {
    document.documentElement.lang = lang;
  }
}

export function useSyncedUiLanguage(): [UiLanguage, (lang: UiLanguage) => void] {
  const [lang, setLangState] = useState<UiLanguage>(() => getCachedUiLanguage());

  const setLang = (next: UiLanguage) => {
    setCachedUiLanguage(next);
    setLangState(next);
  };

  useEffect(() => {
    let active = true;
    void getSettingsSnapshot()
      .then((snap) => {
        if (!active) return;
        const resolved = snap.onboarding_completed
          ? normalizeUiLanguage(snap.ui_language)
          : detectSystemUiLanguage();
        setCachedUiLanguage(resolved);
        setLangState(resolved);
      })
      .catch(() => {});

    const unlisten = listen<string>("app:ui-language", (ev) => {
      const next = normalizeUiLanguage(ev.payload);
      setCachedUiLanguage(next);
      setLangState(next);
    });

    return () => {
      active = false;
      void unlisten.then((fn) => fn());
    };
  }, []);

  return [lang, setLang];
}

export function getLanguageOptions(lang: UiLanguage) {
  if (lang === "en") {
    return [
      { code: "auto", label: "Auto-detect" },
      { code: "en", label: "English" },
      { code: "zh-CN", label: "Chinese (Simplified)" },
      { code: "zh-TW", label: "Chinese (Traditional)" },
      { code: "ja", label: "Japanese" },
      { code: "ko", label: "Korean" },
      { code: "fr", label: "French" },
      { code: "de", label: "German" },
      { code: "es", label: "Spanish" },
    ] as const;
  }
  return [
    { code: "auto", label: "自动识别" },
    { code: "zh-CN", label: "简体中文" },
    { code: "zh-TW", label: "繁體中文" },
    { code: "en", label: "English" },
    { code: "ja", label: "日本語" },
    { code: "ko", label: "한국어" },
    { code: "fr", label: "Français" },
    { code: "de", label: "Deutsch" },
    { code: "es", label: "Español" },
  ] as const;
}

export function getTranslationModes(
  lang: UiLanguage,
): ReadonlyArray<{ id: TranslationMode; label: string; desc: string }> {
  if (lang === "en") {
    return [
      {
        id: "faithful",
        label: "Faithful",
        desc: "Strictly preserves source meaning without additions or omissions; ideal for general translation.",
      },
      {
        id: "natural",
        label: "Natural",
        desc: "Fluent and idiomatic phrasing tailored to the target language.",
      },
      {
        id: "academic",
        label: "Academic",
        desc: "Formal and precise register that retains scholarly terminology and structure.",
      },
      {
        id: "technical",
        label: "Technical",
        desc: "Designed for engineering docs; protects API names, code blocks, and technical terms.",
      },
      {
        id: "literal",
        label: "Literal",
        desc: "Stays close to source word order and structure for side-by-side reading.",
      },
    ];
  }
  return [
    {
      id: "faithful",
      label: "忠实 (Faithful)",
      desc: "严格忠实原文，不增删语义，适合绝大多数通用翻译",
    },
    {
      id: "natural",
      label: "自然 (Natural)",
      desc: "译文更流畅地道，符合目标语言表达习惯",
    },
    {
      id: "academic",
      label: "学术 (Academic)",
      desc: "正式严谨，保留学术术语与论文文献措辞",
    },
    {
      id: "technical",
      label: "技术 (Technical)",
      desc: "面向工程与技术文档，精准保留 API/代码/专有名词",
    },
    {
      id: "literal",
      label: "直译 (Literal)",
      desc: "尽量贴近原文词序与结构，便于双语对照学习",
    },
  ];
}

export function localizeCloudProviderName(id: string, fallbackName: string, lang: UiLanguage): string {
  if (lang === "en") {
    if (id === "glm") return "Zhipu GLM";
    if (id === "custom") return "Custom API";
  }
  return fallbackName;
}

export function localizeRecommendedModel(
  model: RecommendedModel,
  lang: UiLanguage,
): { display_name: string; role: string; notes: string } {
  if (lang !== "en") {
    return {
      display_name: model.display_name,
      role: model.role,
      notes: model.notes,
    };
  }
  if (model.id === "gemma-4-E2B-it.litertlm") {
    return {
      display_name: "Gemma 4 E2B (Recommended Default)",
      role: "Recommended: 8 GB+ RAM (runs on Apple Silicon 8 GB / iGPU / dGPU, ~1.5–2.0 GB VRAM)",
      notes: "All-in-one local default for text, screenshot OCR, and live audio interpretation; ~320 ms/sentence on RTX 4080 with faithful terminology and code preservation.",
    };
  }
  if (model.id === "gemma-4-E4B-it.litertlm") {
    return {
      display_name: "Gemma 4 E4B (High-Quality Academic)",
      role: "Recommended: 16 GB+ RAM & ≥6 GB VRAM (or Apple Silicon 16 GB+, ~3.0 GB VRAM)",
      notes: "Best suited for academic papers and complex long-form prose; highest semantic fidelity in benchmarks (~90/100). Not recommended on 8 GB machines.",
    };
  }
  if (model.id === "translategemma:4b") {
    return {
      display_name: "TranslateGemma 4B (Ollama)",
      role: "Recommended: 16 GB+ RAM & ≥6 GB VRAM (requires local Ollama service)",
      notes: "Specialised Ollama translation model; benchmarked at 122.2 tok/s with +3.60 GiB VRAM footprint on RTX 4080.",
    };
  }
  return {
    display_name: model.display_name,
    role: model.role,
    notes: model.notes,
  };
}

const zhMessages = {
  welcome: {
    eyebrow: "CAN SERIES · 首次启动设置",
    tagline: "Anything you read, in your language.",
    subtitle: "本地优先的跨平台 AI 翻译工具 · 支持文本、截屏与离线同声传译",
    prompt: "请选择界面语言",
    zhTitle: "简体中文",
    zhBadge: "中文版",
    zhDesc: "中文界面 · 默认译为简体中文 · 优先使用国内镜像下载模型",
    enTitle: "English",
    enBadge: "English Edition",
    enDesc: "English interface · Default target: English · HuggingFace model source",
    continueBtn: "进入",
    switchHint: "之后随时可在「设置 → 通用」中切换语言",
    engineReady: "本地引擎已就绪",
    engineWarming: "正在后台预热本地模型...",
    engineHint: "进入后可在设置中下载本地模型或配置云端 API",
  },
  main: {
    snipBtn: "截屏翻译",
    snipTitle: (sc: string) => `框选屏幕任意区域进行离线 OCR 识别并即时翻译（快捷键 ${sc}）`,
    liveBtn: "同声传译",
    liveTitle: "打开悬浮双语同声传译字幕条（支持系统声音内录与麦克风，纯离线 Gemma 4 音频直译）",
    miniBtn: "迷你模式",
    miniTitleRegistered: (sc: string) => `切换到迷你悬浮条（快捷键 ${sc} 随时呼出，失焦自动收起）`,
    miniTitleConflict: (err: string) => `切换到迷你悬浮条（全局快捷键未生效：${err}）`,
    checkConflict: "请检查冲突",
    settingsBtn: "设置",
    enterFullscreen: (isMac: boolean): string => (isMac ? "进入全屏 (⌃⌘F)" : "进入全屏 (F11)"),
    exitFullscreen: (isMac: boolean): string => (isMac ? "退出全屏 (⌃⌘F)" : "退出全屏 (F11)"),
    minimize: "最小化",
    maximize: "最大化",
    close: "关闭",
    swapTitle: "互换语言",
    checkSettingsBtn: "检查模型与设置",
    sourceHeader: "原文",
    charsCount: (n: number) => `${n} 字符`,
    sourcePlaceholder: (isMac: boolean) =>
      `输入或粘贴待翻译文本（${isMac ? "⌘+Enter" : "Ctrl+Enter"} 翻译）...`,
    pasteBtn: "粘贴并填入",
    clearBtn: "清空",
    targetHeader: "译文（可直接编辑）",
    cachedHit: "0 ms (缓存秒出)",
    streamingPlaceholder: "正在流式生成译文...",
    targetPlaceholder: "译文将在此显示",
    streamingFoot: "流式输出中...",
    protectedFoot: "忠实语义 · 代码与链接自动保护",
    copiedBtn: "已复制",
    copyBtn: "复制译文",
    styleLabel: "风格",
    enginePillTitle: "当前生效引擎与模型（与设置实时同步）；点击进入配置",
    engineSelectTitle: "切换当前使用的本地模型或云端 API（自动同步到全局设置与悬浮窗）",
    builtinSuffix: "内置",
    warmupWarming: "预热显存中...",
    warmupReady: "已常驻显存",
    warmupReadyDetail: (ms: number) => `已常驻显存 (${ms} ms)`,
    warmupError: "预热失败",
    statusReady: "就绪",
    statusOffline: "未就绪",
    liveTypingTitle: "开启后输入或粘贴停顿 0.38 秒自动开始流式翻译（类 DeepL 体验）",
    liveTypingLabel: "边打边译",
    cancelBtn: "取消翻译",
    translateBtn: "翻译",
  },
  settings: {
    title: "设置 · CAN TRANSLATE",
    close: "关闭",
    tabs: {
      general: "通用 General",
      models: "本地模型 Models",
      providers: "云端 API",
      history: "历史记录 History",
      shortcuts: "全局划词 Shortcuts",
      integrations: "CLI & CAN PDF",
      privacy: "隐私 Privacy",
      about: "关于 About",
    },
    general: {
      uiLangLabel: "界面语言 (Language)",
      uiLangHint: "切换后立即同步到主窗口、悬浮窗、字幕条与系统托盘。",
      reopenWelcome: "重新打开欢迎页",
      syncBannerPre: "此处配置与主界面底部栏、全局悬浮窗",
      syncBannerStrong: "实时双向同步",
      syncBannerPost: "，修改任一处即全局生效。",
      defaultEngine: "当前默认引擎",
      litertOption: "LiteRT-LM（内置零安装，默认推荐）",
      ollamaOption: "Ollama（本机服务）",
      cloudOption: (name: string, hasKey: boolean) => `${name}（云端 API${hasKey ? " · 已配Key" : ""}）`,
      defaultModel: "当前默认模型 ID",
      styleLabel: "翻译风格（主界面与悬浮窗共用）",
      styleNote: (desc: string) => `说明：${desc}`,
      ollamaUrl: "Ollama 服务地址",
      saveBtn: "保存通用设置",
    },
    models: {
      hardwareTitle: "本机硬件与引擎状态",
      refreshBtn: "刷新模型",
      rescannedMsg: "已重新扫描本地模型目录",
      detectingDevice: "正在检测设备信息...",
      deviceSummary: (os: string, arch: string, ramGb: number, isEntry: boolean, freeGb: number) =>
        `${os}/${arch} · 内存约 ${ramGb} GB (${isEntry ? "8GB 轻量档" : "16GB+ 完整档"}) · 可用磁盘约 ${freeGb} GB`,
      manualDirLabel: "手动放入 .litertlm 目录：",
      notReady: "未就绪",
      useHfLabel: "使用 HuggingFace 官方源（默认使用国内魔搭镜像下载 .litertlm）",
      cancelDownload: "取消",
      setDefault: "设为默认",
      deleteBtn: "删除",
      downloadBtn: "下载",
      preparingDownload: (id: string) => `正在准备下载 ${id}...`,
      downloading: (id: string) => `正在下载 ${id}...`,
      downloadCompleted: (id: string) => `下载完成：${id}`,
      downloadFailed: (err: string) => `下载失败：${err}`,
      downloadCancelled: (id: string) => `已取消下载 ${id}`,
      ramWarning: (ramGb: number) =>
        `提示：当前设备内存约 ${ramGb} GB，运行此模型可能触发内存交换导致变慢。`,
    },
    providers: {
      currentInUse: "当前正在使用：",
      localEngineSummary: (prov: string, model: string) =>
        `本地引擎 (${prov} · ${model})，未使用云端 API`,
      verifiedApis: "已验证可用的云端 API：",
      noneVerified: "无（尚未添加通过连通验证的云端 API）",
      activeBadge: "使用中",
      statusActive: "当前使用中",
      statusVerified: "已验证可用",
      statusUnconfigured: "未配置",
      apiKeyLabel: "API Key（验证连通后才会加密保存，验证失败绝不落盘）",
      apiKeyVerifiedPlaceholder: "已验证并保存在系统凭据库（留空保持不变，输入新值则重新验证）",
      apiKeyPlaceholder: (name: string) => `输入 ${name} API Key`,
      toggleKeyTitle: "显示/隐藏 Key",
      hide: "隐藏",
      show: "显示",
      baseUrlLabel: "API 地址 (Base URL)",
      selectModelLabel: "选择模型",
      customModelOption: "自定义模型 ID...",
      customModelPlaceholder: "输入自定义模型 ID（如 deepseek-chat / glm-4.5）",
      verifyingSave: "正在验证连通性（通过后自动保存）...",
      verifyingActivate: "正在验证连通性（通过后立即切换）...",
      connectFailNotSaved: (d: string) => `✕ 连接失败，未保存：${d}`,
      notSavedErr: (e: string) => `✕ 未保存：${e}`,
      connectFailNotSwitched: (d: string) => `✕ 连接失败，未保存也未切换：${d}`,
      switchFailErr: (e: string) => `✕ 切换失败：${e}`,
      verifying: "验证中...",
      verifySaveBtn: "验证并保存",
      verifyActivateBtn: "验证并设为当前引擎",
      removedKeyMsg: (name: string) => `已移除 ${name} 的 API Key`,
      removeKeyBtn: "移除 Key",
    },
    history: {
      searchPlaceholder: "搜索历史原文或译文...",
      clearAllBtn: "清空全部",
      empty: "暂无翻译历史记录。",
      deleteBtn: "删除",
    },
    shortcuts: {
      title: "Quick Translate 全局划词快捷键",
      active: (sc: string) => `已生效 (${sc})`,
      conflict: "未生效 / 冲突",
      descPre: "在其他应用中选中文字（或复制文本）后按下快捷键，唤起置顶悬浮翻译窗。注意：部分浏览器会拦截 ",
      descMid: "（恢复标签页），推荐改用 ",
      descOr: " 或 ",
      descEnd: "。",
      regFailed: (err: string) => `注册失败：${err}`,
      recommended: "(推荐)",
      placeholder: (isMac: boolean): string =>
        isMac ? "例如 Command+Shift+T 或 Alt+Q" : "例如 Ctrl+Alt+T 或 Alt+Q",
      applySuccess: (sc: string) => `已成功注册全局快捷键：${sc}`,
      applyFail: (e: string) => `快捷键注册失败（可能与其他应用冲突）：${e}`,
      applyBtn: "应用快捷键",
      testBtn: "立即唤起悬浮窗测试",
    },
    integrations: {
      cliTitle: "CLI 与 CAN PDF 联动（命令行管道）",
      cliPathLabel: "CLI 可执行文件路径：",
      cliDescPre: "与 ",
      cliDescMid: " 共享相同 ",
      cliDescPost: " 信封规范，支持直接把 PDF 文本或 OCR 结果通过管道送进本地模型翻译：",
      copiedCli: "已复制 CLI 联动命令",
      copyCli: "复制 CLI 联动命令",
      mcpTitle: "MCP 联动配置（Antigravity / Claude / Cursor / Codex）",
      mcpDesc:
        "在 AI 客户端的 MCP 配置中同时挂载 canpdf 与 cantranslate，Agent 即可自动串联「提取/OCR PDF → 本地 LiteRT-LM 翻译」：",
      copiedMcp: "已复制 MCP 配置 JSON",
      copyMcp: "复制 MCP 配置 JSON",
    },
    privacy: {
      title: "隐私与本地数据策略",
      saveHistoryLabel: "在本地 SQLite 保存翻译历史记录",
      bullet1: "• 本地模型文本绝不自动上传云端；",
      bullet2: "• API Key 仅存储在 Windows Credential Manager / macOS Keychain；",
      bullet3: "• 剪贴板仅在触发 Quick Translate 时临时读取并自动恢复原内容。",
      clearHistoryBtn: "立即清空全部历史记录",
    },
    about: {
      tagline: "Anything you read, in your language.",
      stack: "Rust Core · LiteRT-LM C ABI 1.1.0 · Local-first · Aligned with CAN PDF",
    },
  },
  quick: {
    modeSelection: "划词",
    modeClipboard: "剪贴板",
    modeManual: "迷你模式",
    snipTitle: (isMac: boolean): string => (isMac ? "截屏翻译 (⌘⇧S)" : "截屏翻译 (Ctrl+Alt+S)"),
    subtitleTitle: "打开同声传译字幕条",
    pinnedTitle: "已固定（失焦不隐藏）",
    unpinnedTitle: "未固定（点击外部自动收起）",
    pinnedLabel: "📌 已钉住",
    expandTitle: "展开到主窗口（保留当前原文与译文）",
    expandLabel: "⤢ 展开",
    hideTitle: "收起 (Esc)",
    inputPlaceholder: "输入、粘贴或划词自动填入（Enter 立即翻译 · Shift+Enter 换行 · Esc 收起）",
    stopBtn: "停止",
    translateBtn: "翻译",
    streamingPlaceholder: "正在流式翻译...",
    targetPlaceholder: "译文将在此实时显示",
    footerPinned: "已钉住置顶",
    footerAutoHide: "点击外部空白或按 Esc 自动收起",
    copiedBtn: "已复制",
    copyBtn: "复制",
    replaceBtn: "替换原文",
  },
  subtitle: {
    title: "CAN 同声传译",
    levelTitle: "实时音量电平",
    interpreting: "直译中...",
    warmed: "已预热",
    warming: "预热中...",
    sourceTitle: "收音来源",
    sourceSystem: "系统声音",
    sourceMic: "麦克风",
    sourceLangTitle: "预设收录语言（指定原语言可大幅提升识别准确率）",
    sourceLangPrefix: "收: ",
    targetLangTitle: "翻译目标语言",
    targetLangPrefix: "译: ",
    bilingualTitle: "切换双语字幕 / 仅译文",
    bilingualOn: "双语",
    bilingualOff: "仅译",
    fontSmallerTitle: "缩小字幕字号",
    fontLargerTitle: "放大字幕字号",
    stopBtn: "停止",
    startBtn: "开始",
    copiedBtn: "已复制",
    exportBtn: "导出",
    clearBtn: "清屏",
    closeTitle: "关闭字幕条",
    listeningHint: "正在实时监听语音，流式双语字幕即将出现...",
    idleHint:
      "先选择「收录语言（如 English / Deutsch）」和「目标语言」，点击「开始」即可实时显示双语字幕，右上角 A-/A+ 可随时调节字号。",
    translatingSegment: "正在翻译...",
  },
  snip: {
    translating: "原位识别翻译中...",
    showTranslated: "看译文",
    showOriginal: "对照原文",
    copiedBtn: "已复制",
    copyBtn: "复制译文",
    reselectBtn: "重选",
    doneBtn: "完成 (Esc)",
    errorBanner: (err: string) => `提示：${err}（请重新框选或按 Esc 退出）`,
    guideBanner: "拖动鼠标框选屏幕区域 · 松手原位直接覆盖译文 · 右键或 Esc 退出",
  },
};

export type Messages = typeof zhMessages;

const enMessages: Messages = {
  welcome: {
    eyebrow: "CAN SERIES · FIRST-RUN SETUP",
    tagline: "Anything you read, in your language.",
    subtitle: "Local-first AI translation · Text, screenshot OCR & live interpretation",
    prompt: "Choose your interface language",
    zhTitle: "简体中文",
    zhBadge: "中文版",
    zhDesc: "中文界面 · 默认译为简体中文 · 优先使用国内镜像下载模型",
    enTitle: "English",
    enBadge: "English Edition",
    enDesc: "English interface · Default target: English · HuggingFace model downloads",
    continueBtn: "Continue",
    switchHint: "You can switch languages anytime in Settings → General.",
    engineReady: "Local engine ready",
    engineWarming: "Warming up local model in background...",
    engineHint: "Download local models or configure cloud APIs anytime in Settings.",
  },
  main: {
    snipBtn: "Screenshot",
    snipTitle: (sc: string) => `Capture any screen region for offline OCR & in-place translation (${sc})`,
    liveBtn: "Live Audio",
    liveTitle: "Open floating bilingual live-interpretation subtitles (system audio & microphone, offline Gemma 4)",
    miniBtn: "Quick Bar",
    miniTitleRegistered: (sc: string) => `Switch to floating quick bar (${sc} anywhere, auto-hides on blur)`,
    miniTitleConflict: (err: string) => `Switch to floating quick bar (global shortcut inactive: ${err})`,
    checkConflict: "check shortcut conflict",
    settingsBtn: "Settings",
    enterFullscreen: (isMac: boolean): string => (isMac ? "Enter Full Screen (⌃⌘F)" : "Enter Full Screen (F11)"),
    exitFullscreen: (isMac: boolean): string => (isMac ? "Exit Full Screen (⌃⌘F)" : "Exit Full Screen (F11)"),
    minimize: "Minimise",
    maximize: "Maximise",
    close: "Close",
    swapTitle: "Swap languages",
    checkSettingsBtn: "Check Models & Settings",
    sourceHeader: "Source",
    charsCount: (n: number) => `${n} ${n === 1 ? "char" : "chars"}`,
    sourcePlaceholder: (isMac: boolean) =>
      `Type or paste text to translate (${isMac ? "⌘+Enter" : "Ctrl+Enter"} to translate)...`,
    pasteBtn: "Paste",
    clearBtn: "Clear",
    targetHeader: "Translation (editable)",
    cachedHit: "0 ms (cached)",
    streamingPlaceholder: "Streaming translation...",
    targetPlaceholder: "Translation will appear here",
    streamingFoot: "Streaming...",
    protectedFoot: "Faithful semantics · Code & URLs preserved",
    copiedBtn: "Copied",
    copyBtn: "Copy",
    styleLabel: "Style",
    enginePillTitle: "Active engine & model (synced with Settings); click to configure",
    engineSelectTitle: "Switch active local model or cloud API (synced globally)",
    builtinSuffix: "Built-in",
    warmupWarming: "Warming GPU...",
    warmupReady: "Loaded in GPU",
    warmupReadyDetail: (ms: number) => `Loaded in GPU (${ms} ms)`,
    warmupError: "Warmup failed",
    statusReady: "Ready",
    statusOffline: "Offline",
    liveTypingTitle: "Auto-translate 0.38s after you pause typing or pasting",
    liveTypingLabel: "Live translate",
    cancelBtn: "Cancel",
    translateBtn: "Translate",
  },
  settings: {
    title: "Settings · CAN TRANSLATE",
    close: "Close",
    tabs: {
      general: "General",
      models: "Local Models",
      providers: "Cloud APIs",
      history: "History",
      shortcuts: "Shortcuts",
      integrations: "CLI & CAN PDF",
      privacy: "Privacy",
      about: "About",
    },
    general: {
      uiLangLabel: "Interface Language",
      uiLangHint: "Updates the main window, quick bar, live subtitles, and tray menu immediately.",
      reopenWelcome: "Open Welcome Screen",
      syncBannerPre: "Settings here stay ",
      syncBannerStrong: "synced in real time",
      syncBannerPost: " with the main toolbar and floating quick bar.",
      defaultEngine: "Default Engine",
      litertOption: "LiteRT-LM (Built-in, zero setup, recommended)",
      ollamaOption: "Ollama (Local service)",
      cloudOption: (name: string, hasKey: boolean) => `${name} (Cloud API${hasKey ? " · Key saved" : ""})`,
      defaultModel: "Default Model ID",
      styleLabel: "Translation Style (shared across all windows)",
      styleNote: (desc: string) => desc,
      ollamaUrl: "Ollama Endpoint",
      saveBtn: "Save General Settings",
    },
    models: {
      hardwareTitle: "Hardware & Local Engine Status",
      refreshBtn: "Refresh",
      rescannedMsg: "Rescanned local models folder",
      detectingDevice: "Detecting hardware...",
      deviceSummary: (os: string, arch: string, ramGb: number, isEntry: boolean, freeGb: number) =>
        `${os}/${arch} · ~${ramGb} GB RAM (${isEntry ? "8 GB Entry Tier" : "16 GB+ Full Tier"}) · ~${freeGb} GB free disk`,
      manualDirLabel: "Manual .litertlm folder:",
      notReady: "Not ready",
      useHfLabel: "Download from HuggingFace (uncheck to use ModelScope China mirror)",
      cancelDownload: "Cancel",
      setDefault: "Set Default",
      deleteBtn: "Delete",
      downloadBtn: "Download",
      preparingDownload: (id: string) => `Preparing download for ${id}...`,
      downloading: (id: string) => `Downloading ${id}...`,
      downloadCompleted: (id: string) => `Download complete: ${id}`,
      downloadFailed: (err: string) => `Download failed: ${err}`,
      downloadCancelled: (id: string) => `Cancelled download: ${id}`,
      ramWarning: (ramGb: number) =>
        `Note: This machine has ~${ramGb} GB RAM; running this model may trigger swap and slow down.`,
    },
    providers: {
      currentInUse: "Currently active: ",
      localEngineSummary: (prov: string, model: string) =>
        `Local engine (${prov} · ${model}), no cloud API active`,
      verifiedApis: "Verified Cloud APIs: ",
      noneVerified: "None (no verified cloud API configured yet)",
      activeBadge: "Active",
      statusActive: "Active",
      statusVerified: "Verified",
      statusUnconfigured: "Not configured",
      apiKeyLabel: "API Key (encrypted in OS keychain only after live connection check passes)",
      apiKeyVerifiedPlaceholder: "Verified & stored in OS keychain (leave blank to keep, enter new key to re-verify)",
      apiKeyPlaceholder: (name: string) => `Enter ${name} API Key`,
      toggleKeyTitle: "Show / Hide Key",
      hide: "Hide",
      show: "Show",
      baseUrlLabel: "API Base URL",
      selectModelLabel: "Model",
      customModelOption: "Custom model ID...",
      customModelPlaceholder: "Enter custom model ID (e.g. gpt-4o-mini / deepseek-chat)",
      verifyingSave: "Testing connection (auto-saves on success)...",
      verifyingActivate: "Testing connection (activates on success)...",
      connectFailNotSaved: (d: string) => `✕ Connection failed, not saved: ${d}`,
      notSavedErr: (e: string) => `✕ Not saved: ${e}`,
      connectFailNotSwitched: (d: string) => `✕ Connection failed, neither saved nor activated: ${d}`,
      switchFailErr: (e: string) => `✕ Activation failed: ${e}`,
      verifying: "Verifying...",
      verifySaveBtn: "Verify & Save",
      verifyActivateBtn: "Verify & Use Now",
      removedKeyMsg: (name: string) => `Removed API Key for ${name}`,
      removeKeyBtn: "Remove Key",
    },
    history: {
      searchPlaceholder: "Search source or translated text...",
      clearAllBtn: "Clear All",
      empty: "No translation history yet.",
      deleteBtn: "Delete",
    },
    shortcuts: {
      title: "Quick Translate Global Shortcut",
      active: (sc: string) => `Active (${sc})`,
      conflict: "Inactive / Conflict",
      descPre: "Select text in any app and press this shortcut to open the floating Quick Translate bar. Note: some browsers reserve ",
      descMid: " (reopen closed tab); we recommend ",
      descOr: " or ",
      descEnd: ".",
      regFailed: (err: string) => `Registration failed: ${err}`,
      recommended: "(Recommended)",
      placeholder: (isMac: boolean) =>
        isMac ? "e.g. Command+Shift+T or Alt+Q" : "e.g. Ctrl+Alt+T or Alt+Q",
      applySuccess: (sc: string) => `Global shortcut registered: ${sc}`,
      applyFail: (e: string) => `Failed to register shortcut (possible conflict): ${e}`,
      applyBtn: "Apply Shortcut",
      testBtn: "Test Quick Bar Now",
    },
    integrations: {
      cliTitle: "CLI & CAN PDF Pipeline",
      cliPathLabel: "CLI executable path:",
      cliDescPre: "Shares the same ",
      cliDescMid: " JSON envelope spec with ",
      cliDescPost: " so you can pipe extracted PDF text or OCR output directly into local translation:",
      copiedCli: "Copied CLI Command",
      copyCli: "Copy CLI Command",
      mcpTitle: "MCP Configuration (Antigravity / Claude / Cursor / Codex)",
      mcpDesc:
        "Mount both canpdf and cantranslate in your AI client's MCP config to chain PDF extraction/OCR with local LiteRT-LM translation:",
      copiedMcp: "Copied MCP JSON",
      copyMcp: "Copy MCP JSON",
    },
    privacy: {
      title: "Privacy & Local Data Policy",
      saveHistoryLabel: "Save translation history in local SQLite database",
      bullet1: "• Local model text never leaves your device;",
      bullet2: "• API keys are stored exclusively in macOS Keychain / Windows Credential Manager;",
      bullet3: "• Clipboard is read only when you invoke Quick Translate and is restored afterwards.",
      clearHistoryBtn: "Clear All History Now",
    },
    about: {
      tagline: "Anything you read, in your language.",
      stack: "Rust Core · LiteRT-LM C ABI 1.1.0 · Local-first · Aligned with CAN PDF",
    },
  },
  quick: {
    modeSelection: "Selection",
    modeClipboard: "Clipboard",
    modeManual: "Quick Bar",
    snipTitle: (isMac: boolean) => (isMac ? "Screenshot Translate (⌘⇧S)" : "Screenshot Translate (Ctrl+Alt+S)"),
    subtitleTitle: "Open Live Interpretation Subtitles",
    pinnedTitle: "Pinned (stays visible on blur)",
    unpinnedTitle: "Unpinned (auto-hides when clicking outside)",
    pinnedLabel: "📌 Pinned",
    expandTitle: "Open in Main Window (keeps current text)",
    expandLabel: "⤢ Expand",
    hideTitle: "Hide (Esc)",
    inputPlaceholder: "Type, paste, or select text (Enter to translate · Shift+Enter for newline · Esc to hide)",
    stopBtn: "Stop",
    translateBtn: "Translate",
    streamingPlaceholder: "Streaming translation...",
    targetPlaceholder: "Translation will appear here",
    footerPinned: "Pinned on top",
    footerAutoHide: "Click outside or press Esc to hide",
    copiedBtn: "Copied",
    copyBtn: "Copy",
    replaceBtn: "Replace Selection",
  },
  subtitle: {
    title: "CAN Live Interpretation",
    levelTitle: "Live audio input level",
    interpreting: "Interpreting...",
    warmed: "Ready",
    warming: "Warming up...",
    sourceTitle: "Audio source",
    sourceSystem: "System Audio",
    sourceMic: "Microphone",
    sourceLangTitle: "Spoken input language (specifying improves ASR accuracy)",
    sourceLangPrefix: "In: ",
    targetLangTitle: "Target translation language",
    targetLangPrefix: "Out: ",
    bilingualTitle: "Toggle Bilingual / Translation Only",
    bilingualOn: "Bilingual",
    bilingualOff: "Target only",
    fontSmallerTitle: "Decrease subtitle size",
    fontLargerTitle: "Increase subtitle size",
    stopBtn: "Stop",
    startBtn: "Start",
    copiedBtn: "Copied",
    exportBtn: "Export",
    clearBtn: "Clear",
    closeTitle: "Close subtitle bar",
    listeningHint: "Listening to live speech; bilingual subtitles will appear shortly...",
    idleHint:
      "Choose an input language and target language, then click Start for real-time bilingual subtitles. Use A-/A+ to adjust text size.",
    translatingSegment: "Translating...",
  },
  snip: {
    translating: "Recognising & translating in place...",
    showTranslated: "Translation",
    showOriginal: "Original",
    copiedBtn: "Copied",
    copyBtn: "Copy",
    reselectBtn: "Reselect",
    doneBtn: "Done (Esc)",
    errorBanner: (err: string) => `Notice: ${err} (drag again or press Esc to exit)`,
    guideBanner: "Drag to select a screen area · Release for in-place translation · Right-click or Esc to exit",
  },
};

export function getMessages(lang: UiLanguage): Messages {
  return lang === "en" ? enMessages : zhMessages;
}
