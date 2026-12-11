//! HTTP: trait `Http` (atrapa w testach), klient `ureq`, pobieranie obrazków z cache i ETag.

pub mod cache;
pub mod pool;

use std::{io::Read, time::Duration};

use cache::DiskCache;

/// Limit rozmiaru treści odpowiedzi (10 MiB).
pub const MAX_BODY: usize = 10 * 1024 * 1024;

pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// Nagłówek bez rozróżniania wielkości liter.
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
            NetError::Transport(e) => write!(f, "sieć: {e}"),
            NetError::TooLarge => write!(f, "odpowiedź za duża"),
            NetError::NotAllowed => write!(f, "adres poza dozwolonymi hostami"),
            NetError::BadContent(c) => write!(f, "nieoczekiwana treść: {c}"),
            NetError::Status(s) => write!(f, "kod HTTP {s}"),
        }
    }
}

/// Abstrakcja HTTP. Statusy 4xx/5xx zwracane są jako `HttpResponse`, nie jako błąd.
pub trait Http: Send + Sync {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, NetError>;
    fn post_json(
        &self,
        url: &str,
        body: &serde_json::Value,
        headers: &[(&str, &str)],
    ) -> Result<HttpResponse, NetError>;
}

/// Prawdziwy klient HTTP (ureq, rustls). Timeout 20 s, User-Agent `poorterm/<wersja>`.
pub struct UreqHttp {
    agent: ureq::Agent,
}

impl Default for UreqHttp {
    fn default() -> Self {
        Self::new()
    }
}

impl UreqHttp {
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            // Redirecty obsługujemy ręcznie (`get_following`), żeby każdy cel przeszedł `host_allowed`.
            .max_redirects(0)
            .user_agent(concat!("poorterm/", env!("CARGO_PKG_VERSION")))
            .build();
        Self { agent: config.into() }
    }

    fn finish(response: ureq::http::Response<ureq::Body>) -> Result<HttpResponse, NetError> {
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
            .collect();
        let mut body = response.into_body();
        let body = read_limited(&mut body.as_reader(), MAX_BODY)?;
        Ok(HttpResponse { status, headers, body })
    }
}

impl Http for UreqHttp {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, NetError> {
        let mut req = self.agent.get(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let response = req.call().map_err(|e| NetError::Transport(e.to_string()))?;
        Self::finish(response)
    }

    fn post_json(
        &self,
        url: &str,
        body: &serde_json::Value,
        headers: &[(&str, &str)],
    ) -> Result<HttpResponse, NetError> {
        let mut req = self.agent.post(url).header("Content-Type", "application/json");
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let response = req
            .send(body.to_string())
            .map_err(|e| NetError::Transport(e.to_string()))?;
        Self::finish(response)
    }
}

/// Czyta najwyżej `limit` bajtów; więcej → `TooLarge` (pamięć ograniczona).
pub fn read_limited(r: &mut impl Read, limit: usize) -> Result<Vec<u8>, NetError> {
    let mut out = Vec::new();
    let mut limited = r.take(limit as u64 + 1);
    limited
        .read_to_end(&mut out)
        .map_err(|e| NetError::Transport(e.to_string()))?;
    if out.len() > limit {
        return Err(NetError::TooLarge);
    }
    Ok(out)
}

/// Czy adres to `https://` na `poorchat.net` albo jego poddomenie.
pub fn host_allowed(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    // Obrona w głąb: bez userinfo, średników, backslashy, procentów, białych znaków i znaków sterujących.
    if authority.contains(['@', ';', '\\', '%']) || authority.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    if let Some(port) = port
        && !(!port.is_empty()
            && port.len() <= 5
            && port.bytes().all(|b| b.is_ascii_digit())
            && port.parse::<u32>().is_ok_and(|p| (1..=65535).contains(&p)))
    {
        return false;
    }
    let host = host.to_lowercase();
    if !host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-') {
        return false;
    }
    host == "poorchat.net" || host.ends_with(".poorchat.net")
}

/// Maksymalna liczba ręcznie podążanych redirectów.
const MAX_REDIRECTS: usize = 3;

/// Wylicza cel redirectu: adres bezwzględny `https://` albo ścieżka od `/` na tym samym hoście.
/// Każdy cel musi przejść `host_allowed`; inny schemat, host spoza listy i adresy IP są odrzucane.
fn redirect_target(current: &str, location: &str) -> Result<String, NetError> {
    let target = if location.starts_with('/') && !location.starts_with("//") {
        let rest = current.strip_prefix("https://").ok_or(NetError::NotAllowed)?;
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        format!("https://{authority}{location}")
    } else {
        location.to_string()
    };
    if host_allowed(&target) { Ok(target) } else { Err(NetError::NotAllowed) }
}

