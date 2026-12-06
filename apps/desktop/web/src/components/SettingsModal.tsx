import { useEffect, useState } from "react";
import {
  cancelModelDownload,
  clearAllHistory,
  deleteModel,
  listModels,
  listRecommendedModels,
  MODES,
  saveCloudProvider,
  saveGeneralSettings,
  startModelDownload,
  updateGlobalShortcut,
} from "../tauri";
import type {
  AppSettingsSnapshot,
  ConnectionStatus,
  DeviceCapabilities,
  ModelInfo,
  RecommendedModel,
} from "../types";

type TabId = "general" | "models" | "providers" | "shortcuts" | "privacy" | "about";

interface Props {
  open: boolean;
  onClose: () => void;
  device: DeviceCapabilities | null;
  providers: ConnectionStatus[];
  settings: AppSettingsSnapshot | null;
  onRefresh: () => Promise<void>;
}

export function SettingsModal({
  open,
  onClose,
  device,
  providers,
  settings,
  onRefresh,
}: Props) {
  const [tab, setTab] = useState<TabId>("models");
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

  const [openaiUrl, setOpenaiUrl] = useState("https://api.openai.com/v1");
  const [openaiModel, setOpenaiModel] = useState("gpt-4o-mini");
  const [openaiKey, setOpenaiKey] = useState("");
  const [anthropicModel, setAnthropicModel] = useState("claude-sonnet-4-20250514");
  const [anthropicKey, setAnthropicKey] = useState("");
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

  useEffect(() => {
    if (!open) return;
    void reloadModels();
    if (settings) {
      setDefaultProvider(settings.default_provider);
      setDefaultModel(settings.default_model);
      setDefaultMode(settings.default_mode);
      setOllamaUrl(settings.ollama_url);
      setHistoryEnabled(settings.history_enabled);
      setOpenaiUrl(settings.openai_base_url);
      setOpenaiModel(settings.openai_model);
      setAnthropicModel(settings.anthropic_model);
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
          <strong>设置 · CAN Translate</strong>
          <button className="cans-icon-btn" onClick={onClose}>
            关闭
          </button>
        </div>

        <div className="cans-modal-body">
          <nav className="cans-modal-nav">
            {(
              [
                ["general", "General"],
                ["models", "Models"],
                ["providers", "Providers"],
                ["shortcuts", "Shortcuts"],
                ["privacy", "Privacy"],
                ["about", "About"],
              ] as [TabId, string][]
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
                  <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>默认引擎</label>
                  <select
                    className="cans-select"
                    value={defaultProvider}
                    onChange={(e) => setDefaultProvider(e.target.value)}
                  >
                    <option value="litert">LiteRT-LM（内置零安装，默认推荐）</option>
                    <option value="ollama">Ollama（本机服务）</option>
                    <option value="openai">OpenAI Compatible（云端）</option>
                    <option value="anthropic">Anthropic（云端）</option>
                  </select>

                  <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>默认模型 ID</label>
                  <input
                    className="cans-input"
                    value={defaultModel}
                    onChange={(e) => setDefaultModel(e.target.value)}
                  />

                  <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>默认翻译模式</label>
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
                  <div style={{ fontSize: 13, fontWeight: 600 }}>本机硬件与引擎状态</div>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {device
                      ? `${device.os}/${device.arch} · 内存约 ${ramGb} GB (${device.memory_tier === "entry8_gb" ? "8GB 轻量档" : "16GB+ 完整档"}) · 可用磁盘约 ${freeGb} GB`
                      : "正在检测设备信息..."}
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

            {tab === "providers" && (
              <>
                <div className="cans-card">
                  <strong style={{ fontSize: 13 }}>OpenAI Compatible API</strong>
                  <input
                    className="cans-input"
                    placeholder="Base URL (e.g. https://api.openai.com/v1)"
                    value={openaiUrl}
                    onChange={(e) => setOpenaiUrl(e.target.value)}
                  />
                  <input
                    className="cans-input"
                    placeholder="Model ID (e.g. gpt-4o-mini)"
                    value={openaiModel}
                    onChange={(e) => setOpenaiModel(e.target.value)}
                  />
                  <input
                    className="cans-input"
                    type="password"
                    placeholder={
                      settings?.openai_has_key
                        ? "已保存在系统凭据库（留空保持不变，输入新值则覆盖）"
                        : "输入 API Key（仅存入操作系统凭据库）"
                    }
                    value={openaiKey}
                    onChange={(e) => setOpenaiKey(e.target.value)}
                  />
                  <button
                    className="cans-btn cans-btn-soft"
                    style={{ alignSelf: "flex-start" }}
                    onClick={async () => {
                      const st = await saveCloudProvider({
                        providerId: "openai",
                        baseUrl: openaiUrl,
                        modelId: openaiModel,
                        apiKey: openaiKey || undefined,
                      });
                      setOpenaiKey("");
                      setCloudFeedback(
                        `OpenAI 测试：${st.reachable ? "连接成功" : st.detail || "不可达"}`,
                      );
                      await onRefresh();
                    }}
                  >
                    保存并测试连接
                  </button>
                </div>

                <div className="cans-card">
                  <strong style={{ fontSize: 13 }}>Anthropic Messages API</strong>
                  <input
                    className="cans-input"
                    placeholder="Model ID (e.g. claude-sonnet-4-20250514)"
                    value={anthropicModel}
                    onChange={(e) => setAnthropicModel(e.target.value)}
                  />
                  <input
                    className="cans-input"
                    type="password"
                    placeholder={
                      settings?.anthropic_has_key
                        ? "已保存在系统凭据库（留空保持不变）"
                        : "输入 Anthropic API Key"
                    }
                    value={anthropicKey}
                    onChange={(e) => setAnthropicKey(e.target.value)}
                  />
                  <button
                    className="cans-btn cans-btn-soft"
                    style={{ alignSelf: "flex-start" }}
                    onClick={async () => {
                      const st = await saveCloudProvider({
                        providerId: "anthropic",
                        modelId: anthropicModel,
                        apiKey: anthropicKey || undefined,
                      });
                      setAnthropicKey("");
                      setCloudFeedback(
                        `Anthropic 测试：${st.reachable ? "连接成功" : st.detail || "不可达"}`,
                      );
                      await onRefresh();
                    }}
                  >
                    保存并测试连接
                  </button>
                </div>

                {cloudFeedback && <div style={{ fontSize: 13 }}>{cloudFeedback}</div>}
              </>
            )}

            {tab === "shortcuts" && (
              <div className="cans-card">
                <strong style={{ fontSize: 13 }}>Quick Translate 全局快捷键</strong>
                <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                  在其他应用中选中文字（或复制文本）后按下快捷键，唤起轻量悬浮翻译窗。冲突时不会强制覆盖其他应用。
                </div>
                <input
                  className="cans-input"
                  value={shortcut}
                  onChange={(e) => setShortcut(e.target.value)}
                  placeholder="例如 Ctrl+Shift+T 或 Alt+Space"
                />
                <button
                  className="cans-btn cans-btn-primary"
                  style={{ alignSelf: "flex-start" }}
                  onClick={async () => {
                    try {
                      await updateGlobalShortcut(shortcut);
                      setShortcutMsg(`已注册快捷键：${shortcut}`);
                      await onRefresh();
                    } catch (e) {
                      setShortcutMsg(`快捷键注册失败（可能与其他应用冲突）：${String(e)}`);
                    }
                  }}
                >
                  应用快捷键
                </button>
                {shortcutMsg && <div style={{ fontSize: 12 }}>{shortcutMsg}</div>}
              </div>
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
                <strong style={{ fontSize: 15 }}>CAN Translate v0.1.0</strong>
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
