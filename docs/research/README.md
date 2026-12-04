# Research

Jedna notatka na funkcję. Każda ma ten sam układ: **Cel → Fakty potwierdzone → Pytania otwarte →
Metoda badania → Kryterium zakończenia → Wyniki → Wpływ na ADR**.

Statusy: `szkielet` → `w toku` → `zakończony`.

| # | Notatka | Status | Etap | ADR |
|---|---|---|---|---|
| 01 | [Protokół i znaczniki](01-protocol-and-tags.md) | szkielet | M1 | 0002 |
| 02 | [Odpowiedzi](02-replies.md) | szkielet | M1 | — |
| 03 | [Emotki](03-emotes.md) | szkielet | M3 | 0006 |
| 04 | [Obrazki i załączniki](04-images-and-attachments.md) | szkielet | M2 | 0003 |
| 05 | [Filmy i osadzenia](05-video-and-embeds.md) | szkielet | M4 | 0004 |
| 06 | [Odznaki, kolory, subskrypcje](06-badges-colors-subscriptions.md) | szkielet | M1 | — |
| 07 | [Ankiety, przypięte, status, moderacja](07-polls-pins-status-moderation.md) | szkielet | M5 | — |
| 08 | [Grafika w terminalu](08-terminal-graphics.md) | szkielet | M2 | 0002, 0003 |
| 09 | [Logowanie i sesja](09-auth-and-session.md) | szkielet | M1 | 0005 |

## Wspólne narzędzia badawcze (do przygotowania na starcie M0)
- **Podsłuch IRC:** `openssl s_client -connect irc.poorchat.net:6697` z `CAP REQ` na wszystkie
  rozszerzenia, zapis surowych linii do `cache/capture-*.log` (poza repo). Tylko odczyt, bez pisania na kanał.
- **Klient WWW:** DevTools Chrome (zakładki Network, WS, Sources) na `poorchat.net/channels/pancernik`.
  Pozwala sprawdzić, jakie linie IRC wysyła przeglądarka i skąd bierze zasoby.
- **Zasady:** żadnych danych logowania w notatkach, a fragmenty ruchu przed wklejeniem trzeba
  zanonimizować (bez `user_id` innych osób, gdy nie są potrzebne).
