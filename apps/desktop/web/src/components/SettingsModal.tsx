import { useEffect, useState } from "react";
import {
  getMessages,
  getTranslationModes,
  localizeCloudProviderName,
  localizeRecommendedModel,
} from "../i18n";
import {
  activateCanHubProvider,
  cancelModelDownload,
  clearAllHistory,
  deleteCloudProviderProfile,
  deleteHistoryItem,
  deleteModel,
  getCanHubStatus,
  getLocalApiInfo,
  getRemoteCanConfig,
  getServiceModeInfo,
  installBrowserBridge,
  listCloudProviderProfiles,
  listHistory,
  listModels,
  listRecommendedModels,
  listTailscalePeers,
  regenerateLocalApiKey,
  saveGeneralSettings,
  saveRemoteCanConfig,
  setLocalApiEnabled,
  setServiceModeConfig,
  startModelDownload,
  testRemoteCanConnection,
  triggerQuickTranslate,
  updateGlobalShortcut,
  verifyAndSaveCloudProvider,
  type CloudProviderProfile,
} from "../tauri";
import type {
  AppSettingsSnapshot,
  CanHubStatus,
  ConnectionStatus,
  DeviceCapabilities,
  HistoryRecord,
  LocalApiInfo,
  ModelInfo,
  RecommendedModel,
  RemoteCanInfo,
  ServiceModeInfo,
  TailscalePeer,
  UiLanguage,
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
  uiLang: UiLanguage;
  onUiLanguageChange: (lang: UiLanguage) => Promise<void>;
  onOpenWelcome: () => void;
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
  uiLang,
  onUiLanguageChange,
  onOpenWelcome,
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
  const [useHfOverride, setUseHfOverride] = useState<boolean | null>(null);
  const useHf = useHfOverride ?? uiLang === "en";

  const [defaultProvider, setDefaultProvider] = useState("litert");
  const [defaultModel, setDefaultModel] = useState("gemma-4-E2B-it.litertlm");
  const [defaultMode, setDefaultMode] = useState("faithful");
  const [ollamaUrl, setOllamaUrl] = useState("http://127.0.0.1:11434");
  const [historyEnabled, setHistoryEnabled] = useState(true);

  const [cloudProfiles, setCloudProfiles] = useState<CloudProviderProfile[]>([]);
  const [selectedCloudId, setSelectedCloudId] = useState("glm");
  const [editBaseUrl, setEditBaseUrl] = useState("");
  const [localApi, setLocalApi] = useState<LocalApiInfo | null>(null);
  const [bridgeMsg, setBridgeMsg] = useState<string>("");
  const [bridgeBusy, setBridgeBusy] = useState(false);
  const [editModel, setEditModel] = useState("");
  const [editKey, setEditKey] = useState("");
  const [showKey, setShowKey] = useState(false);
  const [testingCloud, setTestingCloud] = useState(false);
  const [cloudFeedback, setCloudFeedback] = useState("");

  const [shortcut, setShortcut] = useState("Ctrl+Shift+T");
  const [shortcutMsg, setShortcutMsg] = useState("");
  const [serviceMode, setServiceMode] = useState<ServiceModeInfo | null>(null);
  const [remoteCan, setRemoteCan] = useState<RemoteCanInfo | null>(null);
  const [remoteUrl, setRemoteUrl] = useState("");
  const [remoteKey, setRemoteKey] = useState("");
  const [remoteModel, setRemoteModel] = useState("can-translate-local");
  const [remoteModels, setRemoteModels] = useState<ModelInfo[]>([]);
  const [remoteTesting, setRemoteTesting] = useState(false);
  const [remoteFeedback, setRemoteFeedback] = useState("");
  const [tailscalePeers, setTailscalePeers] = useState<TailscalePeer[]>([]);
  const [canHub, setCanHub] = useState<CanHubStatus | null>(null);
  const [canHubModel, setCanHubModel] = useState("can-relate-auto");
  const [canHubBusy, setCanHubBusy] = useState(false);
  const [canHubFeedback, setCanHubFeedback] = useState("");

  const s = getMessages(uiLang).settings;
  const modes = getTranslationModes(uiLang);
  const isMac =
    typeof navigator !== "undefined" &&
    /Mac/i.test(navigator.platform || navigator.userAgent);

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

  const reloadCanHub = async () => {
    try {
      const st = await getCanHubStatus();
      setCanHub(st);
      if (st.active && st.active_model) {
        setCanHubModel(st.active_model);
      }
    } catch {
      // ignore transient refresh error
    }
  };

  useEffect(() => {
    if (!open) return;
    setTab(initialTab);
    setShortcutMsg("");
    setCloudFeedback("");
    setCanHubFeedback("");
  }, [open, initialTab]);

  useEffect(() => {
    if (!open) return;
    void reloadModels();
    void reloadHistory(historyQuery);
    void reloadCloudProfiles();
    void reloadCanHub();
    void getLocalApiInfo().then(setLocalApi).catch(() => {});
    void getServiceModeInfo().then(setServiceMode).catch(() => {});
    void listTailscalePeers().then(setTailscalePeers).catch(() => {});
    void getRemoteCanConfig()
      .then((rc) => {
        setRemoteCan(rc);
        if (rc.base_url) setRemoteUrl(rc.base_url);
        if (rc.model) setRemoteModel(rc.model);
      })
      .catch(() => {});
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
    return list.some((item) => item.id === id);
  };

  const ramGb = device ? Math.round(device.total_ram_bytes / (1024 * 1024 * 1024)) : 0;
  const freeGb = device ? Math.round(device.available_disk_bytes / (1024 * 1024 * 1024)) : 0;
  const defaultCliName = isMac ? "cantranslate" : "cantranslate.exe";
  const defaultCanPdfName = isMac ? "canpdf" : "canpdf.exe";
  const cliTargetLang = uiLang === "en" ? "en" : "zh-CN";
  const shortcutPresets = isMac
    ? ["Command+Shift+T", "Alt+Q", "Command+Alt+T"]
    : ["Ctrl+Alt+T", "Alt+Q", "Ctrl+Shift+T"];
  const recommendedPreset = isMac ? "Command+Shift+T" : "Ctrl+Alt+T";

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
          <strong>{s.title}</strong>
          <button className="cans-icon-btn" onClick={onClose}>
            {s.close}
          </button>
        </div>

        <div className="cans-modal-body">
          <nav className="cans-modal-nav">
            {(
              [
                ["general", s.tabs.general],
                ["models", s.tabs.models],
                ["providers", s.tabs.providers],
                ["history", s.tabs.history],
                ["shortcuts", s.tabs.shortcuts],
                ["integrations", s.tabs.integrations],
                ["privacy", s.tabs.privacy],
                ["about", s.tabs.about],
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
                  <div
                    style={{
                      display: "flex",
                      justifyContent: "space-between",
                      alignItems: "center",
                      gap: 10,
                      flexWrap: "wrap",
                    }}
                  >
                    <label style={{ fontSize: 12, fontWeight: 600, color: "var(--p-cans-ink)" }}>
                      {s.general.uiLangLabel}
                    </label>
                    <button
                      type="button"
                      className="cans-icon-btn"
                      style={{ padding: "4px 9px", fontSize: 12 }}
                      onClick={onOpenWelcome}
                    >
                      {s.general.reopenWelcome}
                    </button>
                  </div>
                  <div style={{ display: "flex", alignItems: "center", gap: 10, flexWrap: "wrap" }}>
                    <div className="cans-lang-switch" role="radiogroup" aria-label={s.general.uiLangLabel}>
                      <button
                        type="button"
                        role="radio"
                        aria-checked={uiLang === "zh-CN"}
                        className={uiLang === "zh-CN" ? "active" : ""}
                        onClick={() => {
                          setUseHfOverride(null);
                          void onUiLanguageChange("zh-CN");
                        }}
                      >
                        简体中文
                      </button>
                      <button
                        type="button"
                        role="radio"
                        aria-checked={uiLang === "en"}
                        className={uiLang === "en" ? "active" : ""}
                        onClick={() => {
                          setUseHfOverride(null);
                          void onUiLanguageChange("en");
                        }}
                      >
                        English
                      </button>
                    </div>
                  </div>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {s.general.uiLangHint}
                  </div>
                </div>

                <div className="cans-card">
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {s.general.syncBannerPre}
                    <strong>{s.general.syncBannerStrong}</strong>
                    {s.general.syncBannerPost}
                  </div>
                  <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {s.general.defaultEngine}
                  </label>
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
                    <option value="litert">{s.general.litertOption}</option>
                    <option value="ollama">{s.general.ollamaOption}</option>
                    {cloudProfiles.map((p) => (
                      <option key={p.id} value={p.id}>
                        {s.general.cloudOption(
                          localizeCloudProviderName(p.id, p.name, uiLang),
                          p.has_key,
                        )}
                      </option>
                    ))}
                  </select>

                  <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {s.general.defaultModel}
                  </label>
                  <input
                    className="cans-input"
                    value={defaultModel}
                    onChange={(e) => setDefaultModel(e.target.value)}
                  />

                  <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {s.general.styleLabel}
                  </label>
                  <select
                    className="cans-select"
                    value={defaultMode}
                    onChange={(e) => setDefaultMode(e.target.value)}
                  >
                    {modes.map((item) => (
                      <option key={item.id} value={item.id}>
                        {item.label}
                      </option>
                    ))}
                  </select>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {s.general.styleNote(
                      modes.find((item) => item.id === defaultMode)?.desc || "",
                    )}
                  </div>

                  <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {s.general.ollamaUrl}
                  </label>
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
                  {s.general.saveBtn}
                </button>
              </>
            )}

            {tab === "models" && (
              <>
                <div className="cans-card">
                  <div
                    style={{
                      display: "flex",
                      justifyContent: "space-between",
                      alignItems: "center",
                      gap: 8,
                    }}
                  >
                    <div style={{ fontSize: 13, fontWeight: 600 }}>{s.models.hardwareTitle}</div>
                    <button
                      className="cans-btn cans-btn-soft"
                      style={{ padding: "4px 10px", fontSize: 12 }}
                      onClick={async () => {
                        await reloadModels();
                        await onRefresh();
                        setDlMsg(s.models.rescannedMsg);
                      }}
                    >
                      {s.models.refreshBtn}
                    </button>
                  </div>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {device
                      ? s.models.deviceSummary(
                          device.os,
                          device.arch,
                          ramGb,
                          device.memory_tier === "entry8_gb",
                          freeGb,
                        )
                      : s.models.detectingDevice}
                  </div>
                  <div style={{ fontSize: 11, color: "var(--p-cans-muted)" }}>
                    {s.models.manualDirLabel}{" "}
                    <code>
                      {isMac
                        ? "~/Library/Application Support/app.can.translate/models/"
                        : "%APPDATA%\\app.can.translate\\models\\"}
                    </code>
                  </div>
                  <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                    {providers
                      .filter((p) => p.kind === "lite_rt" || p.kind === "ollama")
                      .map((p) => (
                        <span key={p.provider_id} className="cans-pill">
                          <span className={`cans-dot ${p.reachable ? "" : "offline"}`} />
                          {p.provider_id}: {p.reachable ? p.version || "ready" : s.models.notReady}
                        </span>
                      ))}
                  </div>
                  <label style={{ fontSize: 12, display: "flex", alignItems: "center", gap: 6 }}>
                    <input
                      type="checkbox"
                      checked={useHf}
                      onChange={(e) => setUseHfOverride(e.target.checked)}
                    />
                    {s.models.useHfLabel}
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
                          {s.models.cancelDownload}
                        </button>
                      </div>
                    )}
                  </div>
                )}

                {recommended.map((item) => {
                  const installed = isInstalled(item.provider, item.id);
                  const tooHeavyFor8Gb =
                    device?.memory_tier === "entry8_gb" && item.min_ram_gb >= 16;
                  const loc = localizeRecommendedModel(item, uiLang);
                  return (
                    <div key={`${item.provider}-${item.id}`} className="cans-card">
                      <div
                        style={{
                          display: "flex",
                          justifyContent: "space-between",
                          alignItems: "center",
                          gap: 8,
                        }}
                      >
                        <div>
                          <strong style={{ fontSize: 13 }}>{loc.display_name}</strong>{" "}
                          <span style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                            [{item.provider} · {(item.size_bytes / (1024 * 1024 * 1024)).toFixed(2)} GiB]
                          </span>
                        </div>
                        <div style={{ display: "flex", gap: 6 }}>
                          {installed ? (
                            <>
                              <button
                                className="cans-btn cans-btn-soft"
                                style={{ padding: "5px 10px", fontSize: 12 }}
                                onClick={async () => {
                                  setDefaultProvider(item.provider);
                                  setDefaultModel(item.id);
                                  await saveGeneralSettings({
                                    defaultProvider: item.provider,
                                    defaultModel: item.id,
                                    defaultMode,
                                    ollamaUrl,
                                    historyEnabled,
                                  });
                                  await onRefresh();
                                }}
                              >
                                {s.models.setDefault}
                              </button>
                              <button
                                className="cans-btn cans-btn-danger"
                                style={{ padding: "5px 10px", fontSize: 12 }}
                                onClick={async () => {
                                  await deleteModel(item.provider, item.id);
                                  await reloadModels();
                                  await onRefresh();
                                }}
                              >
                                {s.models.deleteBtn}
                              </button>
                            </>
                          ) : (
                            <button
                              className="cans-btn cans-btn-primary"
                              style={{ padding: "5px 12px", fontSize: 12 }}
                              disabled={dlId !== null}
                              onClick={async () => {
                                setDlModel(item.id);
                                setDlPercent(0);
                                setDlMsg(s.models.preparingDownload(item.id));
                                const id = await startModelDownload(
                                  item.provider,
                                  item.id,
                                  useHf,
                                  (ev) => {
                                    if (ev.event === "progress") {
                                      setDlPercent(ev.payload.percent ?? 0);
                                      setDlMsg(s.models.downloading(item.id));
                                    } else if (ev.event === "completed") {
                                      setDlPercent(100);
                                      setDlMsg(s.models.downloadCompleted(ev.payload.model_id));
                                      setDlId(null);
                                      void reloadModels();
                                      void onRefresh();
                                    } else if (ev.event === "failed") {
                                      setDlMsg(s.models.downloadFailed(ev.payload.error));
                                      setDlId(null);
                                    } else if (ev.event === "cancelled") {
                                      setDlMsg(s.models.downloadCancelled(dlModel || item.id));
                                      setDlId(null);
                                    }
                                  },
                                );
                                setDlId(id);
                              }}
                            >
                              {s.models.downloadBtn}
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
                        {loc.role}
                      </div>
                      <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>{loc.notes}</div>
                      {tooHeavyFor8Gb && (
                        <div style={{ fontSize: 12, color: "var(--p-danger)" }}>
                          {s.models.ramWarning(ramGb)}
                        </div>
                      )}
                    </div>
                  );
                })}
              </>
            )}

            {tab === "providers" &&
              (() => {
                const activeProfile =
                  cloudProfiles.find((p) => p.id === selectedCloudId) || cloudProfiles[0];
                const verifiedList = cloudProfiles.filter((p) => p.verified && p.has_key);
                const currentCloud = cloudProfiles.find((p) => p.is_active);
                const isCustomModel =
                  activeProfile &&
                  activeProfile.suggested_models.length > 0 &&
                  !activeProfile.suggested_models.includes(editModel);
                const activeDisplayName = activeProfile
                  ? localizeCloudProviderName(activeProfile.id, activeProfile.name, uiLang)
                  : "";

                return (
                  <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                    <div className="cans-card" style={{ gap: 6 }}>
                      <div style={{ fontSize: 12 }}>
                        <strong>{s.providers.currentInUse}</strong>
                        {settings?.default_provider === "can_relate" || settings?.default_provider === "can_hub"
                          ? uiLang === "en"
                            ? `CAN RELATE Gateway (${settings.default_model === "can-relate-auto" || settings.default_model === "can-hub-auto" ? "Auto Route" : settings.default_model})`
                            : `CAN RELATE 网关 (${settings.default_model === "can-relate-auto" || settings.default_model === "can-hub-auto" ? "自动路由" : settings.default_model})`
                          : currentCloud
                            ? `${localizeCloudProviderName(currentCloud.id, currentCloud.name, uiLang)} (${currentCloud.model})`
                            : s.providers.localEngineSummary(
                                settings?.default_provider || "litert",
                                settings?.default_model || "",
                              )}
                      </div>
                      <div
                        style={{
                          fontSize: 12,
                          display: "flex",
                          alignItems: "center",
                          gap: 6,
                          flexWrap: "wrap",
                        }}
                      >
                        <strong>{s.providers.verifiedApis}</strong>
                        {verifiedList.length === 0 ? (
                          <span style={{ color: "var(--p-cans-muted)" }}>
                            {s.providers.noneVerified}
                          </span>
                        ) : (
                          verifiedList.map((v) => (
                            <span key={v.id} className="cans-pill">
                              <span className="cans-dot" />
                              {localizeCloudProviderName(v.id, v.name, uiLang)} · {v.model}
                            </span>
                          ))
                        )}
                      </div>
                    </div>

                    <div
                      className="cans-card"
                      style={{
                        display: "flex",
                        flexDirection: "column",
                        gap: 8,
                        padding: "10px 12px",
                      }}
                    >
                      <div
                        style={{
                          display: "flex",
                          alignItems: "center",
                          justifyContent: "space-between",
                          gap: 10,
                          flexWrap: "wrap",
                        }}
                      >
                        <div style={{ display: "flex", flexDirection: "column", gap: 3, minWidth: 0 }}>
                          <div style={{ display: "flex", alignItems: "center", gap: 6, fontSize: 13 }}>
                            <span
                              style={{
                                width: 7,
                                height: 7,
                                borderRadius: "50%",
                                flexShrink: 0,
                                background: canHub?.available ? "#15803d" : "#a1a1aa",
                              }}
                            />
                            <strong>
                              {uiLang === "en" ? "CAN RELATE Gateway API" : "CAN RELATE 网关 API"}
                            </strong>
                            <span style={{ fontSize: 11, color: "var(--p-cans-muted)" }}>
                              {uiLang === "en"
                                ? "Unified local & cross-device AI"
                                : "统一调用本机或跨设备 AI，无需填写密钥"}
                            </span>
                          </div>
                          <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                            {canHub?.detail ||
                              (uiLang === "en"
                                ? "Detecting local CAN RELATE..."
                                : "正在检测本机 CAN RELATE...")}
                          </div>
                        </div>

                        <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
                          {canHub?.available && canHub.models.length > 1 && (
                            <select
                              className="cans-select"
                              style={{ fontSize: 12, padding: "4px 8px", maxWidth: 180 }}
                              value={canHubModel}
                              onChange={(e) => setCanHubModel(e.target.value)}
                            >
                              {canHub.models.map((m) => (
                                <option key={m.id} value={m.id}>
                                  {m.id === "can-relate-auto" || m.id === "can-hub-auto"
                                    ? uiLang === "en"
                                      ? "Auto Route"
                                      : "自动路由"
                                    : m.id}
                                </option>
                              ))}
                            </select>
                          )}

                          {canHub?.active && canHub.active_model === canHubModel ? (
                            <span
                              style={{
                                fontSize: 11,
                                padding: "3px 8px",
                                borderRadius: 6,
                                background: "#15803d",
                                color: "#fff",
                              }}
                            >
                              {s.providers.activeBadge}
                            </span>
                          ) : canHub?.available ? (
                            <button
                              className="cans-btn primary"
                              style={{ fontSize: 12, padding: "5px 10px" }}
                              disabled={canHubBusy}
                              onClick={async () => {
                                setCanHubBusy(true);
                                setCanHubFeedback("");
                                try {
                                  const st = await activateCanHubProvider(canHubModel);
                                  setCanHub(st);
                                  setDefaultProvider("can_relate");
                                  setDefaultModel(st.active_model);
                                  await reloadCloudProfiles();
                                  await onRefresh();
                                } catch (e) {
                                  setCanHubFeedback(String(e));
                                } finally {
                                  setCanHubBusy(false);
                                }
                              }}
                            >
                              {canHubBusy
                                ? uiLang === "en"
                                  ? "Switching..."
                                  : "切换中..."
                                : uiLang === "en"
                                  ? "Use CAN RELATE"
                                  : "一键启用"}
                            </button>
                          ) : (
                            <button
                              className="cans-btn"
                              style={{ fontSize: 12, padding: "5px 10px" }}
                              disabled={canHubBusy}
                              onClick={async () => {
                                setCanHubBusy(true);
                                setCanHubFeedback("");
                                await reloadCanHub();
                                setCanHubBusy(false);
                              }}
                            >
                              {uiLang === "en" ? "Retry" : "重新检测"}
                            </button>
                          )}
                        </div>
                      </div>
                      {canHubFeedback && (
                        <div style={{ fontSize: 12, color: "#b91c1c" }}>{canHubFeedback}</div>
                      )}
                    </div>

                    <div style={{ display: "flex", gap: 12, minHeight: 330 }}>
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
                          const pName = localizeCloudProviderName(p.id, p.name, uiLang);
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
                                {pName}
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
                                  {s.providers.activeBadge}
                                </span>
                              )}
                            </button>
                          );
                        })}
                      </div>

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
                              <strong style={{ fontSize: 14 }}>{activeDisplayName}</strong>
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
                                  ? s.providers.statusActive
                                  : activeProfile.verified
                                    ? s.providers.statusVerified
                                    : s.providers.statusUnconfigured}
                              </span>
                            </div>

                            <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                              {s.providers.apiKeyLabel}
                            </label>
                            <div style={{ display: "flex", gap: 6 }}>
                              <input
                                className="cans-input"
                                style={{ flex: 1 }}
                                type={showKey ? "text" : "password"}
                                placeholder={
                                  activeProfile.verified
                                    ? s.providers.apiKeyVerifiedPlaceholder
                                    : s.providers.apiKeyPlaceholder(activeDisplayName)
                                }
                                value={editKey}
                                onChange={(e) => setEditKey(e.target.value)}
                              />
                              <button
                                className="cans-icon-btn"
                                onClick={() => setShowKey((prev) => !prev)}
                                title={s.providers.toggleKeyTitle}
                              >
                                {showKey ? s.providers.hide : s.providers.show}
                              </button>
                            </div>

                            <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                              {s.providers.baseUrlLabel}
                            </label>
                            <input
                              className="cans-input"
                              value={editBaseUrl}
                              onChange={(e) => setEditBaseUrl(e.target.value)}
                              placeholder="https://..."
                            />

                            <label style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                              {s.providers.selectModelLabel}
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
                                {activeProfile.suggested_models.map((item) => (
                                  <option key={item} value={item}>
                                    {item}
                                  </option>
                                ))}
                                <option value="__custom__">{s.providers.customModelOption}</option>
                              </select>
                            )}
                            {(activeProfile.suggested_models.length === 0 || isCustomModel) && (
                              <input
                                className="cans-input"
                                value={editModel}
                                onChange={(e) => setEditModel(e.target.value)}
                                placeholder={s.providers.customModelPlaceholder}
                              />
                            )}

                            <div style={{ display: "flex", gap: 8, flexWrap: "wrap", marginTop: 4 }}>
                              <button
                                className="cans-btn cans-btn-soft"
                                disabled={testingCloud}
                                onClick={async () => {
                                  setTestingCloud(true);
                                  setCloudFeedback(s.providers.verifyingSave);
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
                                      setCloudFeedback(s.providers.connectFailNotSaved(res.detail));
                                    }
                                  } catch (e) {
                                    setCloudFeedback(s.providers.notSavedErr(String(e)));
                                  } finally {
                                    setTestingCloud(false);
                                  }
                                }}
                              >
                                {testingCloud ? s.providers.verifying : s.providers.verifySaveBtn}
                              </button>

                              <button
                                className="cans-btn cans-btn-primary"
                                disabled={testingCloud}
                                onClick={async () => {
                                  setTestingCloud(true);
                                  setCloudFeedback(s.providers.verifyingActivate);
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
                                        s.providers.connectFailNotSwitched(res.detail),
                                      );
                                    }
                                  } catch (e) {
                                    setCloudFeedback(s.providers.switchFailErr(String(e)));
                                  } finally {
                                    setTestingCloud(false);
                                  }
                                }}
                              >
                                {testingCloud
                                  ? s.providers.verifying
                                  : s.providers.verifyActivateBtn}
                              </button>

                              {activeProfile.has_key && (
                                <button
                                  className="cans-btn cans-btn-danger"
                                  style={{ padding: "6px 10px", fontSize: 12 }}
                                  disabled={testingCloud}
                                  onClick={async () => {
                                    await deleteCloudProviderProfile(activeProfile.id);
                                    setEditKey("");
                                    setCloudFeedback(s.providers.removedKeyMsg(activeDisplayName));
                                    await reloadCloudProfiles(activeProfile.id);
                                    void onRefresh();
                                  }}
                                >
                                  {s.providers.removeKeyBtn}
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
                      placeholder={s.history.searchPlaceholder}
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
                      {s.history.clearAllBtn}
                    </button>
                  </div>
                </div>

                {historyItems.length === 0 ? (
                  <div className="cans-card" style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {s.history.empty}
                  </div>
                ) : (
                  historyItems.map((item) => (
                    <div
                      key={item.id}
                      className="cans-card"
                      style={{ cursor: onSelectHistory ? "pointer" : "default", gap: 4 }}
                      onClick={() => onSelectHistory?.(item)}
                    >
                      <div
                        style={{
                          display: "flex",
                          justifyContent: "space-between",
                          alignItems: "center",
                        }}
                      >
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
                          {s.history.deleteBtn}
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
                <div
                  style={{
                    display: "flex",
                    justifyContent: "space-between",
                    alignItems: "center",
                    gap: 8,
                  }}
                >
                  <strong style={{ fontSize: 13 }}>{s.shortcuts.title}</strong>
                  <span className="cans-pill">
                    <span
                      className={`cans-dot ${settings?.shortcut_registered ? "" : "offline"}`}
                    />
                    {settings?.shortcut_registered
                      ? s.shortcuts.active(settings.shortcut)
                      : s.shortcuts.conflict}
                  </span>
                </div>
                <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                  {s.shortcuts.descPre}
                  <code>{isMac ? "Command+Shift+T" : "Ctrl+Shift+T"}</code>
                  {s.shortcuts.descMid}
                  <code>{recommendedPreset}</code>
                  {s.shortcuts.descOr}
                  <code>Alt+Q</code>
                  {s.shortcuts.descEnd}
                </div>
                {settings?.shortcut_error && (
                  <div className="cans-status-banner" style={{ fontSize: 12 }}>
                    <span>{s.shortcuts.regFailed(settings.shortcut_error)}</span>
                  </div>
                )}
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                  {shortcutPresets.map((preset) => (
                    <button
                      key={preset}
                      className="cans-icon-btn"
                      style={{ fontSize: 11, padding: "4px 8px" }}
                      onClick={() => setShortcut(preset)}
                    >
                      {preset === recommendedPreset ? `${preset} ${s.shortcuts.recommended}` : preset}
                    </button>
                  ))}
                </div>
                <input
                  className="cans-input"
                  value={shortcut}
                  onChange={(e) => setShortcut(e.target.value)}
                  placeholder={s.shortcuts.placeholder(isMac)}
                />
                <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                  <button
                    className="cans-btn cans-btn-primary"
                    onClick={async () => {
                      try {
                        await updateGlobalShortcut(shortcut);
                        setShortcutMsg(s.shortcuts.applySuccess(shortcut));
                        await onRefresh();
                      } catch (e) {
                        setShortcutMsg(s.shortcuts.applyFail(String(e)));
                        await onRefresh();
                      }
                    }}
                  >
                    {s.shortcuts.applyBtn}
                  </button>
                  <button
                    className="cans-btn cans-btn-soft"
                    onClick={() => void triggerQuickTranslate("CAN Translate Quick Window Test")}
                  >
                    {s.shortcuts.testBtn}
                  </button>
                </div>
                {shortcutMsg && <div style={{ fontSize: 12 }}>{shortcutMsg}</div>}
              </div>
            )}

            {tab === "integrations" && (
              <>
                <details className="cans-card" open={remoteCan?.is_active ?? false} style={{ gap: 8 }}>
                  <summary
                    style={{
                      display: "flex",
                      justifyContent: "space-between",
                      alignItems: "center",
                      cursor: "pointer",
                      listStyle: "none",
                    }}
                  >
                    <strong style={{ fontSize: 13 }}>
                      {uiLang === "en"
                        ? "Cross-Device Inference (Tailscale / Optional)"
                        : "跨设备算力调用（Tailscale · 可选）"}
                    </strong>
                    <span className="cans-pill" style={{ fontSize: 11 }}>
                      {remoteCan?.is_active ? (
                        <>
                          <span className="cans-dot" />
                          {uiLang === "en" ? "Active" : "已启用"}
                        </>
                      ) : uiLang === "en" ? (
                        "Optional"
                      ) : (
                        "未启用"
                      )}
                    </span>
                  </summary>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)", marginTop: 8 }}>
                    {uiLang === "en"
                      ? "Optionally connect to another personal device running CAN Translate Service Mode or CAN RELATE over Tailscale (stays private, not a third-party cloud API)."
                      : "可选：通过私有 Tailscale 网络调用另一台个人设备上的模型（数据不出个人设备，不属于第三方云端 API；也可直接由 CAN RELATE 统一调度）。"}
                  </div>
                  {tailscalePeers.some((p) => p.online) && (
                    <div style={{ display: "flex", gap: 6, flexWrap: "wrap", alignItems: "center", marginTop: 8 }}>
                      <span style={{ fontSize: 11, color: "var(--p-cans-muted)" }}>
                        {uiLang === "en" ? "Tailscale peers:" : "选择 Tailscale 设备："}
                      </span>
                      {tailscalePeers
                        .filter((p) => p.online)
                        .map((peer) => (
                          <button
                            key={peer.hostname}
                            type="button"
                            className="cans-pill"
                            style={{ cursor: "pointer", fontSize: 11 }}
                            onClick={() => {
                              const target = peer.https_url || peer.direct_url || "";
                              if (target) setRemoteUrl(target);
                            }}
                            title={peer.https_url || peer.direct_url || ""}
                          >
                            <span className="cans-dot" />
                            {peer.hostname}
                            {peer.os ? ` (${peer.os})` : ""}
                          </button>
                        ))}
                    </div>
                  )}
                  <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 8, marginTop: 8 }}>
                    <label style={{ fontSize: 12 }}>
                      {uiLang === "en" ? "Remote Endpoint" : "远程地址 (Tailscale HTTPS / IP)"}
                      <input
                        className="cans-input"
                        style={{ marginTop: 4 }}
                        placeholder="https://windows-pc.tailnet.ts.net"
                        value={remoteUrl}
                        onChange={(e) => setRemoteUrl(e.target.value)}
                      />
                    </label>
                    <label style={{ fontSize: 12 }}>
                      {uiLang === "en" ? "API Key" : "远程 API Key"}
                      <input
                        className="cans-input"
                        type="password"
                        style={{ marginTop: 4 }}
                        placeholder={
                          remoteCan?.has_key
                            ? uiLang === "en"
                              ? "Saved (leave blank to keep)"
                              : "已保存（留空则沿用）"
                            : "can-local-..."
                        }
                        value={remoteKey}
                        onChange={(e) => setRemoteKey(e.target.value)}
                      />
                    </label>
                  </div>
                  <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap", marginTop: 8 }}>
                    <select
                      className="cans-input"
                      style={{ width: 220, fontSize: 12 }}
                      value={remoteModel}
                      onChange={(e) => setRemoteModel(e.target.value)}
                    >
                      <option value="can-translate-local">
                        {uiLang === "en" ? "Default (Remote Host Active)" : "默认（跟随远程主机当前模型）"}
                      </option>
                      {remoteModels
                        .filter((m) => m.id !== "can-translate-local")
                        .map((m) => (
                          <option key={m.id} value={m.id}>
                            {m.name}
                          </option>
                        ))}
                    </select>
                    <button
                      type="button"
                      className="cans-btn cans-btn-soft"
                      style={{ fontSize: 12 }}
                      disabled={remoteTesting}
                      onClick={async () => {
                        setRemoteTesting(true);
                        setRemoteFeedback("");
                        try {
                          const res = await testRemoteCanConnection({
                            baseUrl: remoteUrl,
                            apiKey: remoteKey || undefined,
                          });
                          if (res.reachable) {
                            setRemoteModels(res.models);
                            setRemoteFeedback(
                              uiLang === "en"
                                ? `Connected (${res.latency_ms} ms): ${res.detail}`
                                : `连接成功 (${res.latency_ms} ms)：${res.detail}`,
                            );
                          } else {
                            setRemoteFeedback(res.detail);
                          }
                        } catch (err) {
                          setRemoteFeedback(String(err));
                        } finally {
                          setRemoteTesting(false);
                        }
                      }}
                    >
                      {remoteTesting
                        ? uiLang === "en"
                          ? "Testing..."
                          : "检测中…"
                        : uiLang === "en"
                          ? "Test & Fetch Models"
                          : "测试并拉取模型"}
                    </button>
                    <button
                      type="button"
                      className="cans-btn cans-btn-primary"
                      style={{ fontSize: 12 }}
                      disabled={remoteTesting}
                      onClick={async () => {
                        setRemoteTesting(true);
                        setRemoteFeedback("");
                        try {
                          const updated = await saveRemoteCanConfig({
                            baseUrl: remoteUrl,
                            apiKey: remoteKey || undefined,
                            model: remoteModel,
                            activate: true,
                          });
                          setRemoteCan(updated);
                          setDefaultProvider("remote_can");
                          setDefaultModel(updated.model);
                          await onRefresh();
                          setRemoteFeedback(
                            uiLang === "en"
                              ? `Activated Remote Device (${updated.model})`
                              : `已切换为远程设备推理 (${updated.model})`,
                          );
                        } catch (err) {
                          setRemoteFeedback(String(err));
                        } finally {
                          setRemoteTesting(false);
                        }
                      }}
                    >
                      {uiLang === "en" ? "Verify & Activate Remote" : "验证并启用远程设备"}
                    </button>
                  </div>
                  {remoteFeedback && (
                    <div style={{ fontSize: 12, color: "var(--p-cans-muted)", marginTop: 6 }}>
                      {remoteFeedback}
                    </div>
                  )}
                </details>

                <div className="cans-card">
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                    <strong style={{ fontSize: 13 }}>
                      {uiLang === "en"
                        ? "Service Mode (Allow Other Devices via Tailscale)"
                        : "Service Mode（服务模式：供其他设备通过 Tailscale 调用）"}
                    </strong>
                    <label style={{ fontSize: 12, display: "flex", alignItems: "center", gap: 6 }}>
                      <input
                        type="checkbox"
                        checked={serviceMode?.enabled ?? false}
                        onChange={async (e) => {
                          const updated = await setServiceModeConfig({
                            enabled: e.target.checked,
                            port: serviceMode?.port,
                            bindMode: serviceMode?.bind_mode,
                          });
                          setServiceMode(updated);
                        }}
                      />
                      {uiLang === "en" ? "Enable" : "开启服务模式"}
                    </label>
                  </div>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {uiLang === "en"
                      ? "Expose this device's translation engine over Tailscale Serve so Mac, CAN PDF, CAN Word, and browser plugins can translate without downloading local models."
                      : "开启后，Mac 端 CAN Translate、CAN PDF、CAN Word 及浏览器插件可通过 Tailscale 私有网络直接调用本机模型。"}
                  </div>
                  <div
                    style={{
                      display: "grid",
                      gridTemplateColumns: "110px 1fr auto",
                      gap: 8,
                      alignItems: "center",
                      fontSize: 12,
                    }}
                  >
                    <span style={{ color: "var(--p-cans-muted)" }}>
                      {uiLang === "en" ? "Access Mode" : "暴露方式"}
                    </span>
                    <select
                      className="cans-input"
                      style={{ fontSize: 12 }}
                      value={serviceMode?.bind_mode || "loopback"}
                      onChange={async (e) => {
                        const updated = await setServiceModeConfig({
                          enabled: serviceMode?.enabled ?? true,
                          port: serviceMode?.port,
                          bindMode: e.target.value,
                        });
                        setServiceMode(updated);
                      }}
                    >
                      <option value="loopback">
                        {uiLang === "en"
                          ? "Tailscale Serve (127.0.0.1 + HTTPS)"
                          : "Tailscale Serve（127.0.0.1 + 自动 HTTPS）"}
                      </option>
                      <option value="network">
                        {uiLang === "en"
                          ? "Direct Tailnet IP (Tailscale only)"
                          : "Tailnet IP 直连（仅 Tailscale）"}
                      </option>
                    </select>
                    <span className="cans-pill" style={{ fontSize: 11 }}>
                      <span className="cans-dot" />
                      {serviceMode?.running
                        ? `${serviceMode.bind_host}:${serviceMode.port}`
                        : uiLang === "en"
                          ? "Stopped"
                          : "未启动"}
                    </span>

                    {serviceMode?.direct_endpoint && (
                      <>
                        <span style={{ color: "var(--p-cans-muted)" }}>
                          {uiLang === "en" ? "Direct URL" : "直连地址"}
                        </span>
                        <code>{serviceMode.direct_endpoint}</code>
                        <button
                          className="cans-btn cans-btn-soft"
                          style={{ fontSize: 11, padding: "4px 8px" }}
                          onClick={async () => {
                            if (!serviceMode.direct_endpoint) return;
                            await navigator.clipboard.writeText(serviceMode.direct_endpoint);
                            setCopiedSnippet("direct-url");
                            setTimeout(() => setCopiedSnippet(null), 1500);
                          }}
                        >
                          {copiedSnippet === "direct-url"
                            ? uiLang === "en" ? "Copied" : "已复制"
                            : uiLang === "en" ? "Copy" : "复制"}
                        </button>
                      </>
                    )}

                    <span style={{ color: "var(--p-cans-muted)" }}>Tailscale</span>
                    <span>
                      {serviceMode?.tailscale.running ? (
                        <code>
                          {serviceMode.tailscale.https_url ||
                            serviceMode.tailscale.tailnet_ip ||
                            "Running"}
                        </code>
                      ) : serviceMode?.tailscale.installed ? (
                        <span style={{ color: "var(--p-cans-muted)" }}>
                          {uiLang === "en" ? "Installed (not running)" : "已安装（未连接 Tailnet）"}
                        </span>
                      ) : (
                        <span style={{ color: "var(--p-cans-muted)" }}>
                          {uiLang === "en" ? "Tailscale CLI not detected" : "未检测到 Tailscale CLI"}
                        </span>
                      )}
                    </span>
                    <span />

                    <span style={{ color: "var(--p-cans-muted)" }}>Tailscale Serve</span>
                    <code>
                      {serviceMode?.tailscale_serve_cmd ||
                        "tailscale serve --bg http://127.0.0.1:17890"}
                    </code>
                    <button
                      className="cans-btn cans-btn-soft"
                      style={{ fontSize: 11, padding: "4px 8px" }}
                      onClick={async () => {
                        await navigator.clipboard.writeText(
                          serviceMode?.tailscale_serve_cmd ||
                            "tailscale serve --bg http://127.0.0.1:17890",
                        );
                        setCopiedSnippet("tailscale-cmd");
                        setTimeout(() => setCopiedSnippet(null), 1500);
                      }}
                    >
                      {copiedSnippet === "tailscale-cmd"
                        ? uiLang === "en"
                          ? "Copied"
                          : "已复制"
                        : uiLang === "en"
                          ? "Copy"
                          : "复制"}
                    </button>

                    <span style={{ color: "var(--p-cans-muted)" }}>API Key</span>
                    <code style={{ wordBreak: "break-all" }}>
                      {serviceMode?.api_key || localApi?.api_key || "can-local-..."}
                    </code>
                    <div style={{ display: "flex", gap: 6 }}>
                      <button
                        className="cans-btn cans-btn-soft"
                        style={{ fontSize: 11, padding: "4px 8px" }}
                        onClick={async () => {
                          const key = serviceMode?.api_key || localApi?.api_key;
                          if (!key) return;
                          await navigator.clipboard.writeText(key);
                          setCopiedSnippet("svc-api-key");
                          setTimeout(() => setCopiedSnippet(null), 1500);
                        }}
                      >
                        {copiedSnippet === "svc-api-key"
                          ? uiLang === "en" ? "Copied" : "已复制"
                          : uiLang === "en" ? "Copy" : "复制"}
                      </button>
                      <button
                        className="cans-btn cans-btn-soft"
                        style={{ fontSize: 11, padding: "4px 8px" }}
                        onClick={async () => {
                          const updated = await regenerateLocalApiKey();
                          setLocalApi(updated);
                          const svc = await getServiceModeInfo();
                          setServiceMode(svc);
                        }}
                      >
                        {uiLang === "en" ? "Reset" : "重置"}
                      </button>
                    </div>
                  </div>
                </div>

                <div className="cans-card">
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                    <strong style={{ fontSize: 13 }}>
                      {uiLang === "en"
                        ? "Local OpenAI-Compatible API (Chrome / Dia / Immersive Translate)"
                        : "本地 OpenAI 兼容 API（Chrome / Dia / 沉浸式翻译）"}
                    </strong>
                    <label style={{ fontSize: 12, display: "flex", alignItems: "center", gap: 6 }}>
                      <input
                        type="checkbox"
                        checked={localApi?.enabled ?? true}
                        onChange={async (e) => {
                          const updated = await setLocalApiEnabled(e.target.checked);
                          setLocalApi(updated);
                        }}
                      />
                      {uiLang === "en" ? "Enable" : "启用"}
                    </label>
                  </div>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {uiLang === "en"
                      ? "Point Immersive Translate, Dia custom providers, Bob, or Raycast to this local loopback endpoint to reuse your offline Gemma 4 model."
                      : "在沉浸式翻译、Dia 自定义接口、Bob 或 Raycast 中填入以下本机地址与密钥，即可直接复用本地离线 Gemma 4 模型。"}
                  </div>
                  <div
                    style={{
                      display: "grid",
                      gridTemplateColumns: "90px 1fr auto",
                      gap: 8,
                      alignItems: "center",
                      fontSize: 12,
                    }}
                  >
                    <span style={{ color: "var(--p-cans-muted)" }}>Base URL</span>
                    <code>{localApi?.base_url || "http://127.0.0.1:17890/v1"}</code>
                    <button
                      className="cans-btn cans-btn-soft"
                      style={{ fontSize: 11, padding: "4px 8px" }}
                      onClick={async () => {
                        await navigator.clipboard.writeText(
                          localApi?.base_url || "http://127.0.0.1:17890/v1",
                        );
                        setCopiedSnippet("api-url");
                        setTimeout(() => setCopiedSnippet(null), 1500);
                      }}
                    >
                      {copiedSnippet === "api-url"
                        ? uiLang === "en" ? "Copied" : "已复制"
                        : uiLang === "en" ? "Copy" : "复制"}
                    </button>

                    <span style={{ color: "var(--p-cans-muted)" }}>Model</span>
                    <code>{localApi?.model_id || "can-translate-local"}</code>
                    <button
                      className="cans-btn cans-btn-soft"
                      style={{ fontSize: 11, padding: "4px 8px" }}
                      onClick={async () => {
                        await navigator.clipboard.writeText(
                          localApi?.model_id || "can-translate-local",
                        );
                        setCopiedSnippet("api-model");
                        setTimeout(() => setCopiedSnippet(null), 1500);
                      }}
                    >
                      {copiedSnippet === "api-model"
                        ? uiLang === "en" ? "Copied" : "已复制"
                        : uiLang === "en" ? "Copy" : "复制"}
                    </button>

                    <span style={{ color: "var(--p-cans-muted)" }}>API Key</span>
                    <code style={{ wordBreak: "break-all" }}>
                      {localApi?.api_key || "can-local-..."}
                    </code>
                    <div style={{ display: "flex", gap: 6 }}>
                      <button
                        className="cans-btn cans-btn-soft"
                        style={{ fontSize: 11, padding: "4px 8px" }}
                        onClick={async () => {
                          if (!localApi?.api_key) return;
                          await navigator.clipboard.writeText(localApi.api_key);
                          setCopiedSnippet("api-key");
                          setTimeout(() => setCopiedSnippet(null), 1500);
                        }}
                      >
                        {copiedSnippet === "api-key"
                          ? uiLang === "en" ? "Copied" : "已复制"
                          : uiLang === "en" ? "Copy" : "复制"}
                      </button>
                      <button
                        className="cans-btn cans-btn-soft"
                        style={{ fontSize: 11, padding: "4px 8px" }}
                        onClick={async () => {
                          const updated = await regenerateLocalApiKey();
                          setLocalApi(updated);
                        }}
                      >
                        {uiLang === "en" ? "Reset" : "重置"}
                      </button>
                    </div>
                  </div>
                </div>

                <div className="cans-card">
                  <strong style={{ fontSize: 13 }}>
                    {uiLang === "en"
                      ? "CAN Browser Extension Bridge (Chrome / Dia / Arc)"
                      : "CAN 浏览器插件桥接（Chrome / Dia / Arc）"}
                  </strong>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {uiLang === "en"
                      ? "Register the Native Messaging bridge so the CAN TRANSLATE browser extension authenticates automatically and wakes the local engine on demand."
                      : "安装 Native Messaging 桥接后，Chrome 或 Dia 里的 CAN TRANSLATE 插件无需手动填写密钥，且桌面端未打开时也能自动静默唤醒。"}
                  </div>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {uiLang === "en" ? "Registered browsers: " : "已注册浏览器："}
                    <strong>
                      {localApi?.installed_browsers?.length
                        ? localApi.installed_browsers.join("、")
                        : uiLang === "en"
                          ? "Not installed yet"
                          : "尚未安装"}
                    </strong>
                  </div>
                  <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                    <button
                      className="cans-btn cans-btn-primary"
                      style={{ fontSize: 12, padding: "6px 12px" }}
                      disabled={bridgeBusy}
                      onClick={async () => {
                        setBridgeBusy(true);
                        setBridgeMsg("");
                        try {
                          const res = await installBrowserBridge();
                          const updated = await getLocalApiInfo();
                          setLocalApi(updated);
                          setBridgeMsg(
                            uiLang === "en"
                              ? `Bridge installed for: ${res.installed_browsers.join(", ")}`
                              : `已为以下浏览器完成桥接注册：${res.installed_browsers.join("、")}`,
                          );
                        } catch (err) {
                          setBridgeMsg(String(err));
                        } finally {
                          setBridgeBusy(false);
                        }
                      }}
                    >
                      {bridgeBusy
                        ? uiLang === "en" ? "Installing..." : "注册中…"
                        : uiLang === "en"
                          ? "Install Chrome / Dia Bridge"
                          : "一键安装 Chrome / Dia 浏览器桥接"}
                    </button>
                    {bridgeMsg && (
                      <span style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>{bridgeMsg}</span>
                    )}
                  </div>
                </div>

                <div className="cans-card">
                  <strong style={{ fontSize: 13 }}>{s.integrations.cliTitle}</strong>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {s.integrations.cliPathLabel}{" "}
                    <code>{settings?.cli_path || defaultCliName}</code>
                  </div>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {s.integrations.cliDescPre}
                    <strong>CAN PDF</strong> (<code>{defaultCanPdfName}</code>)
                    {s.integrations.cliDescMid}
                    <code>--json</code>
                    {s.integrations.cliDescPost}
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
                  >{`canpdf text paper.pdf --pages 1-2 | "${settings?.cli_path || defaultCliName}" translate --to ${cliTargetLang} --mode academic`}</pre>
                  <button
                    className="cans-btn cans-btn-soft"
                    style={{ alignSelf: "flex-start", fontSize: 12, padding: "5px 10px" }}
                    onClick={async () => {
                      const cmd = `canpdf text paper.pdf --pages 1-2 | "${settings?.cli_path || defaultCliName}" translate --to ${cliTargetLang} --mode academic`;
                      await navigator.clipboard.writeText(cmd);
                      setCopiedSnippet("cli");
                      setTimeout(() => setCopiedSnippet(null), 1500);
                    }}
                  >
                    {copiedSnippet === "cli" ? s.integrations.copiedCli : s.integrations.copyCli}
                  </button>
                </div>

                <div className="cans-card">
                  <strong style={{ fontSize: 13 }}>{s.integrations.mcpTitle}</strong>
                  <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                    {s.integrations.mcpDesc}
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
                          command: settings?.cli_path || defaultCliName,
                          args: ["mcp"],
                        },
                        canpdf: {
                          command: isMac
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
                              command: settings?.cli_path || defaultCliName,
                              args: ["mcp"],
                            },
                            canpdf: {
                              command: isMac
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
                    {copiedSnippet === "mcp" ? s.integrations.copiedMcp : s.integrations.copyMcp}
                  </button>
                </div>
              </>
            )}

            {tab === "privacy" && (
              <div className="cans-card">
                <strong style={{ fontSize: 13 }}>{s.privacy.title}</strong>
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
                  {s.privacy.saveHistoryLabel}
                </label>
                <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>
                  {s.privacy.bullet1}
                  <br />
                  {s.privacy.bullet2}
                  <br />
                  {s.privacy.bullet3}
                </div>
                <button
                  className="cans-btn cans-btn-danger"
                  style={{ alignSelf: "flex-start" }}
                  onClick={async () => {
                    await clearAllHistory();
                  }}
                >
                  {s.privacy.clearHistoryBtn}
                </button>
              </div>
            )}

            {tab === "about" && (
              <div className="cans-card">
                <strong style={{ fontSize: 15 }}>CAN TRANSLATE v0.1.3</strong>
                <div style={{ fontSize: 13, color: "var(--p-cans-muted)" }}>{s.about.tagline}</div>
                <div style={{ fontSize: 12, color: "var(--p-cans-muted)" }}>{s.about.stack}</div>
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
