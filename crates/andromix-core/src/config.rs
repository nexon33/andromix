use crate::paths::paths;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub model: String,
    pub max_tokens: u32,
    pub api_key: Option<String>,
    pub system_prompt_extra: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            model: "claude-sonnet-4-20250514".to_string(),
            max_tokens: 16384,
            api_key: None,
            system_prompt_extra: None,
        }
    }
}

impl Config {
    /// Load config from ~/.andromix/config.json, falling back to defaults
    pub fn load() -> Self {
        let config_path = config_file_path();
        if config_path.exists() {
            match std::fs::read_to_string(&config_path) {
                Ok(content) => match serde_json::from_str(&content) {
                    Ok(config) => return config,
                    Err(e) => {
                        eprintln!("Warning: invalid config file: {e}");
                    }
                },
                Err(e) => {
                    eprintln!("Warning: could not read config: {e}");
                }
            }
        }
        Self::default()
    }

    /// Save config to ~/.andromix/config.json
    pub fn save(&self) -> std::io::Result<()> {
        let config_path = config_file_path();
        if let Some(parent) = config_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(config_path, json)
    }

    /// Resolve the API key from config or environment
    pub fn resolve_api_key(&self) -> Option<String> {
        self.api_key
            .clone()
            .or_else(|| std::env::var("ANTHROPIC_API_KEY").ok())
    }
}

fn config_file_path() -> PathBuf {
    paths().config_dir.join("config.json")
}
