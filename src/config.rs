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
    /// Where the tile layout is downloaded from: an `http(s)://` URL, or a
    /// path starting with `/` on the Home Assistant at `url`.
    #[serde(default)]
    pub layout_url: Option<String>,
}

impl Config {
    /// Absolute URL of the layout. `None` when `layout_url` is not set or is
    /// neither an `http(s)://` URL nor a path starting with `/`.
    pub fn resolve_layout_url(&self) -> Option<String> {
        let value = self.layout_url.as_deref()?;
        if value.starts_with("http://") || value.starts_with("https://") {
            Some(value.to_string())
        } else if value.starts_with('/') {
            Some(format!("{}{value}", self.url.trim_end_matches('/')))
        } else {
            None
        }
    }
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

/// Directory of the config file; the layout cache is kept next to it.
pub fn dir() -> PathBuf {
    match path().parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

pub fn load() -> Result<Config, String> {
    let path = path();
    let data = fs::read_to_string(&path)
        .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&data).map_err(|e| format!("Bad {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(url: &str, layout_url: Option<&str>) -> Config {
        let mut json = serde_json::json!({"url": url, "token": "x"});
        if let Some(value) = layout_url {
            json["layout_url"] = value.into();
        }
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn absolute_layout_url_is_used_as_it_is() {
        for value in ["http://files.example/layout.json", "https://files.example/layout.json"] {
            let cfg = config("http://192.168.1.10:8123", Some(value));
            assert_eq!(cfg.resolve_layout_url().as_deref(), Some(value));
        }
    }

    #[test]
    fn relative_layout_url_is_resolved_against_url() {
        for url in ["http://192.168.1.10:8123", "http://192.168.1.10:8123/"] {
            let cfg = config(url, Some("/api/hhha/layout"));
            assert_eq!(
                cfg.resolve_layout_url().as_deref(),
                Some("http://192.168.1.10:8123/api/hhha/layout")
            );
        }
    }

    #[test]
    fn absent_layout_url_resolves_to_none() {
        let cfg = config("http://192.168.1.10:8123", None);
        assert_eq!(cfg.layout_url, None);
        assert_eq!(cfg.resolve_layout_url(), None);
    }

    #[test]
    fn layout_url_of_another_form_resolves_to_none() {
        let cfg = config("http://192.168.1.10:8123", Some("api/hhha/layout"));
        assert_eq!(cfg.resolve_layout_url(), None);
    }
}
