//! Конфигурация (config.json).
use std::collections::HashMap;

use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct Config {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) storage_root: String,
    /// Устарело: оставлено для миграции старых config.json (пароли переносятся в index.db).
    #[serde(default)]
    pub(crate) users: HashMap<String, String>,
}

