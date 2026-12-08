//! Logowanie REST i przechowywanie tokenu (ADR-0005): plik 600 w katalogu 700.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use secrecy::{ExposeSecret, SecretString};
use serde_json::json;

use crate::{
    net::{Http, NetError},
    paths,
};

pub const API: &str = "https://poorchat.net/api";

#[derive(Debug)]
pub enum SecretError {
    Missing,
    BadPermissions(u32),
    Io(io::Error),
}

/// Zapis sekretu: katalog 700, plik 600 (unix). Na Windows polegamy na ACL profilu użytkownika.
pub fn save_secret(path: &Path, value: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
        set_mode(parent, 0o700);
    }
    let mut file = open_private(path)?;
    file.write_all(value.as_bytes())?;
    file.sync_all().ok();
    set_mode(path, 0o600);
    Ok(())
}

/// Odczyt sekretu. Odmawia, gdy plik jest czytelny dla grupy lub innych (unix).
pub fn read_secret(path: &Path) -> Result<String, SecretError> {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(SecretError::Missing),
        Err(e) => return Err(SecretError::Io(e)),
    };
    let mode = permission_bits(&meta);
    if mode & 0o077 != 0 {
        return Err(SecretError::BadPermissions(mode));
    }
    let text = fs::read_to_string(path).map_err(SecretError::Io)?;
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() { Err(SecretError::Missing) } else { Ok(trimmed) }
}

#[cfg(unix)]
fn permission_bits(meta: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o777
}

#[cfg(not(unix))]
fn permission_bits(_meta: &fs::Metadata) -> u32 {
    0o600
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

#[cfg(unix)]
fn open_private(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)
}

#[cfg(not(unix))]
fn open_private(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new().write(true).create(true).truncate(true).open(path)
}

/// Wynik logowania REST. `Debug` nie pokazuje tokenu (`SecretString`).
#[derive(Debug)]
pub enum LoginOutcome {
    Token(SecretString),
    NeedsEmailCode { email: String },
    Rejected,
}

pub fn token_path() -> PathBuf {
    paths::state_dir().join("token")
}

/// `POST /api/auth/login {name, password}`: 200 → token, 402 → kod z e-maila, reszta → odrzucone.
pub fn rest_login(http: &dyn Http, user: &str, password: &str) -> Result<LoginOutcome, NetError> {
    let body = json!({ "name": user, "password": password });
    let resp = http.post_json(&format!("{API}/auth/login"), &body, &[])?;
    let data: serde_json::Value = serde_json::from_slice(&resp.body).unwrap_or(serde_json::Value::Null);
    match resp.status {
        200..=299 => match data.get("token").and_then(|t| t.as_str()) {
            Some(token) => Ok(LoginOutcome::Token(SecretString::from(token.to_string()))),
            None => Ok(LoginOutcome::Rejected),
        },
        402 => Ok(LoginOutcome::NeedsEmailCode {
            email: data.get("email").and_then(|e| e.as_str()).unwrap_or("").to_string(),
        }),
        400..=499 => Ok(LoginOutcome::Rejected),
        s => Err(NetError::Status(s)),
    }
}

/// `POST /api/v2/auth/email/verify {email, code}` po statusie 402.
pub fn verify_email(http: &dyn Http, email: &str, code: &str) -> Result<LoginOutcome, NetError> {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let body = json!({ "email": email, "code": code });
    let resp = http.post_json(&format!("{API}/v2/auth/email/verify"), &body, &[])?;
    let data: serde_json::Value = serde_json::from_slice(&resp.body).unwrap_or(serde_json::Value::Null);
    match (resp.status, data.get("token").and_then(|t| t.as_str())) {
        (200..=299, Some(token)) => Ok(LoginOutcome::Token(SecretString::from(token.to_string()))),
        (200..=299, None) => Ok(LoginOutcome::Rejected),
        (400..=499, _) => Ok(LoginOutcome::Rejected),
        (s, _) => Err(NetError::Status(s)),
    }
}

/// Odczyt tokenu z pliku w katalogu stanu (`None`, gdy go nie ma lub jest niebezpieczny).
pub fn load_token() -> Result<SecretString, SecretError> {
    read_secret(&token_path()).map(SecretString::from)
}

/// Pomocnik dla wywołujących: wartość tokenu do nagłówka.
pub fn token_value(token: &SecretString) -> &str {
    token.expose_secret()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::test_support::FakeHttp;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("poorterm-auth-{}-{name}", std::process::id()))
    }

    #[test]
    #[cfg(unix)]
    fn save_secret_sets_600_and_700() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp("perm");
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("token");
        save_secret(&path, "abc").unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(read_secret(&path).unwrap(), "abc");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    #[cfg(unix)]
    fn read_secret_refuses_group_readable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp("group");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("token");
        fs::write(&path, "abc").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(read_secret(&path), Err(SecretError::BadPermissions(_))));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn read_secret_missing() {
        assert!(matches!(read_secret(&temp("nie-ma")), Err(SecretError::Missing)));
    }

    #[test]
    fn rest_login_200_returns_token() {
        let http = FakeHttp::new(200, "application/json", br#"{"token":"tok123"}"#);
        match rest_login(&http, "Wotan91", "x").unwrap() {
            LoginOutcome::Token(t) => assert_eq!(t.expose_secret(), "tok123"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn rest_login_402_needs_code() {
        let http = FakeHttp::new(402, "application/json", br#"{"email":"a@b.pl"}"#);
        assert!(matches!(
            rest_login(&http, "u", "p").unwrap(),
            LoginOutcome::NeedsEmailCode { email } if email == "a@b.pl"
        ));
    }

    #[test]
    fn rest_login_422_rejected() {
        let http = FakeHttp::new(422, "application/json", br#"{"errors":{"password":["x"]}}"#);
        assert!(matches!(rest_login(&http, "u", "p").unwrap(), LoginOutcome::Rejected));
    }

    #[test]
    fn secret_debug_does_not_print_value() {
        let outcome = LoginOutcome::Token(SecretString::from("super-tajny-token".to_string()));
        let shown = format!("{outcome:?}");
        assert!(!shown.contains("super-tajny-token"), "{shown}");
    }
}
