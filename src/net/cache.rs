//! Dyskowy cache odpowiedzi z ETag (`~/.cache/poorterm`).
//!
//! Klucz pliku to FNV-1a 64 z adresu zapisany szesnastkowo (bez dodatkowej zależności).
//! Zapis jest atomowy: plik tymczasowy + `rename`.

use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};

pub struct DiskCache {
    root: PathBuf,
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
        Self { root }
    }

    fn body_path(&self, url: &str) -> PathBuf {
        self.root.join(format!("{:016x}.bin", fnv1a(url.as_bytes())))
    }

    fn etag_path(&self, url: &str) -> PathBuf {
        self.root.join(format!("{:016x}.etag", fnv1a(url.as_bytes())))
    }

    /// Treść i ETag, jeśli wpis istnieje.
    pub fn get(&self, url: &str) -> Option<(Vec<u8>, Option<String>)> {
        let body = fs::read(self.body_path(url)).ok()?;
        let etag = fs::read_to_string(self.etag_path(url)).ok().filter(|s| !s.is_empty());
        Some((body, etag))
    }

    pub fn put(&self, url: &str, etag: Option<&str>, body: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.root)?;
        atomic_write(&self.body_path(url), body)?;
        match etag {
            Some(tag) => atomic_write(&self.etag_path(url), tag.as_bytes()),
            None => {
                let _ = fs::remove_file(self.etag_path(url));
                Ok(())
            }
        }
    }
}

fn atomic_write(path: &std::path::Path, data: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(data)?;
        file.sync_all().ok();
    }
    fs::rename(&tmp, path)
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
}
