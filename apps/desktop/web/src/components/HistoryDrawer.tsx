import { useEffect, useState } from "react";
import { clearAllHistory, deleteHistoryItem, listHistory } from "../tauri";
import type { HistoryRecord } from "../types";

interface Props {
  open: boolean;
  onClose: () => void;
  onSelect: (item: HistoryRecord) => void;
}

export function HistoryDrawer({ open, onClose, onSelect }: Props) {
  const [query, setQuery] = useState("");
  const [items, setItems] = useState<HistoryRecord[]>([]);

  const reload = async (q?: string) => {
    try {
      const list = await listHistory(q);
      setItems(list);
    } catch {
      setItems([]);
    }
  };

  useEffect(() => {
    if (open) {
      void reload(query);
    }
  }, [open, query]);

  if (!open) return null;

  return (
    <div className="cans-drawer-wrap" onClick={onClose}>
      <aside className="cans-drawer" onClick={(e) => e.stopPropagation()}>
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
          <strong style={{ fontSize: 15 }}>翻译历史</strong>
          <div style={{ display: "flex", gap: 6 }}>
            <button
              className="cans-icon-btn"
              onClick={async () => {
                await clearAllHistory();
                await reload(query);
              }}
            >
              清空
            </button>
            <button className="cans-icon-btn" onClick={onClose}>
              关闭
            </button>
          </div>
        </div>

        <input
          className="cans-input"
          placeholder="搜索原文或译文..."
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />

        <div style={{ flex: 1, overflowY: "auto", display: "flex", flexDirection: "column", gap: 8 }}>
          {items.length === 0 ? (
            <div style={{ color: "var(--p-cans-muted)", fontSize: 13, padding: 12 }}>
              暂无翻译历史记录。
            </div>
          ) : (
            items.map((item) => (
              <div
                key={item.id}
                className="cans-card"
                style={{ cursor: "pointer" }}
                onClick={() => {
                  onSelect(item);
                  onClose();
                }}
              >
                <div style={{ fontSize: 12, color: "var(--p-cans-muted)", display: "flex", justifyContent: "space-between" }}>
                  <span>
                    {item.source_language || "auto"} → {item.target_language || "target"} · {item.model_id || ""}
                  </span>
                  <button
                    className="cans-icon-btn"
                    style={{ padding: "2px 6px", fontSize: 11 }}
                    onClick={async (e) => {
                      e.stopPropagation();
                      await deleteHistoryItem(item.id);
                      await reload(query);
                    }}
                  >
                    删除
                  </button>
                </div>
                <div style={{ fontSize: 13, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                  {item.source_text}
                </div>
                <div style={{ fontSize: 13, color: "var(--p-cans-accent)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                  {item.translated_text}
                </div>
              </div>
            ))
          )}
        </div>
      </aside>
    </div>
  );
}
