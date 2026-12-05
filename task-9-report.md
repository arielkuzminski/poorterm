# Zadanie 9 — net (HTTP, cache, pula)

Status: DONE. `cargo test` — 14 testów przechodzi (w tym 12 z `net`).

- `src/net/mod.rs`: `UreqHttp` (timeout 20 s, User-Agent, 4xx/5xx jako odpowiedź, ciało ≤ 10 MiB przez `read_limited`), `host_allowed`, `fetch_image` (host, ETag, `Content-Type: image/*`).
- `src/net/cache.rs`: `DiskCache` (FNV-1a, zapis atomowy tmp+rename), `get_with_etag`.
- `src/net/pool.rs`: `Pool` (`BinaryHeap` + `Condvar`, FIFO w obrębie priorytetu), `Priority`.
- Uwaga: `post_json` wysyła `body.to_string()` z nagłówkiem Content-Type, bo `ureq` nie ma włączonej funkcji `json`.
