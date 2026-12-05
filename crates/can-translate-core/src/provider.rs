use crate::error::ProviderError;
use crate::types::{ConnectionStatus, ModelInfo, PreparedTranslationRequest, TranslationStream};
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::Arc;

#[async_trait]
pub trait TranslationProvider: Send + Sync {
    fn provider_id(&self) -> &str;

    async fn check_connection(&self) -> Result<ConnectionStatus, ProviderError>;

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError>;

    async fn translate(
        &self,
        request: PreparedTranslationRequest,
    ) -> Result<TranslationStream, ProviderError>;

    async fn cancel(&self, request_id: &str) -> Result<(), ProviderError>;
}

#[derive(Default)]
pub struct ProviderRegistry {
    providers: HashMap<String, Arc<dyn TranslationProvider>>,
}

impl ProviderRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, provider: Arc<dyn TranslationProvider>) {
        self.providers
            .insert(provider.provider_id().to_string(), provider);
    }

    pub fn get(&self, provider_id: &str) -> Option<Arc<dyn TranslationProvider>> {
        self.providers.get(provider_id).cloned()
    }

    pub fn list_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.providers.keys().cloned().collect();
        ids.sort();
        ids
    }
}
