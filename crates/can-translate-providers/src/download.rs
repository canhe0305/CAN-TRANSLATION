use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "payload", rename_all = "snake_case")]
pub enum DownloadEvent {
    Started {
        model_id: String,
        total_bytes: Option<u64>,
    },
    Progress {
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        percent: Option<f32>,
    },
    Completed {
        model_id: String,
        path: String,
        total_bytes: u64,
    },
    Cancelled {
        model_id: String,
        partial_bytes: u64,
    },
    Failed {
        model_id: String,
        error: String,
    },
}

pub fn delete_litert_model(models_dir: &Path, model_id: &str) -> Result<(), String> {
    if model_id.contains("..") || model_id.contains('/') || model_id.contains('\\') {
        return Err(format!("非法模型文件名：{model_id}"));
    }
    let target = models_dir.join(model_id);
    if target.exists() {
        std::fs::remove_file(&target).map_err(|e| format!("删除模型失败：{e}"))?;
    }
    let part = models_dir.join(format!("{model_id}.part"));
    if part.exists() {
        let _ = std::fs::remove_file(part);
    }
    Ok(())
}

/// Downloads a model file with HTTP Range resume, real-time progress events,
/// and cooperative cancellation. Only runs when explicitly requested by the user.
pub async fn download_model_with_progress(
    model_id: String,
    url: String,
    models_dir: PathBuf,
    cancel_token: CancellationToken,
) -> mpsc::Receiver<DownloadEvent> {
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(async move {
        if let Err(err) = std::fs::create_dir_all(&models_dir) {
            let _ = tx
                .send(DownloadEvent::Failed {
                    model_id,
                    error: format!("无法创建模型目录：{err}"),
                })
                .await;
            return;
        }

        let dest = models_dir.join(&model_id);
        let part = models_dir.join(format!("{model_id}.part"));
        let existing_len = part.metadata().map(|m| m.len()).unwrap_or(0);

        let client = match reqwest::Client::builder().build() {
            Ok(c) => c,
            Err(e) => {
                let _ = tx
                    .send(DownloadEvent::Failed {
                        model_id,
                        error: format!("HTTP 客户端初始化失败：{e}"),
                    })
                    .await;
                return;
            }
        };

        let mut req = client.get(&url);
        if existing_len > 0 {
            req = req.header("Range", format!("bytes={existing_len}-"));
        }

        let resp = tokio::select! {
            _ = cancel_token.cancelled() => {
                let _ = tx.send(DownloadEvent::Cancelled { model_id, partial_bytes: existing_len }).await;
                return;
            }
            r = req.send() => r,
        };

        let resp = match resp {
            Ok(r) => r,
            Err(e) => {
                let _ = tx
                    .send(DownloadEvent::Failed {
                        model_id,
                        error: format!("下载连接失败：{e}"),
                    })
                    .await;
                return;
            }
        };

        if !resp.status().is_success() {
            let _ = tx
                .send(DownloadEvent::Failed {
                    model_id,
                    error: format!("下载失败：HTTP {}", resp.status().as_u16()),
                })
                .await;
            return;
        }

        let is_partial = resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        let base_offset = if is_partial { existing_len } else { 0 };
        let total_bytes = resp.content_length().map(|len| base_offset + len);

        let _ = tx
            .send(DownloadEvent::Started {
                model_id: model_id.clone(),
                total_bytes,
            })
            .await;

        let mut file = match tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(is_partial)
            .truncate(!is_partial)
            .open(&part)
            .await
        {
            Ok(f) => f,
            Err(e) => {
                let _ = tx
                    .send(DownloadEvent::Failed {
                        model_id,
                        error: format!("无法写入临时文件：{e}"),
                    })
                    .await;
                return;
            }
        };

        let mut downloaded = base_offset;
        let mut last_reported = downloaded;
        let mut stream = resp.bytes_stream();

        loop {
            let next = tokio::select! {
                _ = cancel_token.cancelled() => {
                    let _ = file.flush().await;
                    let _ = tx.send(DownloadEvent::Cancelled { model_id, partial_bytes: downloaded }).await;
                    return;
                }
                chunk = stream.next() => chunk,
            };

            let Some(chunk_res) = next else {
                break;
            };

            let bytes = match chunk_res {
                Ok(b) => b,
                Err(e) => {
                    let _ = tx
                        .send(DownloadEvent::Failed {
                            model_id,
                            error: format!("下载流中断：{e}"),
                        })
                        .await;
                    return;
                }
            };

            if let Err(e) = file.write_all(&bytes).await {
                let _ = tx
                    .send(DownloadEvent::Failed {
                        model_id,
                        error: format!("写入磁盘失败：{e}"),
                    })
                    .await;
                return;
            }

            downloaded += bytes.len() as u64;
            if downloaded.saturating_sub(last_reported) >= 512 * 1024 {
                last_reported = downloaded;
                let percent = total_bytes
                    .filter(|&t| t > 0)
                    .map(|t| (downloaded as f32 / t as f32) * 100.0);
                let _ = tx
                    .send(DownloadEvent::Progress {
                        downloaded_bytes: downloaded,
                        total_bytes,
                        percent,
                    })
                    .await;
            }
        }

        if let Err(e) = file.flush().await {
            let _ = tx
                .send(DownloadEvent::Failed {
                    model_id,
                    error: format!("刷盘失败：{e}"),
                })
                .await;
            return;
        }
        drop(file);

        if let Err(e) = tokio::fs::rename(&part, &dest).await {
            let _ = tx
                .send(DownloadEvent::Failed {
                    model_id,
                    error: format!("重命名模型文件失败：{e}"),
                })
                .await;
            return;
        }

        let _ = tx
            .send(DownloadEvent::Completed {
                model_id,
                path: dest.to_string_lossy().into_owned(),
                total_bytes: downloaded,
            })
            .await;
    });

    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal_on_delete() {
        let err = delete_litert_model(Path::new("."), "../secret.litertlm").unwrap_err();
        assert!(err.contains("非法模型文件名"));
    }
}
