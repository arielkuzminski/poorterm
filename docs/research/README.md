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

## Wspólne narzędzia badawcze
| Narzędzie | Do czego | Uruchomienie |
|---|---|---|
| `scripts/irc_capture.py` | podsłuch IRC z wszystkimi CAP, log do `cache/capture-*.log` (poza repo) | `python3 scripts/irc_capture.py --duration 3600` (wymaga `POORTERM_USER`, `POORTERM_PASSWORD`) |
| `scripts/irctags.py` | parser linii, escapowanie znaczników, dekodowanie `replymessage` | moduł, testy: `python3 -m unittest discover -s scripts` |
| `scripts/term_probe.sh` | DA1, rozmiar komórki, Sixel w linii i przy przewijaniu | tylko bezpośrednio w Windows Terminal |
| `scripts/fetch_emotes.py` | pobieranie emotek do `assets/emotes/` + `manifest.json` | `python3 scripts/fetch_emotes.py inbox/emotes.txt` |
| DevTools Chrome | ramki WebSocket i zasoby klienta WWW `poorchat.net/channels/pancernik` | ręcznie, przez użytkownika |

**Zasady:**
- Podsłuch jest tylko do odczytu, co wymusza kod (`ensure_allowed`). Hasło w logu jest zastępowane `***`.
- Żadnych danych logowania w notatkach. Fragmenty ruchu przed wklejeniem trzeba zanonimizować
  (bez `user_id` innych osób, gdy nie są potrzebne).
