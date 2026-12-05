//! HTTP: klient, pamięć podręczna, pula wątków.
//!
//! Typy i trait `Http` są zdefiniowane już w szkielecie (plan v1, zadanie 1), bo konsumują je
//! zadania pracujące równolegle (auth, api). Implementację `UreqHttp` i resztę dodaje zadanie 9.
pub mod cache;
pub mod pool;

use std::io::Read;
use std::time::Duration;

pub use cache::{DiskCache, get_with_etag};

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

/// Górny limit rozmiaru ciała odpowiedzi (10 MiB).
const MAX_BODY: usize = 10 * 1024 * 1024;

/// Czyta co najwyżej `limit` bajtów; więcej → `TooLarge`.
fn read_limited(r: impl Read, limit: usize) -> Result<Vec<u8>, NetError> {
    let mut buf = Vec::new();
    r.take(limit as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| NetError::Transport(e.to_string()))?;
    if buf.len() > limit {
        return Err(NetError::TooLarge);
    }
    Ok(buf)
}

/// Klient oparty o `ureq`: limit czasu 20 s, ciało do 10 MiB, 4xx/5xx jako odpowiedź.
pub struct UreqHttp {
    agent: ureq::Agent,
}

impl UreqHttp {
    pub fn new() -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .user_agent(concat!("poorterm/", env!("CARGO_PKG_VERSION")))
            .http_status_as_error(false)
            .max_redirects(0)
            .build()
            .into();
        Self { agent }
    }

    fn finish(mut resp: ureq::http::Response<ureq::Body>) -> Result<HttpResponse, NetError> {
        let status = resp.status().as_u16();
        let headers = resp
            .headers()
            .iter()
            .filter_map(|(k, v)| Some((k.as_str().to_string(), v.to_str().ok()?.to_string())))
            .collect();
        let body = read_limited(resp.body_mut().as_reader(), MAX_BODY)?;
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

impl Default for UreqHttp {
    fn default() -> Self {
        Self::new()
    }
}

impl Http for UreqHttp {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, NetError> {
        let mut req = self.agent.get(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = req.call().map_err(|e| NetError::Transport(e.to_string()))?;
        Self::finish(resp)
    }

    fn post_json(
        &self,
        url: &str,
        body: &serde_json::Value,
        headers: &[(&str, &str)],
    ) -> Result<HttpResponse, NetError> {
        let mut req = self
            .agent
            .post(url)
            .header("Content-Type", "application/json");
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = req
            .send(body.to_string())
            .map_err(|e| NetError::Transport(e.to_string()))?;
        Self::finish(resp)
    }
}

/// Czy adres jest dozwolony: `https://` i host `poorchat.net` albo `*.poorchat.net`.
pub fn host_allowed(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    let host = match authority.rsplit_once(':') {
        Some((h, port)) if port.chars().all(|c| c.is_ascii_digit()) => h,
        _ => authority,
    };
    let host = host.to_ascii_lowercase();
    host == "poorchat.net" || host.ends_with(".poorchat.net")
}

/// Pobiera obrazek z dozwolonego hosta (ETag + cache), wymaga `Content-Type: image/*`.
pub fn fetch_image(http: &dyn Http, cache: &DiskCache, url: &str) -> Result<Vec<u8>, NetError> {
    if !host_allowed(url) {
        return Err(NetError::NotAllowed);
    }
    cache::get_validated(http, cache, url, &host_allowed, &|ct, body| {
        // `None` = treść z cache (zapisana już po walidacji Content-Type)
        if let Some(ct) = ct
            && !ct.trim().to_ascii_lowercase().starts_with("image/")
        {
            return Err(NetError::BadContent(format!("Content-Type: {ct}")));
        }
        if body.len() > MAX_BODY {
            return Err(NetError::TooLarge);
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Atrapa: zwraca zadane odpowiedzi i zapamiętuje nagłówki żądań.
    struct FakeHttp {
        responses: Mutex<Vec<HttpResponse>>,
        seen_headers: Mutex<Vec<HashMap<String, String>>>,
    }

    impl FakeHttp {
        fn new(responses: Vec<HttpResponse>) -> Self {
            Self {
                responses: Mutex::new(responses),
                seen_headers: Mutex::new(vec![]),
            }
        }
    }

    impl Http for FakeHttp {
        fn get(&self, _url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, NetError> {
            self.seen_headers.lock().unwrap().push(
                headers
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            );
            let mut r = self.responses.lock().unwrap();
            if r.is_empty() {
                return Err(NetError::Transport("brak odpowiedzi".into()));
            }
            Ok(r.remove(0))
        }
        fn post_json(
            &self,
            _url: &str,
            _body: &serde_json::Value,
            _headers: &[(&str, &str)],
        ) -> Result<HttpResponse, NetError> {
            Err(NetError::Transport("nie dotyczy".into()))
        }
    }

    fn resp(status: u16, ct: &str, etag: Option<&str>, body: &[u8]) -> HttpResponse {
        let mut headers = vec![("Content-Type".to_string(), ct.to_string())];
        if let Some(e) = etag {
            headers.push(("ETag".into(), e.into()));
        }
        HttpResponse {
            status,
            headers,
            body: body.to_vec(),
        }
    }

    fn cache_in(dir: &tempfile::TempDir) -> DiskCache {
        DiskCache::new(dir.path().to_path_buf())
    }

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

    #[test]
    fn host_allowed_cases() {
        assert!(host_allowed("https://cdn.poorchat.net/x"));
        assert!(host_allowed("https://poorchat.net/api"));
        assert!(host_allowed("https://static.poorchat.net:443/a/b?x=1"));
        assert!(!host_allowed("http://cdn.poorchat.net"));
        assert!(!host_allowed("https://evilpoorchat.net"));
        assert!(!host_allowed("https://i.ytimg.com"));
        assert!(!host_allowed("https://poorchat.net.evil.com/x"));
        assert!(!host_allowed("https://user@evil.com/poorchat.net"));
        assert!(!host_allowed("https://evil.com#.poorchat.net"));
    }

    #[test]
    fn rejects_non_image_content_type() {
        let dir = tempfile::tempdir().unwrap();
        let http = FakeHttp::new(vec![resp(200, "text/html", None, b"<html>")]);
        let r = fetch_image(&http, &cache_in(&dir), "https://static.poorchat.net/e/abc");
        assert!(matches!(r, Err(NetError::BadContent(_))), "{r:?}");
    }

    #[test]
    fn rejects_disallowed_host_without_request() {
        let dir = tempfile::tempdir().unwrap();
        let http = FakeHttp::new(vec![resp(200, "image/png", None, b"x")]);
        let r = fetch_image(&http, &cache_in(&dir), "https://i.ytimg.com/a.png");
        assert!(matches!(r, Err(NetError::NotAllowed)));
        assert!(http.seen_headers.lock().unwrap().is_empty());
    }

    #[test]
    fn fetch_image_caches_and_returns_body() {
        let dir = tempfile::tempdir().unwrap();
        let cache = cache_in(&dir);
        let url = "https://static.poorchat.net/e/abc/2x";
        let http = FakeHttp::new(vec![resp(200, "image/png", Some("\"v1\""), b"PNG")]);
        assert_eq!(fetch_image(&http, &cache, url).unwrap(), b"PNG");
        assert_eq!(cache.get(url).unwrap().1.as_deref(), Some("\"v1\""));
    }

    #[test]
    fn rejects_oversized_body() {
        let data = [0u8; 100];
        assert!(matches!(
            read_limited(&data[..], 50),
            Err(NetError::TooLarge)
        ));
        assert_eq!(read_limited(&data[..], 100).unwrap().len(), 100);
    }

    #[test]
    fn error_status_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let http = FakeHttp::new(vec![resp(404, "text/plain", None, b"nie")]);
        let r = fetch_image(&http, &cache_in(&dir), "https://static.poorchat.net/e/x");
        assert!(matches!(r, Err(NetError::Status(404))));
    }

    #[test]
    fn redirect_to_foreign_or_http_host_is_rejected() {
        for loc in ["https://evil.com/a.png", "http://static.poorchat.net/a.png"] {
            let dir = tempfile::tempdir().unwrap();
            let mut redirect = resp(302, "text/html", None, b"");
            redirect.headers.push(("Location".into(), loc.into()));
            let http = FakeHttp::new(vec![redirect, resp(200, "image/png", None, b"PNG")]);
            let r = fetch_image(&http, &cache_in(&dir), "https://static.poorchat.net/e/a");
            assert!(matches!(r, Err(NetError::NotAllowed)), "{loc}: {r:?}");
            assert_eq!(http.seen_headers.lock().unwrap().len(), 1, "{loc}");
        }
    }

    #[test]
    fn redirect_to_allowed_host_is_followed() {
        let dir = tempfile::tempdir().unwrap();
        let mut redirect = resp(302, "text/html", None, b"");
        redirect
            .headers
            .push(("Location".into(), "https://cdn.poorchat.net/b.png".into()));
        let http = FakeHttp::new(vec![redirect, resp(200, "image/png", None, b"PNG")]);
        let r = fetch_image(&http, &cache_in(&dir), "https://static.poorchat.net/e/a");
        assert_eq!(r.unwrap(), b"PNG");
    }
}
