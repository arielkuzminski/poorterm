//! Dyskowy cache odpowiedzi z ETag (`~/.cache/poorterm`).
//!
//! Klucz pliku to FNV-1a 64 z adresu zapisany szesnastkowo (bez dodatkowej zależności).
//! Zapis jest atomowy: plik tymczasowy + `rename`.
//!
//! FNV-1a 64 może kolidować, więc obok treści (`.bin`) i ETagu (`.etag`) zapisujemy pełny adres
//! (`.url`); `get` traktuje niezgodny lub brakujący adres (stare wpisy sprzed tej zmiany) jako brak
//! trafienia. Co `PRUNE_EVERY` zapisów `put` sam sprząta cache do limitu.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime},
};

/// Domyślny limit rozmiaru cache dyskowego (100 MiB).
pub const DEFAULT_CACHE_LIMIT: u64 = 100 * 1024 * 1024;

/// Co ile zapisów `put` uruchamia `prune`.
const PRUNE_EVERY: u64 = 32;
/// Pliki `*.tmp` starsze niż to są porzucone (przerwany zapis) i zostają usunięte.
const STALE_TMP_AGE: Duration = Duration::from_secs(3600);

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub struct DiskCache {
    root: PathBuf,
    limit: u64,
    puts: AtomicU64,
}

