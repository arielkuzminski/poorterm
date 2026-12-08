//! Katalogi XDG dla poorterm: konfiguracja, stan (token) i cache.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

/// Wybiera katalog: zmienna XDG (jeśli ustawiona i niepusta) albo `home/fallback`.
fn resolve(var: Option<OsString>, home: &Path, fallback: &str) -> PathBuf {
    match var {
        Some(v) if !v.is_empty() => PathBuf::from(v).join("poorterm"),
        _ => home.join(fallback).join("poorterm"),
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// `$XDG_CONFIG_HOME/poorterm` albo `~/.config/poorterm`.
pub fn config_dir() -> PathBuf {
    resolve(std::env::var_os("XDG_CONFIG_HOME"), &home_dir(), ".config")
}

/// `$XDG_STATE_HOME/poorterm` albo `~/.local/state/poorterm`.
pub fn state_dir() -> PathBuf {
    resolve(std::env::var_os("XDG_STATE_HOME"), &home_dir(), ".local/state")
}

/// `$XDG_CACHE_HOME/poorterm` albo `~/.cache/poorterm`.
pub fn cache_dir() -> PathBuf {
    resolve(std::env::var_os("XDG_CACHE_HOME"), &home_dir(), ".cache")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respects_xdg_overrides() {
        let home = Path::new("/home/u");
        assert_eq!(
            resolve(Some(OsString::from("/tmp/x")), home, ".local/state"),
            PathBuf::from("/tmp/x").join("poorterm")
        );
        assert_eq!(
            resolve(None, home, ".local/state"),
            home.join(".local/state").join("poorterm")
        );
        assert_eq!(
            resolve(Some(OsString::new()), home, ".config"),
            home.join(".config").join("poorterm")
        );
    }
}
