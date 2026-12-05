//! Czas serwera zapisany w msgid (UUID w wersji 1).
use chrono::{DateTime, Utc};

/// Przesunięcie między 1582-10-15 (epoka UUID) a 1970-01-01, w setkach ns.
const UUID_EPOCH_OFFSET: u64 = 0x01B2_1DD2_1381_4000;

/// Zamienia UUIDv1 na czas serwera. Inne wersje lub śmieci dają `None`.
pub fn msgid_time(id: &str) -> Option<DateTime<Utc>> {
    let parts: Vec<&str> = id.trim().split('-').collect();
    if parts.len() != 5 || parts[0].len() != 8 || parts[1].len() != 4 || parts[2].len() != 4 {
        return None;
    }
    let low = u64::from_str_radix(parts[0], 16).ok()?;
    let mid = u64::from_str_radix(parts[1], 16).ok()?;
    let hi_ver = u64::from_str_radix(parts[2], 16).ok()?;
    if hi_ver >> 12 != 1 {
        return None;
    }
    let ticks = ((hi_ver & 0x0fff) << 48) | (mid << 32) | low;
    let unix_ticks = ticks.checked_sub(UUID_EPOCH_OFFSET)?;
    let secs = i64::try_from(unix_ticks / 10_000_000).ok()?;
    let nanos = ((unix_ticks % 10_000_000) * 100) as u32;
    DateTime::from_timestamp(secs, nanos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    #[test]
    fn msgid_time_matches_server_clock() {
        let t = msgid_time("9a3c1759-f0e6-11f1-8aa0-6df85ec12e95").unwrap();
        let expected = DateTime::parse_from_rfc3339("2026-12-05T20:01:04.596Z").unwrap();
        let diff = (t.timestamp_millis() - expected.timestamp_millis()).abs();
        assert!(diff <= 1, "t = {t}");
    }

    #[test]
    fn msgid_time_rejects_non_v1() {
        assert_eq!(msgid_time("f47ac10b-58cc-4372-a567-0e02b2c3d479"), None);
        assert_eq!(msgid_time("nie-uuid"), None);
        assert_eq!(msgid_time(""), None);
    }
}
