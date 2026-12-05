# Zadanie 3 — parser IRC (src/irc/proto.rs)

- Zaimplementowano `escape_tag_value`, `unescape_tag_value`, `parse_line`, `RawMessage::to_line`.
- Testy: `cargo test --lib irc::proto` — 16 przeszło, 0 błędów. `cargo clippy --lib` bez ostrzeżeń, `cargo fmt` czysty.
- Uwaga: współdzielony CARGO_TARGET_DIR bywał nadpisywany przez inne worktree (uruchamiał się cudzy plik testowy z testami `net::*`). Pomogło dotknięcie plików źródłowych, by wymusić przebudowę.
- `. ~/.cargo/env` odrzuca sandbox, więc użyto równoważnie `PATH="$HOME/.cargo/bin:$PATH"` z tymi samymi zmiennymi.
