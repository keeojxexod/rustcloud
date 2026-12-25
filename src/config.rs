//! Configuration (config.json).
use std::collections::HashMap;

use serde::Deserialize;

/// Default number of versions kept per file (oldest are evicted).
pub(crate) const DEFAULT_MAX_VERSIONS: usize = 20;

fn default_max_versions() -> usize {
    DEFAULT_MAX_VERSIONS
}

#[derive(Deserialize)]
pub(crate) struct Config {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) storage_root: String,
    /// How many versions of a file to keep. 0 means keep all versions.
    #[serde(default = "default_max_versions")]
    pub(crate) max_versions: usize,
    /// Optional public address used for absolute links returned to clients.
    #[serde(default)]
    pub(crate) public_host: Option<String>,
    #[serde(default)]
    pub(crate) public_port: Option<u16>,
    #[serde(default)]
    pub(crate) public_scheme: Option<String>,
    /// Allow public self-registration of new users (default: false).
    #[serde(default)]
    pub(crate) registration_enabled: bool,
    /// Default user quota in KiB (0 or -1 = unlimited).
    #[serde(default)]
    pub(crate) default_quota_kb: i64,
    /// Deprecated: kept for migrating old config.json files (passwords are moved into index.db).
    #[serde(default)]
    pub(crate) users: HashMap<String, String>,
}

static RUNTIME_REGISTRATION_ENABLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static RUNTIME_DEFAULT_QUOTA_KB: std::sync::atomic::AtomicI64 =
    std::sync::atomic::AtomicI64::new(0);

pub(crate) fn set_runtime_config(registration_enabled: bool, default_quota_kb: i64) {
    RUNTIME_REGISTRATION_ENABLED.store(registration_enabled, std::sync::atomic::Ordering::Relaxed);
    RUNTIME_DEFAULT_QUOTA_KB.store(default_quota_kb, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn registration_enabled() -> bool {
    RUNTIME_REGISTRATION_ENABLED.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn default_quota_kb() -> i64 {
    RUNTIME_DEFAULT_QUOTA_KB.load(std::sync::atomic::Ordering::Relaxed)
}