/// GET z ręcznym podążaniem za redirectami (max `MAX_REDIRECTS`, każdy cel przechodzi `host_allowed`).
/// Żądania z `Authorization` nie podążają wcale (token nie może trafić pod inny adres).
pub(crate) fn get_following(http: &dyn Http, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, NetError> {
    let mut current = url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        let resp = http.get(&current, headers)?;
        if !matches!(resp.status, 301 | 302 | 303 | 307 | 308) {
            return Ok(resp);
        }
        if headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("authorization")) {
            return Err(NetError::Status(resp.status));
        }
        let location = resp.header("location").ok_or(NetError::Status(resp.status))?;
        current = redirect_target(&current, location)?;
    }
    Err(NetError::Transport(String::from("zbyt wiele przekierowań")))
}

/// Pobiera zasób z cache i ETag; `check` waliduje świeżą odpowiedź przed zapisem.
fn fetch_cached(
    http: &dyn Http,
    cache: &DiskCache,
    url: &str,
    check: impl Fn(&HttpResponse) -> Result<(), NetError>,
) -> Result<Vec<u8>, NetError> {
    let cached = cache.get(url);
    let mut headers: Vec<(&str, &str)> = Vec::new();
    if let Some((_, Some(etag))) = &cached {
        headers.push(("If-None-Match", etag.as_str()));
    }
    let resp = get_following(http, url, &headers)?;
    match resp.status {
        304 => cached.map(|(body, _)| body).ok_or(NetError::Status(304)),
        200..=299 => {
            check(&resp)?;
            let _ = cache.put(url, resp.header("etag"), &resp.body);
            Ok(resp.body)
        }
        s => Err(NetError::Status(s)),
    }
}

/// Zasób JSON/tekst z ETag (np. listy emotek).
pub fn get_with_etag(http: &dyn Http, cache: &DiskCache, url: &str) -> Result<Vec<u8>, NetError> {
    fetch_cached(http, cache, url, |_| Ok(()))
}

/// Czy zasób jest niezmienny (hash/wersja w adresie), więc trafienie w cache nie wymaga HTTP.
pub fn is_immutable_asset(url: &str) -> bool {
    url.starts_with("https://static.poorchat.net/emoticons/")
        || url.starts_with("https://attachments.poorchat.net/")
}