/// FNV-1a 64 bit.
fn fnv1a(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

impl DiskCache {
    pub fn new(root: PathBuf) -> Self {
        Self { root, limit: DEFAULT_CACHE_LIMIT, puts: AtomicU64::new(0) }
    }

    /// Ustawia limit rozmiaru używany przez okresowe sprzątanie w `put`.
    pub fn with_limit(mut self, limit: u64) -> Self {
        self.limit = limit;
        self
    }

    fn body_path(&self, url: &str) -> PathBuf {
        self.root.join(format!("{:016x}.bin", fnv1a(url.as_bytes())))
    }

    fn etag_path(&self, url: &str) -> PathBuf {
        self.root.join(format!("{:016x}.etag", fnv1a(url.as_bytes())))
    }

    fn url_path(&self, url: &str) -> PathBuf {
        self.root.join(format!("{:016x}.url", fnv1a(url.as_bytes())))
    }

    /// Treść i ETag, jeśli wpis istnieje i jego zapisany adres zgadza się z żądanym
    /// (kolizja skrótu lub wpis bez adresu to brak trafienia).
    pub fn get(&self, url: &str) -> Option<(Vec<u8>, Option<String>)> {
        let stored = fs::read(self.url_path(url)).ok()?;
        if stored != url.as_bytes() {
            return None;
        }
        let body = fs::read(self.body_path(url)).ok()?;
        let etag = fs::read_to_string(self.etag_path(url)).ok().filter(|s| !s.is_empty());
        Some((body, etag))
    }

    pub fn put(&self, url: &str, etag: Option<&str>, body: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.root)?;
        // Adres zapisujemy na końcu: przerwany zapis nowego wpisu zostawia wpis bez adresu (brak trafienia).
        // Nie usuwamy go wcześniej: na Windows równoległy `rename` na plik w stanie usuwania kończy się błędem.
        atomic_write(&self.body_path(url), body)?;
        match etag {
            Some(tag) => atomic_write(&self.etag_path(url), tag.as_bytes())?,
            None => {
                let _ = fs::remove_file(self.etag_path(url));
            }
        }
        atomic_write(&self.url_path(url), url.as_bytes())?;
        if (self.puts.fetch_add(1, Ordering::Relaxed) + 1).is_multiple_of(PRUNE_EVERY) {
            let _ = self.prune(self.limit);
        }
        Ok(())
    }

    /// Usuwa najstarsze wpisy, gdy łączny rozmiar plików w cache przekracza `max_bytes`.
    /// Pliki `*.tmp` starsze niż godzina są usuwane, młodsze (trwające zapisy) liczą się do rozmiaru.
    pub fn prune(&self, max_bytes: u64) -> io::Result<()> {
        self.prune_at(max_bytes, SystemTime::now())
    }

    fn prune_at(&self, max_bytes: u64, now: SystemTime) -> io::Result<()> {
        let entries = match fs::read_dir(&self.root) {
            Ok(rd) => rd,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        let mut total: u64 = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let len = meta.len();
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if path.extension().and_then(|e| e.to_str()) == Some("tmp") {
                let age = now.duration_since(modified).unwrap_or_default();
                if age > STALE_TMP_AGE {
                    let _ = fs::remove_file(&path);
                } else {
                    // Świeży plik tymczasowy to trwający zapis: liczymy rozmiar, ale go nie ruszamy.
                    total = total.saturating_add(len);
                }
                continue;
            }
            total = total.saturating_add(len);
            files.push((path, len, modified));
        }
        if total <= max_bytes {
            return Ok(());
        }
        files.sort_by_key(|(_, _, m)| *m);
        for (path, len, _) in files {
            if total <= max_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
                if path.extension().and_then(|e| e.to_str()) == Some("bin") {
                    for ext in ["etag", "url"] {
                        let sibling = path.with_extension(ext);
                        if let Ok(meta) = fs::metadata(&sibling)
                            && fs::remove_file(&sibling).is_ok()
                        {
                            total = total.saturating_sub(meta.len());
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("cache");
    let tmp = path.with_file_name(format!("{name}.{}.{seq}.tmp", std::process::id()));
    let write_res = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(data)?;
        file.sync_all().ok();
        Ok::<(), io::Error>(())
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_roundtrip_atomic() {
        let dir = std::env::temp_dir().join(format!("poorterm-cache-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cache = DiskCache::new(dir.clone());
        assert!(cache.get("https://a").is_none());
        cache.put("https://a", Some("\"e1\""), b"dane").unwrap();
        assert_eq!(cache.get("https://a"), Some((b"dane".to_vec(), Some("\"e1\"".to_string()))));
        cache.put("https://a", None, b"nowe").unwrap();
        assert_eq!(cache.get("https://a"), Some((b"nowe".to_vec(), None)));
        assert!(!dir.join("x.tmp").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn concurrent_puts_same_url_do_not_fail() {
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("poorterm-cache-race-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cache = Arc::new(DiskCache::new(dir.clone()));
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let cache = Arc::clone(&cache);
                std::thread::spawn(move || {
                    let payload = vec![i as u8; 1024];
                    for _ in 0..10 {
                        cache.put("https://cdn.poorchat.net/same.png", Some("\"e1\""), &payload).unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let (body, etag) = cache.get("https://cdn.poorchat.net/same.png").unwrap();
        assert_eq!(body.len(), 1024);
        assert_eq!(etag.as_deref(), Some("\"e1\""));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn prune_trims_oldest_entries_to_limit() {
        let dir = std::env::temp_dir().join(format!("poorterm-cache-prune-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cache = DiskCache::new(dir.clone());
        for i in 0..5 {
            cache.put(&format!("https://a/{i}"), None, &[0u8; 100]).unwrap();
        }
        cache.prune(250).unwrap();
        let remaining: u64 = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter_map(|e| e.metadata().ok().map(|m| m.len()))
            .sum();
        assert!(remaining <= 250, "remaining={remaining}");
        let _ = fs::remove_dir_all(dir);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("poorterm-cache-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn hash_collision_is_a_miss() {
        let dir = temp_dir("collision");
        let cache = DiskCache::new(dir.clone());
        cache.put("https://a/1", Some("\"e\""), b"dane-a").unwrap();
        // Symulacja kolizji FNV: pod hashem "https://a/1" leży wpis innego adresu.
        fs::write(cache.url_path("https://a/1"), b"https://inny/adres").unwrap();
        assert!(cache.get("https://a/1").is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn legacy_entry_without_url_is_a_miss_not_a_panic() {
        let dir = temp_dir("legacy");
        let cache = DiskCache::new(dir.clone());
        fs::create_dir_all(&dir).unwrap();
        fs::write(cache.body_path("https://a/1"), b"stare").unwrap();
        fs::write(cache.etag_path("https://a/1"), b"\"e\"").unwrap();
        assert!(cache.get("https://a/1").is_none());
        // Ponowny zapis naprawia wpis.
        cache.put("https://a/1", None, b"nowe").unwrap();
        assert_eq!(cache.get("https://a/1"), Some((b"nowe".to_vec(), None)));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn prune_removes_stale_tmp_and_counts_fresh_tmp() {
        let dir = temp_dir("tmp");
        let cache = DiskCache::new(dir.clone());
        cache.put("https://a/1", None, &[0u8; 100]).unwrap();
        let stale = dir.join("x.bin.1.1.tmp");
        let fresh = dir.join("y.bin.1.2.tmp");
        fs::write(&stale, [0u8; 500]).unwrap();
        fs::write(&fresh, [0u8; 500]).unwrap();
        let old = SystemTime::now() - Duration::from_secs(2 * 3600);
        fs::File::options().write(true).open(&stale).unwrap().set_modified(old).unwrap();
        // Limit mniejszy niż świeży tmp + wpis: wpis ma zniknąć, świeży tmp zostaje, stary tmp znika.
        cache.prune(550).unwrap();
        assert!(!stale.exists());
        assert!(fresh.exists());
        assert!(cache.get("https://a/1").is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn put_prunes_periodically() {
        let dir = temp_dir("periodic");
        let cache = DiskCache::new(dir.clone()).with_limit(2000);
        for i in 0..(PRUNE_EVERY * 3) {
            cache.put(&format!("https://a/{i}"), None, &[0u8; 400]).unwrap();
        }
        let total: u64 = fs::read_dir(&dir).unwrap().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
        // Po ostatnim sprzątaniu mogły dojść co najwyżej PRUNE_EVERY - 1 wpisów.
        assert!(total < 2000 + PRUNE_EVERY * 450, "total={total}");
        let _ = fs::remove_dir_all(dir);
    }
}
