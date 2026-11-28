use serde::Deserialize;
use std::{env, fs, path::PathBuf};

#[derive(Deserialize)]
pub struct Config {
    /// Base URL of Home Assistant, e.g. `http://192.168.1.10:8123`.
    pub url: String,
    /// Long-lived access token (Home Assistant profile -> Security).
    pub token: String,
    /// Entity domains to show, in display order.
    #[serde(default = "default_domains")]
    pub domains: Vec<String>,
}

fn default_domains() -> Vec<String> {
    ["light", "switch", "fan", "cover", "input_boolean", "scene", "script"]
        .map(String::from)
        .to_vec()
}

/// `$HHHA_CONFIG` if set, otherwise `config.json` next to the binary.
fn path() -> PathBuf {
    if let Some(p) = env::var_os("HHHA_CONFIG") {
        return PathBuf::from(p);
    }
    env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("config.json")))
        .unwrap_or_else(|| PathBuf::from("config.json"))
}

pub fn load() -> Result<Config, String> {
    let path = path();
    let data = fs::read_to_string(&path)
        .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&data).map_err(|e| format!("Bad {}: {e}", path.display()))
}
