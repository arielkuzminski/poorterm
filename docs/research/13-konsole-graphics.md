# 13 — Grafika i emotki w Konsole (Fedora)

**Status:** zakończony

## Cel
Ustalić, dlaczego na Fedorze (KDE Plasma, Wayland, Konsole 26.12) obrazki są rozpikselizowane, a emotek nie ma, mimo że na Windows Terminal wszystko działa.

## Fakty potwierdzone (2026-12-17)
- Konsole 26.12.0: `KONSOLE_VERSION=261200`, `TERM=xterm-256color`, `COLORTERM=truecolor`, sesja Wayland. Brak `TERM_PROGRAM` i `WT_SESSION`.
- `ratatui-image` 12.0.0 (`picker.rs:133-140`): przy ustawionym `KONSOLE_VERSION` nadpisuje `blacklist_protocols` na `[Kitty, Sixel]`. Bez sondy DA1 wynik to `Halfblocks`.
- W kodzie poorterm (`src/run.rs`, `build_picker`) czarna lista dotyczy tylko iTerm2, więc w trybie `auto` Konsole zawsze dostaje półbloki.
- Półbloki mają 1×2 piksele na komórkę, więc obrazki wyglądają na rozpikselizowane. Przy półblokach `emotes_as_images` ma wartość `false` (`src/run.rs:125`), więc emotki są tekstem, a pobieranie ich jest pomijane (`src/run.rs:657-659`).
- Test na żywo (użytkownik, 2026-12-17): `./target/release/poorterm --protocol=sixel` w Konsole daje **ostre emotki i obrazki, bez artefaktów**.
- Konsole od wersji 22.04 obsługuje Sixel i `CSI 16t` (changelog KDE). Kitty graphics i iTerm2 są tylko częściowo zgodne (KDE bug 498207).
- Ryzyka upstream: KDE bug 456354 (tekst nadpisuje obraz) i 510927 (obraz w złym wierszu). Na żywo przy zwykłym przewijaniu nie zaobserwowano ich w teście z 2026-12-17.

## Wnioski
- Problem leży w wykrywaniu protokołu w `ratatui-image`, a nie w braku wsparcia Sixel w Konsole.
- Obejście `--protocol=sixel` działa, ale użytkownik nie powinien go musieć ustawiać. Auto-detekcja w Konsole ma sama odpytać terminal o Sixel (DA1, atrybut `4`) i rozmiar komórki (`CSI 16t`).
- Gdy terminal nie potwierdzi Sixela, zostają półbloki, jak dotąd.

## Otwarte
- Zachowanie przy zmianie zoomu czcionki w Konsole (rozmiar komórki w pikselach nie jest odświeżany, bo `Picker` powstaje raz na starcie).
- Pomiar na żywo odpowiedzi DA1 w Konsole 26.12 (atrybut `4`) — weryfikowany pośrednio, przez sukces `--protocol=sixel`.
