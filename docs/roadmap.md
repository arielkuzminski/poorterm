# Mapa drogowa

| Etap | Zakres | Gotowe, gdy |
|---|---|---|
| **M0 — Research** ✅ (2026-12-05) | wszystkie notatki w `research/`, ADR-y 0002–0006 rozstrzygnięte | każda notatka ma status „zakończony”, ADR-y *Accepted* |
| **v1 — Czat z obrazkami i emotkami** (dawne M1+M2+M3, decyzja użytkownika 2026-12-05) | połączenie, logowanie (LOGIN → token), wiadomości i odpowiedzi z cytatem w obie strony, kolory nicków, odznaki znakami, historia z REST, **emotki 1-wierszowe (statyczna klatka)**, **miniatury załączników i karty linków (≤ 6 wierszy) z dużym podglądem i otwieraniem w przeglądarce**, jeden kanał | godzina czatu na `#pancernik` bez przeglądarki, przewijanie bez śmieci, RAM < 50 MB — [projekt](superpowers/specs/2026-12-05-poorterm-v1-design.md) |
| **M4 — Animacje i filmy** | animowane emotki i GIF-y, odtwarzacz filmów (MPC-HC + `yt-dlp`) | klawisz na wiadomości z linkiem YouTube otwiera film (na Windowsie, macOS i Linuksie) |
| **M5 — Funkcje kanału** (+ wiele kanałów) | ankiety (z głosowaniem), przypięte wiadomości, status, czyszczenie czatu, blokady | ankieta z przeglądarki jest widoczna i można zagłosować |

## Zależności
- v1 wymaga researchu 01–06, 08, 09 oraz ADR-0002, 0003, 0005, 0006 (wszystkie spełnione).
- M4 wymaga researchu 05 oraz ADR-0004 i ADR-0008 (*Accepted*, 2026-12-11); wieloplatformowość: ADR-0007 (*Accepted*); polityka cache i limitów: ADR-0009 (*Proposed*).
- M5 wymaga researchu 07.

## Stan M4 (2026-12-11)
- **Zrobione:** odtwarzanie animacji GIF, APNG i animowanego WebP w emotkach, miniaturach i podglądzie ([ADR-0008](adr/0008-animations.md), *Accepted*); otwieranie linków i filmów jednym klawiszem (`o`, `p`, `config.player`; [ADR-0004](adr/0004-video-and-stream-handling.md)); wieloplatformowy `opener` ([ADR-0007](adr/0007-cross-platform-macos-linux.md)).
- **Poprawki z code review PR #1 wdrożone:** limity animacji i obrazków, timeouty sieci, backoff błędów, higiena sekretów, multiline po uzgodnieniu capa ([ADR-0005](adr/0005-credentials-storage.md), [ADR-0009](adr/0009-cache-and-resource-limits.md), [znane problemy](known-issues.md)). Kod `cfg(unix)` zbudowano i przetestowano na Linuksie (WSL Ubuntu-24.04).
- **Nie zrobione:** zweryfikowanie animacji w Ghostty, Kitty, WezTerm, foot i tmux oraz ponowne sprawdzenie poprawek na żywo w macOS/iTerm2; potwierdzenie, że MPC-HC + `yt-dlp` odtwarza YouTube (ADR-0004).
