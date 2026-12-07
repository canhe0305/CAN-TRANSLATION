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

        let client = match reqwest::Client::builder()
            .user_agent("CAN-Translate/0.1.0")
            .connect_timeout(std::time::Duration::from_secs(20))
            .build()
        {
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

        const MAX_RETRIES: u32 = 6;
        let mut attempt: u32 = 0;
        let mut started_sent = false;
        let mut downloaded: u64;

        loop {
            let existing_len = part.metadata().map(|m| m.len()).unwrap_or(0);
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
                    attempt += 1;
                    if attempt <= MAX_RETRIES {
                        tokio::time::sleep(std::time::Duration::from_secs(1 << attempt.min(4))).await;
                        continue;
                    }
                    let _ = tx
                        .send(DownloadEvent::Failed {
                            model_id,
                            error: format!("下载连接失败：{e}"),
                        })
                        .await;
                    return;
                }
            };

            if resp.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && existing_len > 0 {
                let _ = tokio::fs::remove_file(&part).await;
                attempt += 1;
                if attempt <= MAX_RETRIES {
                    continue;
                }
            }

            if !resp.status().is_success() {
                let status = resp.status().as_u16();
                if matches!(status, 408 | 429 | 500 | 502 | 503 | 504) && attempt < MAX_RETRIES {
                    attempt += 1;
                    tokio::time::sleep(std::time::Duration::from_secs(1 << attempt.min(4))).await;
                    continue;
                }
                let _ = tx
                    .send(DownloadEvent::Failed {
                        model_id,
                        error: format!("下载失败：HTTP {status}"),
                    })
                    .await;
                return;
            }

            if let Some(ct) = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
            {
                if ct.to_ascii_lowercase().starts_with("text/html") {
                    let _ = tx
                        .send(DownloadEvent::Failed {
                            model_id,
                            error: "镜像返回了 HTML 页面而非模型文件，请检查镜像源或网络".to_string(),
                        })
                        .await;
                    return;
                }
            }

            let is_partial = resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
            let base_offset = if is_partial { existing_len } else { 0 };
            let total_bytes = resp.content_length().map(|len| base_offset + len);

            if !started_sent {
                started_sent = true;
                let _ = tx
                    .send(DownloadEvent::Started {
                        model_id: model_id.clone(),
                        total_bytes,
                    })
                    .await;
            }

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

            downloaded = base_offset;
            let mut last_reported = downloaded;
            let mut stream = resp.bytes_stream();
            let mut stream_err: Option<String> = None;

            loop {
                let next = tokio::select! {
                    _ = cancel_token.cancelled() => {
                        let _ = file.flush().await;
                        let _ = tx.send(DownloadEvent::Cancelled { model_id, partial_bytes: downloaded }).await;
                        return;
                    }
                    chunk = tokio::time::timeout(std::time::Duration::from_secs(45), stream.next()) => {
                        match chunk {
                            Ok(c) => c,
                            Err(_) => {
                                stream_err = Some("下载流超时中断".to_string());
                                break;
                            }
                        }
                    }
                };

                let Some(chunk_res) = next else {
                    break;
                };

                let bytes = match chunk_res {
                    Ok(b) => b,
                    Err(e) => {
                        stream_err = Some(format!("下载流中断：{e}"));
                        break;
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

            if let Some(err_msg) = stream_err {
                attempt += 1;
                if attempt <= MAX_RETRIES {
                    tokio::time::sleep(std::time::Duration::from_secs(1 << attempt.min(4))).await;
                    continue;
                }
                let _ = tx
                    .send(DownloadEvent::Failed {
                        model_id,
                        error: err_msg,
                    })
                    .await;
                return;
            }

            break;
        }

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
