//! Pamięć podręczna na dysku z obsługą ETag.

use super::{Http, NetError};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// FNV-1a 64-bitowy.
pub(crate) fn fnv1a64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Cache plikowy: nazwa pliku = FNV-1a adresu; pierwsza linia pliku to ETag (może być pusta).
pub struct DiskCache {
    root: PathBuf,
}

impl DiskCache {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn path_for(&self, url: &str) -> PathBuf {
        self.root.join(format!("{:016x}", fnv1a64(url.as_bytes())))
    }

    /// (treść, etag)
    pub fn get(&self, url: &str) -> Option<(Vec<u8>, Option<String>)> {
        let data = std::fs::read(self.path_for(url)).ok()?;
        let nl = data.iter().position(|&b| b == b'\n')?;
        let etag = std::str::from_utf8(&data[..nl]).ok()?;
        let etag = (!etag.is_empty()).then(|| etag.to_string());
        Some((data[nl + 1..].to_vec(), etag))
    }

    /// Zapis atomowy: plik tymczasowy + `rename`.
    pub fn put(&self, url: &str, etag: Option<&str>, body: &[u8]) -> io::Result<()> {
        std::fs::create_dir_all(&self.root)?;
        let dest = self.path_for(url);
        let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = self.root.join(format!(".tmp-{}-{n}", std::process::id()));
        let mut data = Vec::with_capacity(body.len() + 64);
        data.extend_from_slice(etag.unwrap_or("").replace('\n', "").as_bytes());
        data.push(b'\n');
        data.extend_from_slice(body);
        let res = std::fs::write(&tmp, &data).and_then(|_| std::fs::rename(&tmp, &dest));
        if res.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        res
    }
}

/// Walidator treści: (Content-Type, ciało).
type Validator = dyn Fn(Option<&str>, &[u8]) -> Result<(), NetError>;

/// Najwyżej tyle przekierowań obsługujemy ręcznie.
const MAX_HOPS: usize = 3;

/// Wyznacza bezwzględny adres z nagłówka `Location` względem bieżącego adresu.
fn resolve_location(current: &str, loc: &str) -> Option<String> {
    if loc.starts_with("https://") || loc.starts_with("http://") {
        return Some(loc.to_string());
    }
    let (scheme, rest) = current.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    loc.starts_with('/')
        .then(|| format!("{scheme}://{authority}{loc}"))
}

/// Wspólny rdzeń pobierania: `If-None-Match`, ręczne przekierowania (każdy cel musi spełnić
/// `allow`), 304 → treść z dysku, 2xx → zapis do cache. `validate(content_type, body)` jest
/// wywoływany przed zapisem oraz dla treści z cache przy 304 (wtedy `content_type` = `None`).
pub fn get_validated(
    http: &dyn Http,
    cache: &DiskCache,
    url: &str,
    allow: &dyn Fn(&str) -> bool,
    validate: &Validator,
) -> Result<Vec<u8>, NetError> {
    let cached = cache.get(url);
    let mut current = url.to_string();
    for hop in 0..=MAX_HOPS {
        let mut hdrs: Vec<(&str, &str)> = Vec::new();
        if hop == 0
            && let Some((_, Some(etag))) = &cached
        {
            hdrs.push(("If-None-Match", etag.as_str()));
        }
        let resp = http.get(&current, &hdrs)?;
        match resp.status {
            304 => {
                let (body, _) =
                    cached.ok_or_else(|| NetError::BadContent("304 bez wpisu w cache".into()))?;
                validate(None, &body)?;
                return Ok(body);
            }
            200..=299 => {
                validate(resp.header("content-type"), &resp.body)?;
                let _ = cache.put(url, resp.header("etag"), &resp.body);
                return Ok(resp.body);
            }
            301 | 302 | 303 | 307 | 308 => {
                let next = resp
                    .header("location")
                    .and_then(|l| resolve_location(&current, l))
                    .ok_or_else(|| NetError::BadContent("przekierowanie bez Location".into()))?;
                if !allow(&next) {
                    return Err(NetError::NotAllowed);
                }
                current = next;
            }
            s => return Err(NetError::Status(s)),
        }
    }
    Err(NetError::BadContent("zbyt wiele przekierowań".into()))
}