/// Obrazek: tylko dozwolony host i `Content-Type: image/*` (albo strumień binarny z nagłówkiem obrazka).
pub fn fetch_image(http: &dyn Http, cache: &DiskCache, url: &str) -> Result<Vec<u8>, NetError> {
    if !host_allowed(url) {
        return Err(NetError::NotAllowed);
    }
    if is_immutable_asset(url)
        && let Some((body, _)) = cache.get(url)
    {
        return Ok(body);
    }
    fetch_cached(http, cache, url, |resp| {
        let ct = resp.header("content-type").unwrap_or("").to_ascii_lowercase();
        let is_image = ct.starts_with("image/")
            || ((ct.is_empty() || ct.starts_with("application/octet-stream"))
                && image::guess_format(&resp.body).is_ok());
        if is_image { Ok(()) } else { Err(NetError::BadContent(ct)) }
    })
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use std::sync::Mutex;

    /// Atrapa HTTP: zwraca zaprogramowaną odpowiedź i zapamiętuje nagłówki żądania.
    pub struct FakeHttp {
        pub status: u16,
        pub content_type: String,
        pub body: Vec<u8>,
        pub seen_headers: Mutex<Vec<(String, String)>>,
    }

    impl FakeHttp {
        pub fn new(status: u16, content_type: &str, body: &[u8]) -> Self {
            Self {
                status,
                content_type: content_type.to_string(),
                body: body.to_vec(),
                seen_headers: Mutex::new(Vec::new()),
            }
        }
    }

    impl Http for FakeHttp {
        fn get(&self, _url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, NetError> {
            let mut seen = self.seen_headers.lock().unwrap();
            seen.extend(headers.iter().map(|(k, v)| (k.to_string(), v.to_string())));
            Ok(HttpResponse {
                status: self.status,
                headers: vec![
                    ("Content-Type".into(), self.content_type.clone()),
                    ("ETag".into(), "\"v1\"".into()),
                ],
                body: self.body.clone(),
            })
        }

        fn post_json(
            &self,
            _url: &str,
            _body: &serde_json::Value,
            _headers: &[(&str, &str)],
        ) -> Result<HttpResponse, NetError> {
            Ok(HttpResponse { status: self.status, headers: vec![], body: self.body.clone() })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use test_support::FakeHttp;

    #[test]
    fn host_allowed_cases() {
        assert!(host_allowed("https://cdn.poorchat.net/x"));
        assert!(host_allowed("https://poorchat.net/api"));
        assert!(host_allowed("https://static.poorchat.net:443/emoticons/a/1x"));
        assert!(!host_allowed("http://cdn.poorchat.net"));
        assert!(!host_allowed("https://evilpoorchat.net"));
        assert!(!host_allowed("https://poorchat.net.evil.com/x"));
        assert!(!host_allowed("https://i.ytimg.com"));
        assert!(!host_allowed("https://user@poorchat.net/x"));
    }

    #[test]
    fn host_allowed_rejects_malformed_authority() {
        for url in [
            "https://evil.com\\.poorchat.net/x",
            "https://a.poorchat.net:99999/x",
            "https://a.poorchat.net:0/x",
            "https://a.poorchat.net:/x",
            "https://a.poorchat.net:44a/x",
            "https://a.poorchat.net:-1/x",
            "https://x;.poorchat.net/x",
            "https://x%2e.poorchat.net/x",
            "https://x y.poorchat.net/x",
            "https://x\t.poorchat.net/x",
            "https://ż.poorchat.net/x",
            "https://[::1]:443/x",
            "https://a_b.poorchat.net/x",
        ] {
            assert!(!host_allowed(url), "{url:?}");
        }
        assert!(host_allowed("https://CDN.PoorChat.NET:65535/x"));
        assert!(host_allowed("https://a.poorchat.net:1/x"));
    }

    #[test]
    fn rejects_non_image_content_type() {
        let dir = std::env::temp_dir().join(format!("poorterm-test-ct-{}", std::process::id()));
        let cache = DiskCache::new(dir.clone());
        let http = FakeHttp::new(200, "text/html", b"<html>");
        let r = fetch_image(&http, &cache, "https://cdn.poorchat.net/a.png");
        assert!(matches!(r, Err(NetError::BadContent(_))), "{r:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_oversized_body() {
        let big = vec![0u8; MAX_BODY + 10];
        assert!(matches!(read_limited(&mut big.as_slice(), MAX_BODY), Err(NetError::TooLarge)));
        assert_eq!(read_limited(&mut &b"abc"[..], MAX_BODY).unwrap(), b"abc");
    }

    #[test]
    fn etag_304_uses_cache() {
        let dir = std::env::temp_dir().join(format!("poorterm-test-etag-{}", std::process::id()));
        let cache = DiskCache::new(dir.clone());
        let url = "https://poorchat.net/api/emoticons";
        cache.put(url, Some("\"v1\""), b"[cached]").unwrap();
        let http = FakeHttp::new(304, "application/json", b"");
        let body = get_with_etag(&http, &cache, url).unwrap();
        assert_eq!(body, b"[cached]");
        let seen = http.seen_headers.lock().unwrap();
        assert!(seen.iter().any(|(k, v)| k == "If-None-Match" && v == "\"v1\""));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn immutable_asset_served_from_cache_without_http() {
        struct PanicHttp;
        impl Http for PanicHttp {
            fn get(&self, _: &str, _: &[(&str, &str)]) -> Result<HttpResponse, NetError> {
                panic!("nie powinno być zapytania HTTP");
            }
            fn post_json(&self, _: &str, _: &serde_json::Value, _: &[(&str, &str)]) -> Result<HttpResponse, NetError> {
                unreachable!()
            }
        }
        let dir = std::env::temp_dir().join(format!("poorterm-test-imm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = DiskCache::new(dir.clone());
        let url = "https://static.poorchat.net/emoticons/Kappa.png/1x";
        cache.put(url, None, b"cached-emote").unwrap();
        assert_eq!(fetch_image(&PanicHttp, &cache, url).unwrap(), b"cached-emote");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn accepts_octet_stream_with_valid_image_magic() {
        let dir = std::env::temp_dir().join(format!("poorterm-test-oct-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = DiskCache::new(dir.clone());
        // Nagłówek PNG (wystarcza dla guess_format).
        let png_magic = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        let http = FakeHttp::new(200, "application/octet-stream", png_magic);
        assert!(fetch_image(&http, &cache, "https://cdn.poorchat.net/a.png").is_ok());
        let html = FakeHttp::new(200, "application/octet-stream", b"<html>not image</html>");
        assert!(matches!(
            fetch_image(&html, &cache, "https://cdn.poorchat.net/b.png"),
            Err(NetError::BadContent(_))
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Atrapa z kolejką odpowiedzi (redirecty); zapamiętuje odwiedzone adresy.
    struct SeqHttp {
        responses: Mutex<Vec<HttpResponse>>,
        urls: Mutex<Vec<String>>,
    }

    impl SeqHttp {
        fn new(responses: Vec<HttpResponse>) -> Self {
            Self { responses: Mutex::new(responses), urls: Mutex::new(Vec::new()) }
        }
    }

    impl Http for SeqHttp {
        fn get(&self, url: &str, _: &[(&str, &str)]) -> Result<HttpResponse, NetError> {
            self.urls.lock().unwrap().push(url.to_string());
            let mut q = self.responses.lock().unwrap();
            if q.is_empty() { Err(NetError::Transport("kolejka pusta".into())) } else { Ok(q.remove(0)) }
        }
        fn post_json(&self, _: &str, _: &serde_json::Value, _: &[(&str, &str)]) -> Result<HttpResponse, NetError> {
            unreachable!()
        }
    }

    fn redirect(location: &str) -> HttpResponse {
        HttpResponse { status: 302, headers: vec![("Location".into(), location.into())], body: vec![] }
    }

    fn png_ok() -> HttpResponse {
        HttpResponse {
            status: 200,
            headers: vec![("Content-Type".into(), "image/png".into())],
            body: b"\x89PNG\r\n\x1a\n".to_vec(),
        }
    }

    fn temp_cache(name: &str) -> (DiskCache, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("poorterm-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (DiskCache::new(dir.clone()), dir)
    }

    #[test]
    fn redirect_to_allowed_host_is_followed() {
        let (cache, dir) = temp_cache("redir-ok");
        let http = SeqHttp::new(vec![redirect("https://cdn.poorchat.net/b.png"), png_ok()]);
        assert!(fetch_image(&http, &cache, "https://cdn.poorchat.net/a.png").is_ok());
        assert_eq!(http.urls.lock().unwrap().len(), 2);
        let rel = SeqHttp::new(vec![redirect("/b.png"), png_ok()]);
        assert!(fetch_image(&rel, &cache, "https://cdn.poorchat.net/a2.png").is_ok());
        assert_eq!(rel.urls.lock().unwrap()[1], "https://cdn.poorchat.net/b.png");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn redirect_to_bad_target_is_rejected() {
        let (cache, dir) = temp_cache("redir-bad");
        for (i, loc) in [
            "https://evil.com/x.png",
            "http://cdn.poorchat.net/x.png",
            "https://127.0.0.1/x.png",
            "//evil.com/x.png",
            "ftp://cdn.poorchat.net/x",
        ]
        .iter()
        .enumerate()
        {
            let http = SeqHttp::new(vec![redirect(loc), png_ok()]);
            let r = fetch_image(&http, &cache, &format!("https://cdn.poorchat.net/r{i}.png"));
            assert!(matches!(r, Err(NetError::NotAllowed)), "{loc}: {r:?}");
            assert_eq!(http.urls.lock().unwrap().len(), 1, "nie wolno odpytać złego celu: {loc}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn redirect_loop_is_limited() {
        let (cache, dir) = temp_cache("redir-loop");
        let many = (0..10).map(|_| redirect("https://cdn.poorchat.net/loop.png")).collect();
        let http = SeqHttp::new(many);
        let r = fetch_image(&http, &cache, "https://cdn.poorchat.net/loop.png");
        assert!(matches!(r, Err(NetError::Transport(_))), "{r:?}");
        assert_eq!(http.urls.lock().unwrap().len(), MAX_REDIRECTS + 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn authorization_request_never_follows_redirect() {
        let http = SeqHttp::new(vec![redirect("https://cdn.poorchat.net/x"), png_ok()]);
        let r = get_following(&http, "https://poorchat.net/api/x", &[("Authorization", "t")]);
        assert!(matches!(r.err(), Some(NetError::Status(302))));
        assert_eq!(http.urls.lock().unwrap().len(), 1);
    }
}
