use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error, Clone)]
pub enum ProviderError {
    #[error("local service is not running at {endpoint}")]
    ServiceNotRunning { endpoint: String },

    #[error("model '{model}' was not found")]
    ModelNotFound { model: String },

    #[error("request timed out after {timeout_secs}s")]
    Timeout { timeout_secs: u64 },

    #[error("invalid credentials for provider '{provider_id}'")]
    InvalidCredentials { provider_id: String },

    #[error("network unavailable: {detail}")]
    NetworkUnavailable { detail: String },

    #[error("provider returned an invalid response: {detail}")]
    InvalidResponse { detail: String },

    #[error("request was cancelled")]
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    OllamaNotRunning,
    ModelNotFound,
    Timeout,
    InvalidCredentials,
    NetworkUnavailable,
    InvalidOutput,
    EmptyOutput,
    EmptyInput,
    InputTooLong,
    Cancelled,
    ProviderNotFound,
    ModelNotSelected,
}

#[derive(Debug, Error, Clone, Serialize, Deserialize)]
#[error("{message}")]
pub struct TranslationError {
    pub code: ErrorCode,
    pub message: String,
    pub suggestion: String,
}

impl TranslationError {
    pub fn new(
        code: ErrorCode,
        message: impl Into<String>,
        suggestion: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            suggestion: suggestion.into(),
        }
    }
}

impl From<ProviderError> for TranslationError {
    fn from(err: ProviderError) -> Self {
        match err {
            ProviderError::ServiceNotRunning { endpoint } => Self::new(
                ErrorCode::OllamaNotRunning,
                format!("无法连接本地模型服务（{endpoint}）"),
                "请确认 Ollama 已安装并启动，或在设置中检查服务地址。",
            ),
            ProviderError::ModelNotFound { model } => Self::new(
                ErrorCode::ModelNotFound,
                format!("未找到模型：{model}"),
                "请在模型管理中下载该模型，或切换为已安装的本地模型。",
            ),
            ProviderError::Timeout { timeout_secs } => Self::new(
                ErrorCode::Timeout,
                format!("翻译请求超时（超过 {timeout_secs} 秒）"),
                "首次加载大模型可能较慢，请稍后重试或选择更轻量的模型。",
            ),
            ProviderError::InvalidCredentials { provider_id } => Self::new(
                ErrorCode::InvalidCredentials,
                format!("供应商 {provider_id} 的凭据无效"),
                "请在设置 → Providers 中重新检查 API Key。",
            ),
            ProviderError::NetworkUnavailable { detail } => Self::new(
                ErrorCode::NetworkUnavailable,
                format!("网络连接不可用：{detail}"),
                "请检查网络连接，或切换回本地 Ollama 模型。",
            ),
            ProviderError::InvalidResponse { detail } => Self::new(
                ErrorCode::InvalidOutput,
                format!("模型响应格式异常：{detail}"),
                "请重试翻译，或更换其他模型。",
            ),
            ProviderError::Cancelled => Self::new(
                ErrorCode::Cancelled,
                "翻译已取消",
                "需要时可重新发起翻译。",
            ),
        }
    }
}
