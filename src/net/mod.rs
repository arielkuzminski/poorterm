//! HTTP: klient, pamięć podręczna, pula wątków.
//!
//! Typy i trait `Http` są zdefiniowane już w szkielecie (plan v1, zadanie 1), bo konsumują je
//! zadania pracujące równolegle (auth, api). Implementację `UreqHttp` i resztę dodaje zadanie 9.
pub mod cache;
pub mod pool;

/// Odpowiedź HTTP; statusy 4xx/5xx też są zwracane jako odpowiedź, nie jako błąd.
#[derive(Clone, Debug, Default)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// Wartość nagłówka bez rozróżniania wielkości liter w nazwie.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug)]
pub enum NetError {
    Transport(String),
    TooLarge,
    NotAllowed,
    BadContent(String),
    Status(u16),
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NetError::Transport(e) => write!(f, "błąd sieci: {e}"),
            NetError::TooLarge => write!(f, "odpowiedź za duża"),
            NetError::NotAllowed => write!(f, "adres spoza dozwolonych hostów"),
            NetError::BadContent(e) => write!(f, "nieoczekiwana treść: {e}"),
            NetError::Status(s) => write!(f, "status HTTP {s}"),
        }
    }
}

/// Klient HTTP za traitem, żeby testy mogły podstawić atrapę.
pub trait Http: Send + Sync {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, NetError>;
    fn post_json(
        &self,
        url: &str,
        body: &serde_json::Value,
        headers: &[(&str, &str)],
    ) -> Result<HttpResponse, NetError>;
}

/// Wynik pobrania zleconego puli (klucz = adres albo klucz obrazka).
#[derive(Debug)]
pub struct HttpDone {
    pub key: String,
    pub result: Result<Vec<u8>, NetError>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_lookup_is_case_insensitive() {
        let r = HttpResponse {
            status: 200,
            headers: vec![("Content-Type".into(), "image/png".into())],
            body: vec![],
        };
        assert_eq!(r.header("content-type"), Some("image/png"));
        assert_eq!(r.header("etag"), None);
    }
}
