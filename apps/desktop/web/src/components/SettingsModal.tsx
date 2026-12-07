import { useEffect, useState } from "react";
import {
  cancelModelDownload,
  clearAllHistory,
  deleteCloudProviderProfile,
  deleteHistoryItem,
  deleteModel,
  listCloudProviderProfiles,
  listHistory,
  listModels,
  listRecommendedModels,
  MODES,
  saveGeneralSettings,
  startModelDownload,
  triggerQuickTranslate,
  updateGlobalShortcut,
  verifyAndSaveCloudProvider,
  type CloudProviderProfile,
} from "../tauri";
import type {
  AppSettingsSnapshot,
  ConnectionStatus,
  DeviceCapabilities,
  HistoryRecord,
  ModelInfo,
  RecommendedModel,
} from "../types";

export type SettingsTabId =
  | "general"
  | "models"
  | "providers"
  | "history"
  | "shortcuts"
  | "integrations"
  | "privacy"
  | "about";

interface Props {
  open: boolean;
  initialTab?: SettingsTabId;
  onClose: () => void;
  device: DeviceCapabilities | null;
  providers: ConnectionStatus[];
  settings: AppSettingsSnapshot | null;
  onRefresh: () => Promise<void>;
  onSelectHistory?: (item: HistoryRecord) => void;
}

