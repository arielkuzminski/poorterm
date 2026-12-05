# Mapa drogowa

| Etap | Zakres | Gotowe, gdy |
|---|---|---|
| **M0 — Research** ✅ (2026-12-05) | wszystkie notatki w `research/`, ADR-y 0002–0006 rozstrzygnięte | każda notatka ma status „zakończony”, ADR-y *Accepted* |
| **M1 — Czat tekstowy** | połączenie, logowanie, wiadomości, odpowiedzi z cytatem (odczyt i wysyłanie), kolory nicków, odznaki tekstowe | godzina czatu bez przełączania na przeglądarkę, odpowiedzi działają w obie strony |
| **M2 — Obrazki** | miniatury załączników i obrazków z linków w Sixel, fallback półblokami | załącznik z `cdn.poorchat.net` wyświetla się w czacie, przewijanie nie zostawia śmieci |
| **M3 — Emotki statyczne** | emotki w linii tekstu, dopełnianie nazw emotek klawiszem `Tab` | wiadomość z kilkoma emotkami wygląda czytelnie, RAM < 50 MB po godzinie |
| **M4 — Animacje i filmy** | pierwsza klatka albo prosta animacja GIF, otwieranie filmów i streamów w zewnętrznym odtwarzaczu | klawisz na wiadomości z linkiem YouTube otwiera film na Windowsie |
| **M5 — Funkcje kanału** | ankiety (z głosowaniem), przypięte wiadomości, status, czyszczenie czatu, blokady | ankieta z przeglądarki jest widoczna i można zagłosować |

## Zależności
- M1 wymaga researchu 01, 02, 06, 09 oraz ADR-0002 i ADR-0005.
- M2 wymaga researchu 04, 08 oraz ADR-0003.
- M3 wymaga researchu 03 i ADR-0006, a także **adresów emotek od użytkownika** ([zadania](user-todo.md)).
- M4 wymaga researchu 05 i ADR-0004.
- M5 wymaga researchu 07.
