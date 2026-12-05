# Raport zadania 8

- Naprawiono ostrzeżenie clippy w `src/auth.rs`: import `ExposeSecret` przeniesiony do modułu testów.
- `cargo clippy --all-targets -- -D warnings`: przechodzi (zostały tylko ostrzeżenia o nieużywanych zależnościach z manifestu).
- `cargo test`: 15 testów przeszło, 0 błędów.
- Zmiany w `src/auth.rs` i `src/config.rs` zatwierdzone jednym commitem.
- Uwaga: nie miałem treści briefu, więc zakres zadania 8 oparłem na zmianach już obecnych w drzewie roboczym.