export function SettingsModal({
  open,
  initialTab = "general",
  onClose,
  device,
  providers,
  settings,
  onRefresh,
  onSelectHistory,
}: Props) {
  const [tab, setTab] = useState<SettingsTabId>(initialTab);
  const [copiedSnippet, setCopiedSnippet] = useState<string | null>(null);
  const [historyItems, setHistoryItems] = useState<HistoryRecord[]>([]);
  const [historyQuery, setHistoryQuery] = useState("");
  const [recommended, setRecommended] = useState<RecommendedModel[]>([]);
  const [installedLitert, setInstalledLitert] = useState<ModelInfo[]>([]);
  const [installedOllama, setInstalledOllama] = useState<ModelInfo[]>([]);

  const [dlId, setDlId] = useState<string | null>(null);
  const [dlModel, setDlModel] = useState<string | null>(null);
  const [dlPercent, setDlPercent] = useState<number>(0);
  const [dlMsg, setDlMsg] = useState<string>("");
  const [useHf, setUseHf] = useState(false);

  const [defaultProvider, setDefaultProvider] = useState("litert");
  const [defaultModel, setDefaultModel] = useState("gemma-4-E2B-it.litertlm");
  const [defaultMode, setDefaultMode] = useState("faithful");
  const [ollamaUrl, setOllamaUrl] = useState("http://127.0.0.1:11434");
  const [historyEnabled, setHistoryEnabled] = useState(true);

  const [cloudProfiles, setCloudProfiles] = useState<CloudProviderProfile[]>([]);
  const [selectedCloudId, setSelectedCloudId] = useState("glm");
  const [editBaseUrl, setEditBaseUrl] = useState("");
  const [editModel, setEditModel] = useState("");
  const [editKey, setEditKey] = useState("");
  const [showKey, setShowKey] = useState(false);
  const [testingCloud, setTestingCloud] = useState(false);
  const [cloudFeedback, setCloudFeedback] = useState("");

  const [shortcut, setShortcut] = useState("Ctrl+Shift+T");
  const [shortcutMsg, setShortcutMsg] = useState("");

  const reloadModels = async () => {
    try {
      const [rec, lrt, oll] = await Promise.all([
        listRecommendedModels(),
        listModels("litert").catch(() => []),
        listModels("ollama").catch(() => []),
      ]);
      setRecommended(rec);
      setInstalledLitert(lrt);
      setInstalledOllama(oll);
    } catch {
      // ignore transient refresh error
    }
  };

  const reloadHistory = async (q?: string) => {
    try {
      const rows = await listHistory(q);
      setHistoryItems(rows);
    } catch {
      // ignore transient error
    }
  };

  const selectCloudProfile = (p: CloudProviderProfile) => {
    setSelectedCloudId(p.id);
    setEditBaseUrl(p.base_url);
    setEditModel(p.model);
    setEditKey("");
    setShowKey(false);
    setCloudFeedback("");
  };

  const reloadCloudProfiles = async (keepId?: string) => {
    try {
      const list = await listCloudProviderProfiles();
      setCloudProfiles(list);
      const targetId = keepId || list.find((p) => p.is_active)?.id || selectedCloudId || "glm";
      const found = list.find((p) => p.id === targetId) || list[0];
      if (found) {
        setSelectedCloudId(found.id);
        setEditBaseUrl(found.base_url);
        setEditModel(found.model);
      }
    } catch {
      // ignore transient error
    }
  };

  useEffect(() => {
    if (!open) return;
    setTab(initialTab);
    setShortcutMsg("");
    setCloudFeedback("");
  }, [open, initialTab]);

  useEffect(() => {
    if (!open) return;
    void reloadModels();
    void reloadHistory(historyQuery);
    void reloadCloudProfiles();
    if (settings) {
      setDefaultProvider(settings.default_provider);
      setDefaultModel(settings.default_model);
      setDefaultMode(settings.default_mode);
      setOllamaUrl(settings.ollama_url);
      setHistoryEnabled(settings.history_enabled);
      setShortcut(settings.shortcut);
    }
  }, [open, settings]);

  if (!open) return null;

  const isInstalled = (provider: string, id: string) => {
    const list = provider === "litert" ? installedLitert : installedOllama;
    return list.some((m) => m.id === id);
  };

  const ramGb = device ? Math.round(device.total_ram_bytes / (1024 * 1024 * 1024)) : 0;
  const freeGb = device ? Math.round(device.available_disk_bytes / (1024 * 1024 * 1024)) : 0;

  return (
    <div className="cans-overlay" onClick={onClose}>
      <div className="cans-modal" onClick={(e) => e.stopPropagation()}>
        <div
          style={{
            padding: "14px 18px",
            borderBottom: "1px solid var(--p-cans-border)",
            display: "flex",
            justifyContent: "space-between",
            alignItems: "center",
          }}
        >
          <strong>设置 · CAN TRANSLATE</strong>
          <button className="cans-icon-btn" onClick={onClose}>
            关闭
          </button>
        </div>

        <div className="cans-modal-body">
          <nav className="cans-modal-nav">
            {(
              [
                ["general", "通用 General"],
                ["models", "本地模型 Models"],
                ["providers", "云端 API"],
                ["history", "历史记录 History"],
                ["shortcuts", "全局划词 Shortcuts"],
                ["integrations", "CLI & CAN PDF"],
                ["privacy", "隐私 Privacy"],
                ["about", "关于 About"],
              ] as [SettingsTabId, string][]
            ).map(([id, label]) => (
              <button
                key={id}
                className={tab === id ? "active" : ""}
                onClick={() => setTab(id)}
              >
                {label}
              </button>
            ))}
          </nav>

          <div className="cans-modal-content">
            {tab === "general" && (
              <>
                <div className="cans-card">
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    此处配置与主界面底部栏、全局悬浮窗<strong>实时双向同步</strong>，修改任一处即全局生效。
                  </div>
                  <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>当前默认引擎</label>
                  <select
                    className="cans-select"
                    value={defaultProvider}
                    onChange={(e) => {
                      const next = e.target.value;
                      setDefaultProvider(next);
                      const prof = cloudProfiles.find((p) => p.id === next);
                      if (prof) {
                        setDefaultModel(prof.model);
                      } else if (next === "litert" && !defaultModel.endsWith(".litertlm")) {
                        setDefaultModel("gemma-4-E2B-it.litertlm");
                      }
                    }}
                  >
                    <option value="litert">LiteRT-LM（内置零安装，默认推荐）</option>
                    <option value="ollama">Ollama（本机服务）</option>
                    {cloudProfiles.map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name}（云端 API{p.has_key ? " · 已配Key" : ""}）
                      </option>
                    ))}
                  </select>

                  <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>当前默认模型 ID</label>
                  <input
                    className="cans-input"
                    value={defaultModel}
                    onChange={(e) => setDefaultModel(e.target.value)}
                  />

                  <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>翻译风格（主界面与悬浮窗共用）</label>
                  <select
                    className="cans-select"
                    value={defaultMode}
                    onChange={(e) => setDefaultMode(e.target.value)}
                  >
                    {MODES.map((m) => (
                      <option key={m.id} value={m.id}>
                        {m.label}
                      </option>
                    ))}
                  </select>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    说明：{MODES.find((m) => m.id === defaultMode)?.desc}
                  </div>

                  <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>Ollama 服务地址</label>
                  <input
                    className="cans-input"
                    value={ollamaUrl}
                    onChange={(e) => setOllamaUrl(e.target.value)}
                  />
                </div>

                <button
                  className="cans-btn cans-btn-primary"
                  style={{ alignSelf: "flex-start" }}
                  onClick={async () => {
                    await saveGeneralSettings({
                      defaultProvider,
                      defaultModel,
                      defaultMode,
                      ollamaUrl,
                      historyEnabled,
                    });
                    await onRefresh();
                    onClose();
                  }}
                >
                  保存通用设置
                </button>
              </>
            )}

            {tab === "models" && (
              <>
                <div className="cans-card">
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8 }}>
                    <div style={{ fontSize: 13, fontWeight: 600 }}>本机硬件与引擎状态</div>
                    <button
                      className="cans-btn cans-btn-soft"
                      style={{ padding: "4px 10px", fontSize: 12 }}
                      onClick={async () => {
                        await reloadModels();
                        await onRefresh();
                        setDlMsg("已重新扫描本地模型目录");
                      }}
                    >
                      刷新模型
                    </button>
                  </div>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {device
                      ? `${device.os}/${device.arch} · 内存约 ${ramGb} GB (${device.memory_tier === "entry8_gb" ? "8GB 轻量档" : "16GB+ 完整档"}) · 可用磁盘约 ${freeGb} GB`
                      : "正在检测设备信息..."}
                  </div>
                  <div style={{ fontSize: 11, color: "var(--p-cans-muted)" }}>
                    手动放入 <code>.litertlm</code> 目录：
                    {typeof navigator !== "undefined" && /Mac/i.test(navigator.platform || navigator.userAgent)
                      ? " ~/Library/Application Support/app.can.translate/models/"
                      : " %APPDATA%\\app.can.translate\\models\\"}
                  </div>
                  <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                    {providers
                      .filter((p) => p.kind === "lite_rt" || p.kind === "ollama")
                      .map((p) => (
                        <span key={p.provider_id} className="cans-pill">
                          <span className={`cans-dot ${p.reachable ? "" : "offline"}`} />
                          {p.provider_id}: {p.reachable ? p.version || "ready" : "未就绪"}
                        </span>
                      ))}
                  </div>
                  <label style={{ fontSize: 12, display: "flex", alignItems: "center", gap: 6 }}>
                    <input
                      type="checkbox"
                      checked={useHf}
                      onChange={(e) => setUseHf(e.target.checked)}
                    />
                    使用 HuggingFace 官方源（默认使用国内魔搭镜像下载 `.litertlm`）
                  </label>
                </div>

                {dlMsg && (
                  <div className="cans-card" style={{ fontSize: 12 }}>
                    <div>{dlMsg}</div>
                    {dlId && (
                      <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                        <progress value={dlPercent} max={100} style={{ flex: 1 }} />
                        <span>{dlPercent.toFixed(1)}%</span>
                        <button
                          className="cans-btn cans-btn-danger"
                          style={{ padding: "4px 10px", fontSize: 12 }}
                          onClick={async () => {
                            await cancelModelDownload(dlId);
                            setDlId(null);
                          }}
                        >
                          取消
                        </button>
                      </div>
                    )}
                  </div>
                )}

                {recommended.map((m) => {
                  const installed = isInstalled(m.provider, m.id);
                  const tooHeavyFor8Gb =
                    device?.memory_tier === "entry8_gb" && m.min_ram_gb >= 16;
                  return (
                    <div key={`${m.provider}-${m.id}`} className="cans-card">
                      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                        <div>
                          <strong style={{ fontSize: 13 }}>{m.display_name}</strong>{" "}
                          <span style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                            [{m.provider} · {(m.size_bytes / (1024 * 1024 * 1024)).toFixed(2)} GiB]
                          </span>
                        </div>
                        <div style={{ display: "flex", gap: 6 }}>
                          {installed ? (
                            <>
                              <button
                                className="cans-btn cans-btn-soft"
                                style={{ padding: "5px 10px", fontSize: 12 }}
                                onClick={async () => {
                                  setDefaultProvider(m.provider);
                                  setDefaultModel(m.id);
                                  await saveGeneralSettings({
                                    defaultProvider: m.provider,
                                    defaultModel: m.id,
                                    defaultMode,
                                    ollamaUrl,
                                    historyEnabled,
                                  });
                                  await onRefresh();
                                }}
                              >
                                设为默认
                              </button>
                              <button
                                className="cans-btn cans-btn-danger"
                                style={{ padding: "5px 10px", fontSize: 12 }}
                                onClick={async () => {
                                  await deleteModel(m.provider, m.id);
                                  await reloadModels();
                                  await onRefresh();
                                }}
                              >
                                删除
                              </button>
                            </>
                          ) : (
                            <button
                              className="cans-btn cans-btn-primary"
                              style={{ padding: "5px 12px", fontSize: 12 }}
                              disabled={dlId !== null}
                              onClick={async () => {
                                setDlModel(m.id);
                                setDlPercent(0);
                                setDlMsg(`正在准备下载 ${m.id}...`);
                                const id = await startModelDownload(
                                  m.provider,
                                  m.id,
                                  useHf,
                                  (ev) => {
                                    if (ev.event === "progress") {
                                      setDlPercent(ev.payload.percent ?? 0);
                                      setDlMsg(`正在下载 ${m.id}...`);
                                    } else if (ev.event === "completed") {
                                      setDlPercent(100);
                                      setDlMsg(`下载完成：${ev.payload.model_id}`);
                                      setDlId(null);
                                      void reloadModels();
                                      void onRefresh();
                                    } else if (ev.event === "failed") {
                                      setDlMsg(`下载失败：${ev.payload.error}`);
                                      setDlId(null);
                                    } else if (ev.event === "cancelled") {
                                      setDlMsg(`已取消下载 ${dlModel || m.id}`);
                                      setDlId(null);
                                    }
                                  },
                                );
                                setDlId(id);
                              }}
                            >
                              下载
                            </button>
                          )}
                        </div>
                      </div>
                      <div
                        style={{
                          fontSize: 12,
                          fontWeight: 500,
                          color: "var(--p-cans-ink)",
                          background: "var(--p-cans-soft)",
                          padding: "5px 9px",
                          borderRadius: 7,
                        }}
                      >
                        {m.role}
                      </div>
                      <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>{m.notes}</div>
                      {tooHeavyFor8Gb && (
                        <div style={{ fontSize: 12, color: "var(--p-danger)" }}>
                          提示：当前设备内存约 {ramGb} GB，运行此模型可能触发内存交换导致变慢。
                        </div>
                      )}
                    </div>
                  );
                })}
              </>
            )}

            {tab === "providers" && (() => {
              const activeProfile =
                cloudProfiles.find((p) => p.id === selectedCloudId) || cloudProfiles[0];
              const verifiedList = cloudProfiles.filter((p) => p.verified && p.has_key);
              const currentCloud = cloudProfiles.find((p) => p.is_active);
              const isCustomModel =
                activeProfile &&
                activeProfile.suggested_models.length > 0 &&
                !activeProfile.suggested_models.includes(editModel);

              return (
                <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                  {/* Top status summary: what API is active & what APIs are verified */}
                  <div className="cans-card" style={{ gap: 6 }}>
                    <div style={{ fontSize: 12 }}>
                      <strong>当前正在使用：</strong>
                      {currentCloud
                        ? `${currentCloud.name} (${currentCloud.model})`
                        : `本地引擎 (${settings?.default_provider || "litert"} · ${settings?.default_model || ""})，未使用云端 API`}
                    </div>
                    <div style={{ fontSize: 12, display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
                      <strong>已验证可用的云端 API：</strong>
                      {verifiedList.length === 0 ? (
                        <span style={{ color: "var(--p-cans-muted)" }}>
                          无（尚未添加通过连通验证的云端 API）
                        </span>
                      ) : (
                        verifiedList.map((v) => (
                          <span key={v.id} className="cans-pill">
                            <span className="cans-dot" />
                            {v.name} · {v.model}
                          </span>
                        ))
                      )}
                    </div>
                  </div>

                  <div style={{ display: "flex", gap: 12, minHeight: 330 }}>
                    {/* Left Cherry Studio / CC-Switch style provider list (neutral grey dot if unconfigured) */}
                    <div
                      style={{
                        width: 152,
                        flexShrink: 0,
                        display: "flex",
                        flexDirection: "column",
                        gap: 4,
                        borderRight: "1px solid var(--p-cans-border)",
                        paddingRight: 10,
                      }}
                    >
                      {cloudProfiles.map((p) => {
                        const selected = p.id === selectedCloudId;
                        return (
                          <button
                            key={p.id}
                            onClick={() => selectCloudProfile(p)}
                            style={{
                              display: "flex",
                              alignItems: "center",
                              justifyContent: "space-between",
                              gap: 6,
                              padding: "8px 10px",
                              borderRadius: 8,
                              border: "none",
                              cursor: "pointer",
                              textAlign: "left",
                              fontSize: 12,
                              fontWeight: selected ? 600 : 400,
                              background: selected ? "var(--p-cans-soft)" : "transparent",
                              color: "var(--p-cans-ink)",
                            }}
                          >
                            <span style={{ display: "flex", alignItems: "center", gap: 6 }}>
                              <span
                                style={{
                                  width: 7,
                                  height: 7,
                                  borderRadius: "50%",
                                  background: p.verified ? "#15803d" : "#a1a1aa",
                                }}
                              />
                              {p.name}
                            </span>
                            {p.is_active && (
                              <span
                                style={{
                                  fontSize: 10,
                                  padding: "1px 5px",
                                  borderRadius: 4,
                                  background: "#15803d",
                                  color: "#fff",
                                }}
                              >
                                使用中
                              </span>
                            )}
                          </button>
                        );
                      })}
                    </div>

                    {/* Right detail editor */}
                    {activeProfile && (
                      <div style={{ flex: 1, display: "flex", flexDirection: "column", gap: 10 }}>
                        <div className="cans-card">
                          <div
                            style={{
                              display: "flex",
                              justifyContent: "space-between",
                              alignItems: "center",
                            }}
                          >
                            <strong style={{ fontSize: 14 }}>{activeProfile.name}</strong>
                            <span className="cans-pill">
                              <span
                                style={{
                                  width: 7,
                                  height: 7,
                                  borderRadius: "50%",
                                  background: activeProfile.verified ? "#15803d" : "#a1a1aa",
                                }}
                              />
                              {activeProfile.is_active
                                ? "当前使用中"
                                : activeProfile.verified
                                  ? "已验证可用"
                                  : "未配置"}
                            </span>
                          </div>

                          <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                            API Key（验证连通后才会加密保存，验证失败绝不落盘）
                          </label>
                          <div style={{ display: "flex", gap: 6 }}>
                            <input
                              className="cans-input"
                              style={{ flex: 1 }}
                              type={showKey ? "text" : "password"}
                              placeholder={
                                activeProfile.verified
                                  ? "已验证并保存在系统凭据库（留空保持不变，输入新值则重新验证）"
                                  : `输入 ${activeProfile.name} API Key`
                              }
                              value={editKey}
                              onChange={(e) => setEditKey(e.target.value)}
                            />
                            <button
                              className="cans-icon-btn"
                              onClick={() => setShowKey((s) => !s)}
                              title="显示/隐藏 Key"
                            >
                              {showKey ? "隐藏" : "显示"}
                            </button>
                          </div>

                          <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                            API 地址 (Base URL)
                          </label>
                          <input
                            className="cans-input"
                            value={editBaseUrl}
                            onChange={(e) => setEditBaseUrl(e.target.value)}
                            placeholder="https://..."
                          />

                          <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                            选择模型
                          </label>
                          {activeProfile.suggested_models.length > 0 && (
                            <select
                              className="cans-select"
                              value={isCustomModel ? "__custom__" : editModel}
                              onChange={(e) => {
                                if (e.target.value !== "__custom__") {
                                  setEditModel(e.target.value);
                                }
                              }}
                            >
                              {activeProfile.suggested_models.map((m) => (
                                <option key={m} value={m}>
                                  {m}
                                </option>
                              ))}
                              <option value="__custom__">自定义模型 ID...</option>
                            </select>
                          )}
                          {(activeProfile.suggested_models.length === 0 || isCustomModel) && (
                            <input
                              className="cans-input"
                              value={editModel}
                              onChange={(e) => setEditModel(e.target.value)}
                              placeholder="输入自定义模型 ID（如 deepseek-chat / glm-4.5）"
                            />
                          )}

                          <div style={{ display: "flex", gap: 8, flexWrap: "wrap", marginTop: 4 }}>
                            <button
                              className="cans-btn cans-btn-soft"
                              disabled={testingCloud}
                              onClick={async () => {
                                setTestingCloud(true);
                                setCloudFeedback("正在验证连通性（通过后自动保存）...");
                                try {
                                  const res = await verifyAndSaveCloudProvider({
                                    providerId: activeProfile.id,
                                    baseUrl: editBaseUrl,
                                    modelId: editModel,
                                    apiKey: editKey.trim() || undefined,
                                    activate: false,
                                  });
                                  if (res.reachable) {
                                    setEditKey("");
                                    setCloudFeedback(`✓ ${res.detail}`);
                                    await reloadCloudProfiles(activeProfile.id);
                                    void onRefresh();
                                  } else {
                                    setCloudFeedback(
                                      `✕ 连接失败，未保存：${res.detail}`,
                                    );
                                  }
                                } catch (e) {
                                  setCloudFeedback(`✕ 未保存：${String(e)}`);
                                } finally {
                                  setTestingCloud(false);
                                }
                              }}
                            >
                              {testingCloud ? "验证中..." : "验证并保存"}
                            </button>

                            <button
                              className="cans-btn cans-btn-primary"
                              disabled={testingCloud}
                              onClick={async () => {
                                setTestingCloud(true);
                                setCloudFeedback("正在验证连通性（通过后立即切换）...");
                                try {
                                  const res = await verifyAndSaveCloudProvider({
                                    providerId: activeProfile.id,
                                    baseUrl: editBaseUrl,
                                    modelId: editModel,
                                    apiKey: editKey.trim() || undefined,
                                    activate: true,
                                  });
                                  if (res.reachable) {
                                    setEditKey("");
                                    setCloudFeedback(`✓ ${res.detail}`);
                                    await reloadCloudProfiles(activeProfile.id);
                                    void onRefresh();
                                  } else {
                                    setCloudFeedback(
                                      `✕ 连接失败，未保存也未切换：${res.detail}`,
                                    );
                                  }
                                } catch (e) {
                                  setCloudFeedback(`✕ 切换失败：${String(e)}`);
                                } finally {
                                  setTestingCloud(false);
                                }
                              }}
                            >
                              {testingCloud ? "验证中..." : "验证并设为当前引擎"}
                            </button>

                            {activeProfile.has_key && (
                              <button
                                className="cans-btn cans-btn-danger"
                                style={{ padding: "6px 10px", fontSize: 12 }}
                                disabled={testingCloud}
                                onClick={async () => {
                                  await deleteCloudProviderProfile(activeProfile.id);
                                  setEditKey("");
                                  setCloudFeedback(`已移除 ${activeProfile.name} 的 API Key`);
                                  await reloadCloudProfiles(activeProfile.id);
                                  void onRefresh();
                                }}
                              >
                                移除 Key
                              </button>
                            )}
                          </div>
                        </div>

                        {cloudFeedback && (
                          <div className="cans-status-banner" style={{ fontSize: 12 }}>
                            <span>{cloudFeedback}</span>
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                </div>
              );
            })()}

            {tab === "history" && (
              <>
                <div className="cans-card">
                  <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
                    <input
                      className="cans-input"
                      style={{ flex: 1 }}
                      placeholder="搜索历史原文或译文..."
                      value={historyQuery}
                      onChange={(e) => {
                        const q = e.target.value;
                        setHistoryQuery(q);
                        void reloadHistory(q);
                      }}
                    />
                    <button
                      className="cans-btn cans-btn-danger"
                      style={{ padding: "6px 10px", fontSize: 12 }}
                      onClick={async () => {
                        await clearAllHistory();
                        setHistoryItems([]);
                      }}
                    >
                      清空全部
                    </button>
                  </div>
                </div>

                {historyItems.length === 0 ? (
                  <div className="cans-card" style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    暂无翻译历史记录。
                  </div>
                ) : (
                  historyItems.map((item) => (
                    <div
                      key={item.id}
                      className="cans-card"
                      style={{ cursor: onSelectHistory ? "pointer" : "default", gap: 4 }}
                      onClick={() => onSelectHistory?.(item)}
                    >
                      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                        <span style={{ fontSize: 11, color: "var(--p-cans-muted)" }}>
                          {item.created_at} · {item.provider_id || "local"} / {item.model_id || ""}
                        </span>
                        <button
                          className="cans-icon-btn"
                          style={{ padding: "2px 6px", fontSize: 11 }}
                          onClick={async (e) => {
                            e.stopPropagation();
                            await deleteHistoryItem(item.id);
                            void reloadHistory(historyQuery);
                          }}
                        >
                          删除
                        </button>
                      </div>
                      <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                        {item.source_text.slice(0, 140)}
                      </div>
                      <div style={{ fontSize: 13, fontWeight: 500 }}>
                        {item.translated_text.slice(0, 180)}
                      </div>
                    </div>
                  ))
                )}
              </>
            )}

            {tab === "shortcuts" && (
              <div className="cans-card">
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8 }}>
                  <strong style={{ fontSize: 13 }}>Quick Translate 全局划词快捷键</strong>
                  <span className="cans-pill">
                    <span className={`cans-dot ${settings?.shortcut_registered ? "" : "offline"}`} />
                    {settings?.shortcut_registered ? `已生效 (${settings.shortcut})` : "未生效 / 冲突"}
                  </span>
                </div>
                <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                  在其他应用中选中文字（或复制文本）后按下快捷键，唤起置顶悬浮翻译窗。注意：部分浏览器会拦截 <code>Ctrl+Shift+T</code>（恢复标签页），推荐改用 <code>Ctrl+Alt+T</code> 或 <code>Alt+Q</code>。
                </div>
                {settings?.shortcut_error && (
                  <div className="cans-status-banner" style={{ fontSize: 12 }}>
                    <span>注册失败：{settings.shortcut_error}</span>
                  </div>
                )}
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                  {["Ctrl+Alt+T", "Alt+Q", "Ctrl+Shift+T"].map((preset) => (
                    <button
                      key={preset}
                      className="cans-icon-btn"
                      style={{ fontSize: 11, padding: "4px 8px" }}
                      onClick={() => setShortcut(preset)}
                    >
                      {preset === "Ctrl+Alt+T" ? `${preset} (推荐)` : preset}
                    </button>
                  ))}
                </div>
                <input
                  className="cans-input"
                  value={shortcut}
                  onChange={(e) => setShortcut(e.target.value)}
                  placeholder="例如 Ctrl+Alt+T 或 Alt+Q"
                />
                <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                  <button
                    className="cans-btn cans-btn-primary"
                    onClick={async () => {
                      try {
                        await updateGlobalShortcut(shortcut);
                        setShortcutMsg(`已成功注册全局快捷键：${shortcut}`);
                        await onRefresh();
                      } catch (e) {
                        setShortcutMsg(`快捷键注册失败（可能与其他应用冲突）：${String(e)}`);
                        await onRefresh();
                      }
                    }}
                  >
                    应用快捷键
                  </button>
                  <button
                    className="cans-btn cans-btn-soft"
                    onClick={() => void triggerQuickTranslate("CAN Translate Quick Window Test")}
                  >
                    立即唤起悬浮窗测试
                  </button>
                </div>
                {shortcutMsg && <div style={{ fontSize: 12 }}>{shortcutMsg}</div>}
              </div>
            )}

            {tab === "integrations" && (
              <>
                <div className="cans-card">
                  <strong style={{ fontSize: 13 }}>CLI 与 CAN PDF 联动（命令行管道）</strong>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    CLI 可执行文件路径：<code>{settings?.cli_path || "cantranslate.exe"}</code>
                  </div>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    与 <strong>CAN PDF</strong>（<code>canpdf.exe</code>）共享相同 <code>--json</code> 信封规范，支持直接把 PDF 文本或 OCR 结果通过管道送进本地模型翻译：
                  </div>
                  <pre
                    style={{
                      margin: 0,
                      padding: 10,
                      borderRadius: 10,
                      background: "var(--p-cans-bg)",
                      fontSize: 11,
                      overflowX: "auto",
                    }}
                  >{`canpdf text paper.pdf --pages 1-2 | "${settings?.cli_path || "cantranslate.exe"}" translate --to zh-CN --mode academic`}</pre>
                  <button
                    className="cans-btn cans-btn-soft"
                    style={{ alignSelf: "flex-start", fontSize: 12, padding: "5px 10px" }}
                    onClick={async () => {
                      const cmd = `canpdf text paper.pdf --pages 1-2 | "${settings?.cli_path || "cantranslate.exe"}" translate --to zh-CN --mode academic`;
                      await navigator.clipboard.writeText(cmd);
                      setCopiedSnippet("cli");
                      setTimeout(() => setCopiedSnippet(null), 1500);
                    }}
                  >
                    {copiedSnippet === "cli" ? "已复制 CLI 联动命令" : "复制 CLI 联动命令"}
                  </button>
                </div>

                <div className="cans-card">
                  <strong style={{ fontSize: 13 }}>MCP 联动配置（Antigravity / Claude / Cursor / Codex）</strong>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    在 AI 客户端的 MCP 配置中同时挂载 <code>canpdf</code> 与 <code>cantranslate</code>，Agent 即可自动串联「提取/OCR PDF → 本地 LiteRT-LM 翻译」：
                  </div>
                  <pre
                    style={{
                      margin: 0,
                      padding: 10,
                      borderRadius: 10,
                      background: "var(--p-cans-bg)",
                      fontSize: 11,
                      overflowX: "auto",
                    }}
                  >{JSON.stringify(
                    {
                      mcpServers: {
                        cantranslate: {
                          command: settings?.cli_path || "cantranslate.exe",
                          args: ["mcp"],
                        },
                        canpdf: {
                          command:
                            typeof navigator !== "undefined" &&
                            /Mac/i.test(navigator.platform || navigator.userAgent)
                              ? "/Applications/CAN PDF.app/Contents/MacOS/canpdf"
                              : "<path-to-canpdf>/canpdf.exe",
                          args: ["mcp"],
                        },
                      },
                    },
                    null,
                    2,
                  )}</pre>
                  <button
                    className="cans-btn cans-btn-soft"
                    style={{ alignSelf: "flex-start", fontSize: 12, padding: "5px 10px" }}
                    onClick={async () => {
                      const json = JSON.stringify(
                        {
                          mcpServers: {
                            cantranslate: {
                              command: settings?.cli_path || "cantranslate.exe",
                              args: ["mcp"],
                            },
                            canpdf: {
                              command:
                                typeof navigator !== "undefined" &&
                                /Mac/i.test(navigator.platform || navigator.userAgent)
                                  ? "/Applications/CAN PDF.app/Contents/MacOS/canpdf"
                                  : "<path-to-canpdf>/canpdf.exe",
                              args: ["mcp"],
                            },
                          },
                        },
                        null,
                        2,
                      );
                      await navigator.clipboard.writeText(json);
                      setCopiedSnippet("mcp");
                      setTimeout(() => setCopiedSnippet(null), 1500);
                    }}
                  >
                    {copiedSnippet === "mcp" ? "已复制 MCP 配置 JSON" : "复制 MCP 配置 JSON"}
                  </button>
                </div>
              </>
            )}

            {tab === "privacy" && (
              <div className="cans-card">
                <strong style={{ fontSize: 13 }}>隐私与本地数据策略</strong>
                <label style={{ fontSize: 13, display: "flex", alignItems: "center", gap: 8 }}>
                  <input
                    type="checkbox"
                    checked={historyEnabled}
                    onChange={async (e) => {
                      const next = e.target.checked;
                      setHistoryEnabled(next);
                      await saveGeneralSettings({
                        defaultProvider,
                        defaultModel,
                        defaultMode,
                        ollamaUrl,
                        historyEnabled: next,
                      });
                      await onRefresh();
                    }}
                  />
                  在本地 SQLite 保存翻译历史记录
                </label>
                <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                  • 本地模型文本绝不自动上传云端；<br />
                  • API Key 仅存储在 Windows Credential Manager / macOS Keychain；<br />
                  • 剪贴板仅在触发 Quick Translate 时临时读取并自动恢复原内容。
                </div>
                <button
                  className="cans-btn cans-btn-danger"
                  style={{ alignSelf: "flex-start" }}
                  onClick={async () => {
                    await clearAllHistory();
                  }}
                >
                  立即清空全部历史记录
                </button>
              </div>
            )}

            {tab === "about" && (
              <div className="cans-card">
                <strong style={{ fontSize: 15 }}>CAN TRANSLATE v0.1.2</strong>
                <div style={{ fontSize: 13, color: "var(--p-cans-muted)" }}>
                  Anything you read, in your language.
                </div>
                <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                  Rust Core · LiteRT-LM C ABI 1.1.0 · Local-first · Aligned with CAN PDF
                </div>
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
