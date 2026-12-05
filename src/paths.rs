//! Katalogi programu według XDG: konfiguracja, stan (token), pamięć podręczna.
use std::ffi::OsString;
use std::path::{Path, PathBuf};

const APP: &str = "poorterm";

/// Katalog z `config.toml` (`$XDG_CONFIG_HOME/poorterm`, domyślnie `~/.config/poorterm`).
pub fn config_dir() -> PathBuf {
    resolve(std::env::var_os("XDG_CONFIG_HOME"), &home(), ".config")
}

/// Katalog stanu, m.in. pliku tokenu (`$XDG_STATE_HOME/poorterm`, domyślnie `~/.local/state/poorterm`).
pub fn state_dir() -> PathBuf {
    resolve(std::env::var_os("XDG_STATE_HOME"), &home(), ".local/state")
}

/// Pamięć podręczna obrazków i list emotek (`$XDG_CACHE_HOME/poorterm`, domyślnie `~/.cache/poorterm`).
pub fn cache_dir() -> PathBuf {
    resolve(std::env::var_os("XDG_CACHE_HOME"), &home(), ".cache")
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn resolve(var: Option<OsString>, home: &Path, fallback: &str) -> PathBuf {
    match var.map(PathBuf::from) {
        Some(dir) if dir.is_absolute() => dir.join(APP),
        _ => home.join(fallback).join(APP),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respects_xdg_overrides() {
        let home = Path::new("/home/u");
        assert_eq!(
            resolve(Some(OsString::from("/tmp/x")), home, ".local/state"),
            PathBuf::from("/tmp/x/poorterm")
        );
        assert_eq!(
            resolve(None, home, ".local/state"),
            PathBuf::from("/home/u/.local/state/poorterm")
        );
        // Pusta albo względna zmienna jest ignorowana (specyfikacja XDG).
        assert_eq!(
            resolve(Some(OsString::from("")), home, ".cache"),
            PathBuf::from("/home/u/.cache/poorterm")
        );
        assert_eq!(
            resolve(Some(OsString::from("rel")), home, ".cache"),
            PathBuf::from("/home/u/.cache/poorterm")
        );
    }
}