/// GET z `If-None-Match`; 304 → treść z dysku, 200 → zapis do cache. Przekierowania tylko
/// na dozwolone hosty.
pub fn get_with_etag(http: &dyn Http, cache: &DiskCache, url: &str) -> Result<Vec<u8>, NetError> {
    get_validated(http, cache, url, &super::host_allowed, &|_, _| Ok(()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Http, HttpResponse, NetError};
    use std::collections::HashMap;
    use std::sync::Mutex;

    struct Fake {
        responses: Mutex<Vec<HttpResponse>>,
        seen: Mutex<Vec<HashMap<String, String>>>,
    }

    impl Fake {
        fn new(responses: Vec<HttpResponse>) -> Self {
            Self {
                responses: Mutex::new(responses),
                seen: Mutex::new(vec![]),
            }
        }
    }

    impl Http for Fake {
        fn get(&self, _u: &str, h: &[(&str, &str)]) -> Result<HttpResponse, NetError> {
            self.seen.lock().unwrap().push(
                h.iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            );
            Ok(self.responses.lock().unwrap().remove(0))
        }
        fn post_json(
            &self,
            _u: &str,
            _b: &serde_json::Value,
            _h: &[(&str, &str)],
        ) -> Result<HttpResponse, NetError> {
            unreachable!()
        }
    }

    fn r(status: u16, etag: Option<&str>, body: &[u8]) -> HttpResponse {
        HttpResponse {
            status,
            headers: etag
                .map(|e| ("etag".to_string(), e.to_string()))
                .into_iter()
                .collect(),
            body: body.to_vec(),
        }
    }

    #[test]
    fn cache_roundtrip_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let cache = DiskCache::new(dir.path().join("sub"));
        assert!(cache.get("https://a/b").is_none());
        cache.put("https://a/b", Some("\"e1\""), b"tresc").unwrap();
        assert_eq!(
            cache.get("https://a/b"),
            Some((b"tresc".to_vec(), Some("\"e1\"".to_string())))
        );
        cache.put("https://a/b", None, b"nowa\nlinia").unwrap();
        assert_eq!(
            cache.get("https://a/b"),
            Some((b"nowa\nlinia".to_vec(), None))
        );
        // po zapisie nie zostają pliki tymczasowe
        let names: Vec<_> = std::fs::read_dir(dir.path().join("sub"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(!names[0].contains("tmp"));
    }

    #[test]
    fn fnv1a_known_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf29ce484222325);
        assert_eq!(fnv1a64(b"a"), 0xaf63dc4c8601ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x85944171f73967e8);
    }

    #[test]
    fn etag_304_uses_cache() {
        let dir = tempfile::tempdir().unwrap();
        let cache = DiskCache::new(dir.path().to_path_buf());
        let http = Fake::new(vec![r(200, Some("\"v1\""), b"stare"), r(304, None, b"")]);
        let url = "https://static.poorchat.net/x";
        assert_eq!(get_with_etag(&http, &cache, url).unwrap(), b"stare");
        assert_eq!(get_with_etag(&http, &cache, url).unwrap(), b"stare");
        let seen = http.seen.lock().unwrap();
        assert!(!seen[0].contains_key("If-None-Match"));
        assert_eq!(
            seen[1].get("If-None-Match").map(String::as_str),
            Some("\"v1\"")
        );
    }

    #[test]
    fn etag_200_replaces_cache() {
        let dir = tempfile::tempdir().unwrap();
        let cache = DiskCache::new(dir.path().to_path_buf());
        cache.put("u", Some("a"), b"old").unwrap();
        let http = Fake::new(vec![r(200, Some("b"), b"new")]);
        assert_eq!(get_with_etag(&http, &cache, "u").unwrap(), b"new");
        assert_eq!(
            cache.get("u").unwrap(),
            (b"new".to_vec(), Some("b".to_string()))
        );
    }
}
