pub mod credentials;

pub use credentials::{CredentialStore, OsCredentialStore};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderRecord {
    pub id: String,
    pub provider_type: String,
    pub name: String,
    pub base_url: Option<String>,
    pub enabled: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryRecord {
    pub id: String,
    pub source_text: String,
    pub translated_text: String,
    pub source_language: Option<String>,
    pub target_language: Option<String>,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    pub mode: Option<String>,
    pub created_at: String,
}

pub struct LocalStorage {
    conn: Mutex<Connection>,
}

impl LocalStorage {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path).map_err(|e| format!("打开本地数据库失败：{e}"))?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.migrate()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self, String> {
        let conn =
            Connection::open_in_memory().map_err(|e| format!("打开内存数据库失败：{e}"))?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁定异常".to_string())?;
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS providers (
                id TEXT PRIMARY KEY,
                type TEXT NOT NULL,
                name TEXT NOT NULL,
                base_url TEXT,
                enabled BOOLEAN NOT NULL DEFAULT TRUE,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS models (
                id TEXT PRIMARY KEY,
                provider_id TEXT NOT NULL,
                model_name TEXT NOT NULL,
                is_default BOOLEAN NOT NULL DEFAULT FALSE,
                is_installed BOOLEAN NOT NULL DEFAULT FALSE,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS translation_history (
                id TEXT PRIMARY KEY,
                source_text TEXT NOT NULL,
                translated_text TEXT NOT NULL,
                source_language TEXT,
                target_language TEXT,
                provider_id TEXT,
                model_id TEXT,
                mode TEXT,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            ",
        )
        .map_err(|e| format!("数据库迁移失败：{e}"))
    }

    pub fn upsert_provider(
        &self,
        id: &str,
        provider_type: &str,
        name: &str,
        base_url: Option<&str>,
        enabled: bool,
    ) -> Result<(), String> {
        let now = now_timestamp();
        let conn = self.conn.lock().map_err(|_| "数据库锁定异常".to_string())?;
        conn.execute(
            "
            INSERT INTO providers (id, type, name, base_url, enabled, created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
            ON CONFLICT(id) DO UPDATE SET
                type = excluded.type,
                name = excluded.name,
                base_url = excluded.base_url,
                enabled = excluded.enabled,
                updated_at = excluded.updated_at
            ",
            params![id, provider_type, name, base_url, enabled, now],
        )
        .map_err(|e| format!("保存供应商配置失败：{e}"))?;
        Ok(())
    }

    pub fn list_providers(&self) -> Result<Vec<ProviderRecord>, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁定异常".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, type, name, base_url, enabled, created_at, updated_at FROM providers ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok(ProviderRecord {
                    id: row.get(0)?,
                    provider_type: row.get(1)?,
                    name: row.get(2)?,
                    base_url: row.get(3)?,
                    enabled: row.get(4)?,
                    created_at: row.get(5)?,
                    updated_at: row.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;

        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        let now = now_timestamp();
        let conn = self.conn.lock().map_err(|_| "数据库锁定异常".to_string())?;
        conn.execute(
            "
            INSERT INTO app_settings (key, value, updated_at)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(key) DO UPDATE SET
                value = excluded.value,
                updated_at = excluded.updated_at
            ",
            params![key, value, now],
        )
        .map_err(|e| format!("保存设置失败：{e}"))?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁定异常".to_string())?;
        let mut stmt = conn
            .prepare("SELECT value FROM app_settings WHERE key = ?1")
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query(params![key]).map_err(|e| e.to_string())?;
        if let Some(row) = rows.next().map_err(|e| e.to_string())? {
            let val: String = row.get(0).map_err(|e| e.to_string())?;
            Ok(Some(val))
        } else {
            Ok(None)
        }
    }

    pub fn is_history_enabled(&self) -> bool {
        self.get_setting("privacy.history_enabled")
            .ok()
            .flatten()
            .map(|v| v != "false")
            .unwrap_or(true)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_history(
        &self,
        source_text: &str,
        translated_text: &str,
        source_language: Option<&str>,
        target_language: Option<&str>,
        provider_id: Option<&str>,
        model_id: Option<&str>,
        mode: Option<&str>,
    ) -> Result<Option<String>, String> {
        if !self.is_history_enabled() {
            return Ok(None);
        }
        let id = Uuid::new_v4().to_string();
        let now = now_timestamp();
        let conn = self.conn.lock().map_err(|_| "数据库锁定异常".to_string())?;
        conn.execute(
            "
            INSERT INTO translation_history
            (id, source_text, translated_text, source_language, target_language, provider_id, model_id, mode, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ",
            params![
                id,
                source_text,
                translated_text,
                source_language,
                target_language,
                provider_id,
                model_id,
                mode,
                now
            ],
        )
        .map_err(|e| format!("保存翻译历史失败：{e}"))?;
        Ok(Some(id))
    }

    pub fn list_history(&self, query: Option<&str>, limit: usize) -> Result<Vec<HistoryRecord>, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁定异常".to_string())?;
        let lim = limit.clamp(1, 500) as i64;

        let mut records = Vec::new();
        if let Some(q) = query.map(str::trim).filter(|s| !s.is_empty()) {
            let pattern = format!("%{q}%");
            let mut stmt = conn
                .prepare(
                    "SELECT id, source_text, translated_text, source_language, target_language, provider_id, model_id, mode, created_at
                     FROM translation_history
                     WHERE source_text LIKE ?1 OR translated_text LIKE ?1
                     ORDER BY rowid DESC LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![pattern, lim], map_history_row)
                .map_err(|e| e.to_string())?;
            for r in rows {
                records.push(r.map_err(|e| e.to_string())?);
            }
        } else {
            let mut stmt = conn
                .prepare(
                    "SELECT id, source_text, translated_text, source_language, target_language, provider_id, model_id, mode, created_at
                     FROM translation_history
                     ORDER BY rowid DESC LIMIT ?1",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![lim], map_history_row)
                .map_err(|e| e.to_string())?;
            for r in rows {
                records.push(r.map_err(|e| e.to_string())?);
            }
        }
        Ok(records)
    }

    pub fn delete_history_entry(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁定异常".to_string())?;
        conn.execute("DELETE FROM translation_history WHERE id = ?1", params![id])
            .map_err(|e| format!("删除历史记录失败：{e}"))?;
        Ok(())
    }

    pub fn clear_history(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁定异常".to_string())?;
        conn.execute("DELETE FROM translation_history", [])
            .map_err(|e| format!("清空历史记录失败：{e}"))?;
        Ok(())
    }
}

fn map_history_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryRecord> {
    Ok(HistoryRecord {
        id: row.get(0)?,
        source_text: row.get(1)?,
        translated_text: row.get(2)?,
        source_language: row.get(3)?,
        target_language: row.get(4)?,
        provider_id: row.get(5)?,
        model_id: row.get(6)?,
        mode: row.get(7)?,
        created_at: row.get(8)?,
    })
}

fn now_timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    secs.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_searches_and_clears_history_and_respects_privacy_toggle() {
        let store = LocalStorage::open_in_memory().unwrap();
        let id = store
            .add_history(
                "Hello",
                "你好",
                Some("en"),
                Some("zh-CN"),
                Some("litert"),
                Some("gemma-4-E2B-it.litertlm"),
                Some("faithful"),
            )
            .unwrap()
            .unwrap();

        let found = store.list_history(Some("你好"), 20).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, id);

        store.set_setting("privacy.history_enabled", "false").unwrap();
        let skipped = store
            .add_history("Private", "私密", None, None, None, None, None)
            .unwrap();
        assert!(skipped.is_none());

        store.delete_history_entry(&id).unwrap();
        assert!(store.list_history(None, 20).unwrap().is_empty());
    }
}
