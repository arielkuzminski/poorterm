//! Konfiguracja: plik config.toml i argumenty wiersza poleceń.
use serde::Deserialize;
use std::path::PathBuf;

const DEFAULT_CHANNEL: &str = "#pancernik";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub channel: String,
    pub user: Option<String>,
    pub irc_log: Option<PathBuf>,
}

/// Zawartość `config.toml`; wszystkie pola opcjonalne.
#[derive(Deserialize, Default)]
struct FileConfig {
    channel: Option<String>,
    user: Option<String>,
    irc_log: Option<PathBuf>,
}

/// Składa konfigurację: domyślny kanał < `config.toml` < argument pozycyjny `#kanał`.
/// `config_file` to treść pliku (czytanie z dysku należy do wywołującego).
pub fn load(args: &[String], config_file: Option<&str>) -> Result<Config, String> {
    let file: FileConfig = match config_file {
        Some(text) => toml::from_str(text).map_err(|e| format!("config.toml: {e}"))?,
        None => FileConfig::default(),
    };
    let mut channel = file.channel.unwrap_or_else(|| DEFAULT_CHANNEL.to_string());
    for arg in args {
        if arg.starts_with('#') && arg.len() > 1 {
            channel = arg.clone();
        } else {
            return Err(format!("nieznany argument: {arg} (oczekiwano #kanał)"));
        }
    }
    Ok(Config {
        channel,
        user: file.user,
        irc_log: file.irc_log,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn config_defaults_to_pancernik() {
        let c = load(&[], None).unwrap();
        assert_eq!(c.channel, "#pancernik");
        assert_eq!(c.user, None);
        assert_eq!(c.irc_log, None);
    }

    #[test]
    fn config_reads_file() {
        let c = load(
            &[],
            Some("channel = \"#inny\"\nuser = \"ala\"\nirc_log = \"/tmp/x.log\""),
        )
        .unwrap();
        assert_eq!(c.channel, "#inny");
        assert_eq!(c.user.as_deref(), Some("ala"));
        assert_eq!(c.irc_log, Some(PathBuf::from("/tmp/x.log")));
    }

    #[test]
    fn config_arg_overrides_file() {
        let c = load(&args(&["#z_argumentu"]), Some("channel = \"#z_pliku\"")).unwrap();
        assert_eq!(c.channel, "#z_argumentu");
    }

    #[test]
    fn config_rejects_bad_toml_and_bad_arg() {
        assert!(load(&[], Some("channel = ")).is_err());
        assert!(load(&args(&["bez_hasha"]), None).is_err());
    }
}
