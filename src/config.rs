//! Konfiguracja: opcjonalny `config.toml` i argumenty wiersza poleceń (`#kanał` wygrywa).

use std::path::PathBuf;

use serde::Deserialize;

pub const DEFAULT_CHANNEL: &str = "#pancernik";

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub channel: String,
    pub user: Option<String>,
    pub irc_log: Option<PathBuf>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    channel: Option<String>,
    user: Option<String>,
    irc_log: Option<PathBuf>,
}

/// Składa konfigurację. `config_file` to zawartość `config.toml` (albo `None`).
/// Argument pozycyjny zaczynający się od `#` nadpisuje kanał z pliku.
pub fn load(args: &[String], config_file: Option<&str>) -> Result<Config, String> {
    let file: FileConfig = match config_file {
        Some(text) => toml::from_str(text).map_err(|e| format!("config.toml: {e}"))?,
        None => FileConfig::default(),
    };
    let arg_channel = args.iter().find(|a| a.starts_with('#')).cloned();
    let channel = arg_channel
        .or(file.channel)
        .unwrap_or_else(|| DEFAULT_CHANNEL.to_string());
    validate_channel(&channel)?;
    Ok(Config { channel, user: file.user, irc_log: file.irc_log })
}

fn validate_channel(name: &str) -> Result<(), String> {
    let ok = name.len() > 1
        && name.starts_with('#')
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '#' | '_' | '-'));
    if ok { Ok(()) } else { Err(format!("niepoprawna nazwa kanału: {name}")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_to_pancernik() {
        let c = load(&[], None).unwrap();
        assert_eq!(c.channel, "#pancernik");
        assert!(c.user.is_none());
    }

    #[test]
    fn config_arg_overrides_file() {
        let file = "channel = \"#biedaczattv\"\nuser = \"Wotan91\"";
        let c = load(&["#pancernik3".to_string()], Some(file)).unwrap();
        assert_eq!(c.channel, "#pancernik3");
        assert_eq!(c.user.as_deref(), Some("Wotan91"));
        let c = load(&[], Some(file)).unwrap();
        assert_eq!(c.channel, "#biedaczattv");
    }

    #[test]
    fn rejects_bad_channel_and_unknown_keys() {
        assert!(load(&[], Some("channel = \"pancernik\"")).is_err());
        assert!(load(&[], Some("kanal = \"#x\"")).is_err());
    }
}
