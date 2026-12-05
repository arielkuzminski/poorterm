//! Logowanie: token REST, pliki sekretów z prawami 600.
use crate::net::{Http, NetError};
use secrecy::SecretString;
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const LOGIN_URL: &str = "https://poorchat.net/api/auth/login";
const VERIFY_URL: &str = "https://poorchat.net/api/v2/auth/email/verify";

/// Ścieżka pliku z tokenem: `state_dir()/token`.
pub fn token_path() -> PathBuf {
    crate::paths::state_dir().join("token")
}

#[derive(Debug)]
pub enum SecretError {
    Missing,
    /// Prawa pliku (`mode & 0o777`) dają dostęp grupie lub innym.
    BadPermissions(u32),
    Io(io::Error),
}

/// Wynik logowania; `Debug` nie ujawnia tokenu (`SecretString` go maskuje).
#[derive(Debug)]
pub enum LoginOutcome {
    Token(SecretString),
    NeedsEmailCode { email: String },
    Rejected,
}

/// Zapisuje sekret: katalog 700, plik 600 (jak `save_secret` w scripts/auth_token.py).
pub fn save_secret(path: &Path, value: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    // Plik mógł już istnieć z szerszymi prawami.
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    file.write_all(value.as_bytes())
}

/// Czyta sekret; odmawia, gdy plik jest dostępny dla grupy lub innych.
pub fn read_secret(path: &Path) -> Result<String, SecretError> {
    let meta = std::fs::metadata(path).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => SecretError::Missing,
        _ => SecretError::Io(e),
    })?;
    let mode = meta.permissions().mode();
    if mode & 0o077 != 0 {
        return Err(SecretError::BadPermissions(mode & 0o777));
    }
    let text = std::fs::read_to_string(path).map_err(SecretError::Io)?;
    Ok(text.trim().to_string())
}

pub fn rest_login(http: &dyn Http, user: &str, password: &str) -> Result<LoginOutcome, NetError> {
    post_for_outcome(
        http,
        LOGIN_URL,
        serde_json::json!({ "name": user, "password": password }),
    )
}

pub fn verify_email(http: &dyn Http, email: &str, code: &str) -> Result<LoginOutcome, NetError> {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    post_for_outcome(
        http,
        VERIFY_URL,
        serde_json::json!({ "email": email, "code": code }),
    )
}

fn post_for_outcome(
    http: &dyn Http,
    url: &str,
    body: serde_json::Value,
) -> Result<LoginOutcome, NetError> {
    let resp = http.post_json(url, &body, &[("Accept", "application/json")])?;
    let field = |name: &str| -> Option<String> {
        serde_json::from_slice::<serde_json::Value>(&resp.body)
            .ok()?
            .get(name)?
            .as_str()
            .map(str::to_string)
    };
    match resp.status {
        200 => field("token")
            .map(|t| LoginOutcome::Token(SecretString::from(t)))
            .ok_or_else(|| NetError::BadContent("odpowiedź 200 bez pola token".into())),
        402 => field("email")
            .map(|email| LoginOutcome::NeedsEmailCode { email })
            .ok_or_else(|| NetError::BadContent("odpowiedź 402 bez pola email".into())),
        _ => Ok(LoginOutcome::Rejected),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::HttpResponse;
    use secrecy::ExposeSecret;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Mutex;

    struct FakeHttp {
        response: Result<HttpResponse, String>,
        calls: Mutex<Vec<(String, serde_json::Value)>>,
    }

    impl FakeHttp {
        fn replying(status: u16, body: &str) -> Self {
            FakeHttp {
                response: Ok(HttpResponse {
                    status,
                    headers: vec![],
                    body: body.as_bytes().to_vec(),
                }),
                calls: Mutex::new(vec![]),
            }
        }
    }

    impl Http for FakeHttp {
        fn get(&self, _: &str, _: &[(&str, &str)]) -> Result<HttpResponse, NetError> {
            unreachable!()
        }
        fn post_json(
            &self,
            url: &str,
            body: &serde_json::Value,
            _: &[(&str, &str)],
        ) -> Result<HttpResponse, NetError> {
            self.calls
                .lock()
                .unwrap()
                .push((url.to_string(), body.clone()));
            self.response.clone().map_err(NetError::Transport)
        }
    }

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn save_secret_sets_600_and_700() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("state").join("token");
        save_secret(&path, "sekret").unwrap();
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
        assert_eq!(read_secret(&path).unwrap(), "sekret");
        // Nadpisanie istniejącego pliku też kończy się prawami 600.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        save_secret(&path, "inny").unwrap();
        assert_eq!(mode(&path), 0o600);
        assert_eq!(read_secret(&path).unwrap(), "inny");
    }

    #[test]
    fn read_secret_refuses_group_readable() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("token");
        std::fs::write(&path, "sekret").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(matches!(
            read_secret(&path),
            Err(SecretError::BadPermissions(0o640))
        ));
    }

    #[test]
    fn read_secret_missing() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(matches!(
            read_secret(&tmp.path().join("nie_ma")),
            Err(SecretError::Missing)
        ));
    }

    #[test]
    fn rest_login_200_returns_token() {
        let http = FakeHttp::replying(200, r#"{"token":"abc123"}"#);
        match rest_login(&http, "ala", "haslo").unwrap() {
            LoginOutcome::Token(t) => assert_eq!(t.expose_secret(), "abc123"),
            other => panic!("niespodziewany wynik: {other:?}"),
        }
        let calls = http.calls.lock().unwrap();
        assert_eq!(calls[0].0, "https://poorchat.net/api/auth/login");
        assert_eq!(calls[0].1["name"], "ala");
        assert_eq!(calls[0].1["password"], "haslo");
    }

    #[test]
    fn rest_login_402_needs_code() {
        let http = FakeHttp::replying(402, r#"{"email":"a@example.com"}"#);
        match rest_login(&http, "ala", "haslo").unwrap() {
            LoginOutcome::NeedsEmailCode { email } => assert_eq!(email, "a@example.com"),
            other => panic!("niespodziewany wynik: {other:?}"),
        }
    }

    #[test]
    fn rest_login_422_rejected() {
        for status in [422, 401, 500] {
            let http = FakeHttp::replying(status, r#"{"errors":{}}"#);
            assert!(matches!(
                rest_login(&http, "ala", "zle").unwrap(),
                LoginOutcome::Rejected
            ));
        }
    }

    #[test]
    fn rest_login_transport_error() {
        let http = FakeHttp {
            response: Err("brak sieci".into()),
            calls: Mutex::new(vec![]),
        };
        assert!(matches!(
            rest_login(&http, "ala", "x"),
            Err(NetError::Transport(_))
        ));
    }

    #[test]
    fn verify_email_posts_code_without_spaces() {
        let http = FakeHttp::replying(200, r#"{"token":"tok"}"#);
        let out = verify_email(&http, "a@example.com", "123 456").unwrap();
        assert!(matches!(out, LoginOutcome::Token(_)));
        let calls = http.calls.lock().unwrap();
        assert_eq!(calls[0].0, "https://poorchat.net/api/v2/auth/email/verify");
        assert_eq!(calls[0].1["email"], "a@example.com");
        assert_eq!(calls[0].1["code"], "123456");
    }

    #[test]
    fn secret_debug_does_not_print_value() {
        let outcome = LoginOutcome::Token(SecretString::from("super-tajny-token".to_string()));
        assert!(!format!("{outcome:?}").contains("super-tajny-token"));
    }
}
