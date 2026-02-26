use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Model {
    Claude,
    Nanbeige3B,
    Gemini,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Route {
    pub model: String,
    pub provider: String,
}
