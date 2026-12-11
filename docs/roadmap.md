# Mapa drogowa

| Etap | Zakres | Gotowe, gdy |
|---|---|---|
| **M0 — Research** ✅ (2026-12-05) | wszystkie notatki w `research/`, ADR-y 0002–0006 rozstrzygnięte | każda notatka ma status „zakończony”, ADR-y *Accepted* |
| **v1 — Czat z obrazkami i emotkami** (dawne M1+M2+M3, decyzja użytkownika 2026-12-05) | połączenie, logowanie (LOGIN → token), wiadomości i odpowiedzi z cytatem w obie strony, kolory nicków, odznaki znakami, historia z REST, **emotki 1-wierszowe (statyczna klatka)**, **miniatury załączników i karty linków (≤ 6 wierszy) z dużym podglądem i otwieraniem w przeglądarce**, jeden kanał | godzina czatu na `#pancernik` bez przeglądarki, przewijanie bez śmieci, RAM < 50 MB — [projekt](superpowers/specs/2026-12-05-poorterm-v1-design.md) |
| **M4 — Animacje i filmy** | animowane emotki i GIF-y, odtwarzacz filmów (MPC-HC + `yt-dlp`) | klawisz na wiadomości z linkiem YouTube otwiera film na Windowsie |
| **M5 — Funkcje kanału** (+ wiele kanałów) | ankiety (z głosowaniem), przypięte wiadomości, status, czyszczenie czatu, blokady | ankieta z przeglądarki jest widoczna i można zagłosować |

## Zależności
- v1 wymaga researchu 01–06, 08, 09 oraz ADR-0002, 0003, 0005, 0006 (wszystkie spełnione).
- M4 wymaga researchu 05 oraz ADR-0004 i ADR-0008 (proponowany; wieloplatformowość w ADR-0007).
- M5 wymaga researchu 07.
