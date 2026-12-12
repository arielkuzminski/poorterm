//! Zapamiętane kanały między sesjami: `~/.local/state/poorterm/channels.txt` (jedna nazwa w wierszu).

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::{config::valid_channel_name, paths};

/// Plik z listą kanałów otwartych kiedyś przez `/join` albo okno kanałów.
pub fn path() -> PathBuf {
    paths::state_dir().join("channels.txt")
}

/// Wczytuje listę: pomija puste i niepoprawne wiersze oraz duplikaty (bez względu na wielkość liter).
/// Brak pliku oznacza pustą listę.
pub fn load(path: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut names: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| valid_channel_name(l)) {
        if !names.iter().any(|n| n.eq_ignore_ascii_case(line)) {
            names.push(line.to_string());
        }
    }
    names
}

/// Zapisuje listę (jeden kanał w wierszu) przez plik tymczasowy i atomowy rename.
pub fn save(path: &Path, names: &[String]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut body = names.join("\n");
    body.push('\n');
    let tmp = path.with_extension("txt.tmp");
    fs::write(&tmp, body)?;
    fs::rename(&tmp, path)
}

/// Lista z configu, a za nią zapamiętane kanały, bez duplikatów (kolejność: config, potem pamięć).
pub fn merge(config: &[String], remembered: &[String]) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for name in config.iter().chain(remembered) {
        if !all.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            all.push(name.clone());
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("poorterm-channels-{}-{name}", std::process::id())).join("channels.txt")
    }

    #[test]
    fn missing_file_is_empty_list() {
        assert!(load(&temp("missing")).is_empty());
    }

    #[test]
    fn save_then_load_round_trips_and_skips_bad_lines() {
        let path = temp("roundtrip");
        save(&path, &["#pancernik".into(), "#biedaczattv".into()]).unwrap();
        assert_eq!(load(&path), vec!["#pancernik", "#biedaczattv"]);
        fs::write(&path, "#pancernik\nbez-hasha\n\n#PANCERNIK\n#pancernik3\n").unwrap();
        assert_eq!(load(&path), vec!["#pancernik", "#pancernik3"]);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn merge_keeps_config_first_and_dedupes() {
        let merged = merge(&["#pancernik".into(), "#x".into()], &["#X".into(), "#biedaczattv".into()]);
        assert_eq!(merged, vec!["#pancernik", "#x", "#biedaczattv"]);
    }
}
