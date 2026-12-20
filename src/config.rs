//! Configuration (config.json).
use std::collections::HashMap;

use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct Config {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) storage_root: String,
    /// Optional public address used for absolute links returned to clients.
    #[serde(default)]
    pub(crate) public_host: Option<String>,
    #[serde(default)]
    pub(crate) public_port: Option<u16>,
    #[serde(default)]
    pub(crate) public_scheme: Option<String>,
    /// Deprecated: kept for migrating old config.json files (passwords are moved into index.db).
    #[serde(default)]
    pub(crate) users: HashMap<String, String>,
}
