use keyring::Entry;

const SERVICE_NAME: &str = "app.can.translate";

pub trait CredentialStore: Send + Sync {
    fn set_api_key(&self, provider_id: &str, api_key: &str) -> Result<(), String>;
    fn get_api_key(&self, provider_id: &str) -> Result<Option<String>, String>;
    fn delete_api_key(&self, provider_id: &str) -> Result<(), String>;
}

/// Stores API keys strictly in OS credential storage (Windows Credential Manager / macOS Keychain).
#[derive(Default)]
pub struct OsCredentialStore;

impl CredentialStore for OsCredentialStore {
    fn set_api_key(&self, provider_id: &str, api_key: &str) -> Result<(), String> {
        let entry = Entry::new(SERVICE_NAME, provider_id).map_err(|e| e.to_string())?;
        entry.set_password(api_key).map_err(|e| e.to_string())
    }

    fn get_api_key(&self, provider_id: &str) -> Result<Option<String>, String> {
        let entry = Entry::new(SERVICE_NAME, provider_id).map_err(|e| e.to_string())?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }

    fn delete_api_key(&self, provider_id: &str) -> Result<(), String> {
        let entry = Entry::new(SERVICE_NAME, provider_id).map_err(|e| e.to_string())?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    }
}
