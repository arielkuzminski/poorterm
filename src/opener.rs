//! Otwieranie linków w domyślnej przeglądarce Windows (ADR-0004: `rundll32 url.dll,FileProtocolHandler`).

use std::process::Command;

/// Akceptuje tylko `http(s)://` bez spacji i znaków sterujących.
pub fn validate_url(u: &str) -> Option<&str> {
    let ok_scheme = u.starts_with("https://") || u.starts_with("http://");
    let clean = u.chars().all(|c| !c.is_control() && !c.is_whitespace());
    if ok_scheme && clean && u.len() > 8 { Some(u) } else { None }
}

/// Otwiera adres (po walidacji). Zapas: `explorer.exe`, gdy `rundll32` zawiedzie.
pub fn open(url: &str) -> std::io::Result<()> {
    let url = validate_url(url).ok_or_else(|| std::io::Error::other("niedozwolony adres"))?;
    match Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", url]).spawn() {
        Ok(_) => Ok(()),
        Err(_) => Command::new("explorer.exe").arg(url).spawn().map(|_| ()),
    }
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
}
