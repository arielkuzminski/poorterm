//! Konfiguracja: opcjonalny `config.toml` i argumenty wiersza poleceń (`#kanał`, `--protocol`).

use std::path::PathBuf;

use serde::Deserialize;

pub const DEFAULT_CHANNEL: &str = "#pancernik";

/// Wybór protokołu graficznego terminala (`auto` = wykrywanie z bezpiecznym fallbackiem półbloków).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageProtocol {
    #[default]
    Auto,
    Kitty,
    Iterm2,
    Sixel,
    Halfblocks,
}

impl ImageProtocol {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "kitty" => Ok(Self::Kitty),
            "iterm2" => Ok(Self::Iterm2),
            "sixel" => Ok(Self::Sixel),
            "halfblocks" => Ok(Self::Halfblocks),
            other => Err(format!(
                "nieznany protokół graficzny: {other} (dozwolone: auto, kitty, iterm2, sixel, halfblocks)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub channel: String,
    pub user: Option<String>,
    pub irc_log: Option<PathBuf>,
    pub protocol: ImageProtocol,
    pub player: Option<Vec<String>>,
    pub mouse: bool,
    /// Kanały do okna wyboru (`Ctrl+K`); kanał główny nie musi tu być.
    pub channels: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    channel: Option<String>,
    user: Option<String>,
    irc_log: Option<PathBuf>,
    protocol: Option<ImageProtocol>,
    player: Option<Vec<String>>,
    mouse: Option<bool>,
    channels: Option<Vec<String>>,
}

/// Składa konfigurację. `config_file` to zawartość `config.toml` (albo `None`).
/// Argument pozycyjny zaczynający się od `#` nadpisuje kanał z pliku; `--protocol=<tryb>` nadpisuje protokół.
pub fn load(args: &[String], config_file: Option<&str>) -> Result<Config, String> {
    let file: FileConfig = match config_file {
        Some(text) => toml::from_str(text).map_err(|e| format!("config.toml: {e}"))?,
        None => FileConfig::default(),
    };
    let mut arg_channel: Option<String> = None;
    let mut arg_protocol: Option<ImageProtocol> = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(val) = a.strip_prefix("--protocol=") {
            arg_protocol = Some(ImageProtocol::parse(val)?);
        } else if a == "--protocol" {
            let val = args.get(i + 1).ok_or_else(|| String::from("--protocol wymaga wartości"))?;
            arg_protocol = Some(ImageProtocol::parse(val)?);
            i += 1;
        } else if a.starts_with('#') && arg_channel.is_none() {
            arg_channel = Some(a.clone());
        } else if a.starts_with('-') {
            return Err(format!("nieznana opcja: {a}"));
        }
        i += 1;
    }
    let channel = arg_channel
        .or(file.channel)
        .unwrap_or_else(|| DEFAULT_CHANNEL.to_string());
    validate_channel(&channel)?;
    let channels = file.channels.unwrap_or_default();
    for name in &channels {
        validate_channel(name)?;
    }
    Ok(Config {
        channel,
        user: file.user,
        irc_log: file.irc_log,
        protocol: arg_protocol.or(file.protocol).unwrap_or_default(),
        player: file.player,
        mouse: file.mouse.unwrap_or(false),
        channels,
    })
}

/// Nazwa kanału: `#` i co najmniej jeden znak, z liter, cyfr, `_`, `-` lub `#`.
pub fn valid_channel_name(name: &str) -> bool {
    name.len() > 1
        && name.starts_with('#')
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '#' | '_' | '-'))
}

fn validate_channel(name: &str) -> Result<(), String> {
    if valid_channel_name(name) { Ok(()) } else { Err(format!("niepoprawna nazwa kanału: {name}")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_to_pancernik() {
        let c = load(&[], None).unwrap();
        assert_eq!(c.channel, "#pancernik");
        assert!(c.user.is_none());
        assert_eq!(c.protocol, ImageProtocol::Auto);
        assert!(c.player.is_none());
        assert!(!c.mouse);
        assert!(c.channels.is_empty());
    }

    #[test]
    fn config_reads_channel_list_and_validates_it() {
        let c = load(&[], Some("channels = [\"#pancernik\", \"#biedaczattv\"]")).unwrap();
        assert_eq!(c.channels, vec!["#pancernik", "#biedaczattv"]);
        assert!(load(&[], Some("channels = [\"bez-hasha\"]")).is_err());
    }

    #[test]
    fn config_arg_overrides_file() {
        let file = "channel = \"#biedaczattv\"\nuser = \"Wotan91\"\nprotocol = \"sixel\"\nplayer = [\"mpv\", \"{url}\"]\nmouse = true";
        let c = load(&["#pancernik3".to_string(), "--protocol=kitty".to_string()], Some(file)).unwrap();
        assert_eq!(c.channel, "#pancernik3");
        assert_eq!(c.user.as_deref(), Some("Wotan91"));
        assert_eq!(c.protocol, ImageProtocol::Kitty);
        assert_eq!(c.player, Some(vec!["mpv".into(), "{url}".into()]));
        assert!(c.mouse);
        let c = load(&[], Some(file)).unwrap();
        assert_eq!(c.channel, "#biedaczattv");
        assert_eq!(c.protocol, ImageProtocol::Sixel);
    }

    #[test]
    fn rejects_bad_channel_protocol_and_unknown_keys() {
        assert!(load(&[], Some("channel = \"pancernik\"")).is_err());
        assert!(load(&[], Some("kanal = \"#x\"")).is_err());
        assert!(load(&["--protocol=bad".to_string()], None).is_err());
        assert!(load(&["--unknown".to_string()], None).is_err());
    }
}
