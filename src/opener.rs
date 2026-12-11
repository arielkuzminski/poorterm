//! Otwieranie linków w domyślnej przeglądarce (macOS, Linux, WSL, Windows) lub odtwarzaczu (ADR-0004).

use std::{
    io,
    process::{Command, Stdio},
};

/// Akceptuje tylko `http(s)://` bez spacji i znaków sterujących.
pub fn validate_url(u: &str) -> Option<&str> {
    let ok_scheme = u.starts_with("https://") || u.starts_with("http://");
    let clean = u.chars().all(|c| !c.is_control() && !c.is_whitespace());
    if ok_scheme && clean && u.len() > 8 { Some(u) } else { None }
}

/// Uruchamia proces w tle z wyciszonym stdin/stdout/stderr i zbiera status w wątku (bez zombie na Unixie).
fn spawn_detached(program: &str, args: &[&str]) -> io::Result<()> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn is_wsl() -> bool {
    if std::env::var_os("WSL_INTEROP").is_some() || std::env::var_os("WSL_DISTRO_NAME").is_some() {
        return true;
    }
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| {
            let lower = s.to_ascii_lowercase();
            lower.contains("microsoft") || lower.contains("wsl")
        })
        .unwrap_or(false)
}

#[cfg(any(target_os = "windows", all(unix, not(target_os = "macos"))))]
fn open_windows(url: &str) -> io::Result<()> {
    match spawn_detached("rundll32.exe", &["url.dll,FileProtocolHandler", url]) {
        Ok(()) => Ok(()),
        Err(_) => spawn_detached("explorer.exe", &[url]),
    }
}

/// Otwiera adres (po walidacji) w domyślnej przeglądarce systemu.
pub fn open(url: &str) -> io::Result<()> {
    let url = validate_url(url).ok_or_else(|| io::Error::other("niedozwolony adres"))?;

    #[cfg(target_os = "macos")]
    {
        spawn_detached("open", &[url])
    }

    #[cfg(target_os = "windows")]
    {
        open_windows(url)
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if is_wsl() {
            return open_windows(url);
        }
        match spawn_detached("xdg-open", &[url]) {
            Ok(()) => Ok(()),
            Err(err) => {
                if let Ok(browser) = std::env::var("BROWSER")
                    && !browser.trim().is_empty()
                {
                    return spawn_detached(browser.trim(), &[url]);
                }
                Err(err)
            }
        }
    }
}

/// Składa argumenty polecenia odtwarzacza: podmienia `{url}`, albo dopisuje adres na końcu.
pub fn build_player_args(template: &[String], url: &str) -> Vec<String> {
    let mut replaced = false;
    let mut args: Vec<String> = template
        .iter()
        .map(|a| {
            if a.contains("{url}") {
                replaced = true;
                a.replace("{url}", url)
            } else {
                a.clone()
            }
        })
        .collect();
    if !replaced {
        args.push(url.to_string());
    }
    args
}

/// Otwiera adres w skonfigurowanym odtwarzaczu (`config.player`); gdy brak — w przeglądarce.
pub fn open_with_player(player: Option<&[String]>, url: &str) -> io::Result<()> {
    let url = validate_url(url).ok_or_else(|| io::Error::other("niedozwolony adres"))?;
    let Some((program, rest)) = player.and_then(|p| p.split_first()) else {
        return open(url);
    };
    if program.trim().is_empty() {
        return open(url);
    }
    let args = build_player_args(rest, url);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    spawn_detached(program, &refs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_url_cases() {
        assert!(validate_url("javascript:alert(1)").is_none());
        assert!(validate_url("https://a b").is_none());
        assert!(validate_url("https://x\u{1b}[31m").is_none());
        assert!(validate_url("https://youtu.be/abc").is_some());
        assert!(validate_url("http://poorchat.net/x").is_some());
    }

    #[test]
    fn player_args_replaces_or_appends() {
        let tpl = vec!["--no-terminal".into(), "{url}".into()];
        assert_eq!(
            build_player_args(&tpl, "https://youtu.be/x"),
            vec!["--no-terminal", "https://youtu.be/x"]
        );
        let tpl2 = vec!["--fs".into()];
        assert_eq!(
            build_player_args(&tpl2, "https://youtu.be/x"),
            vec!["--fs", "https://youtu.be/x"]
        );
    }
}
