pub mod anthropic;
pub mod can_hub;
pub mod download;
pub mod litert;
pub mod ollama;
pub mod openai;
pub mod remote_can;

pub use anthropic::{AnthropicConfig, AnthropicProvider, ANTHROPIC_PROVIDER_ID, DEFAULT_ANTHROPIC_ENDPOINT};
pub use can_hub::{discover_hub_lease, CanHubProvider, CAN_HUB_AUTO_MODEL, CAN_HUB_PROVIDER_ID};
pub use download::{delete_litert_model, download_model_with_progress, DownloadEvent};
pub use litert::{LiteRtBackend, LiteRtConfig, LiteRtProvider, LITERT_PROVIDER_ID};
pub use ollama::{OllamaConfig, OllamaProvider, DEFAULT_OLLAMA_ENDPOINT, OLLAMA_PROVIDER_ID};
pub use openai::{OpenAiCompatibleProvider, OpenAiConfig};
pub use remote_can::{RemoteCanConfig, RemoteCanProvider, REMOTE_CAN_PROVIDER_ID};
