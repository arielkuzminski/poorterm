# Research

Jedna notatka na funkcję. Każda ma ten sam układ: **Cel → Fakty potwierdzone → Pytania otwarte →
Metoda badania → Kryterium zakończenia → Wyniki → Wpływ na ADR**.

Statusy: `szkielet` → `w toku` → `zakończony`.

| # | Notatka | Status | Etap | ADR |
|---|---|---|---|---|
| 01 | [Protokół i znaczniki](01-protocol-and-tags.md) | zakończony | M1 | 0002 |
| 02 | [Odpowiedzi](02-replies.md) | zakończony | M1 | — |
| 03 | [Emotki](03-emotes.md) | zakończony | M3 | 0006, 0008 |
| 04 | [Obrazki i załączniki](04-images-and-attachments.md) | zakończony | M2 | 0003 |
| 05 | [Filmy i osadzenia](05-video-and-embeds.md) | zakończony | M4 | 0004 |
| 06 | [Odznaki, kolory, subskrypcje](06-badges-colors-subscriptions.md) | zakończony | M1 | — |
| 07 | [Ankiety, przypięte, status, moderacja](07-polls-pins-status-moderation.md) | zakończony | M5 | — |
| 08 | [Grafika w terminalu](08-terminal-graphics.md) | zakończony | M2 | 0002, 0003, 0007 |
| 09 | [Logowanie i sesja](09-auth-and-session.md) | zakończony | M1 | 0005 |
| 10 | [Wzmianki, odpowiedzi do mnie i dźwięk](10-mentions-and-sound.md) | w toku | M1 | 0010 (Accepted) |
| 11 | [Lista kanałów i podpowiedzi nicków](11-channel-list-and-completion.md) | zakończony | M1 | 0011 (Accepted) |
| 12 | [Parzące wiadomości (24h)](12-hot-messages.md) | zakończony | M5 | 0012 (Accepted) |
| 13 | [Grafika i emotki w Konsole (Fedora)](13-konsole-graphics.md) | zakończony | M2 | 0003, 0014 (Accepted) |
| 14 | [Klikalne wielowierszowe linki (OSC 8)](14-osc8-hyperlinks.md) | zakończony | M4 | 0015 (Accepted) |
| 15 | [Wskaźnik pozycji i powrót na najnowsze (`←←`)](15-scroll-position-and-jump-to-latest.md) | zakończony | M1 | 0016 (Accepted) |
| 16 | [Lista ignorowanych](16-ignore-list.md) | zakończony | M5 | 0017 (Accepted) |
| 17 | [Małe emotki w terminalu Orca](17-orca-terminal-images.md) | zakończony | M2 | 0018 (Accepted) |

## Wspólne narzędzia badawcze
| Narzędzie | Do czego | Uruchomienie |
|---|---|---|
| `scripts/irc_capture.py` | podsłuch IRC z wszystkimi CAP, log do `cache/capture-*.log` (poza repo) | `python3 scripts/irc_capture.py --duration 3600` (wymaga `POORTERM_USER`, `POORTERM_PASSWORD`) |
| `scripts/irctags.py` | parser linii, escapowanie znaczników, dekodowanie `replymessage` | moduł, testy: `python3 -m unittest discover -s scripts` |
| `scripts/term_probe.sh` | DA1, rozmiar komórki, Sixel w linii i przy przewijaniu | w Windows Terminal; `PROBE_AUTO=1 PROBE_ONLY=<n>` bez pytań |
| `scripts/wt_snapshot.sh` | nowe okno WT + polecenie + zrzut okna do `cache/screens/<nazwa>.png` | `scripts/wt_snapshot.sh probe 5 env PROBE_AUTO=1 scripts/term_probe.sh` |
| `scripts/irc_send_test.py` | testowe wysyłanie **tylko na `#pancernik3`** (blokada w kodzie), błędne logowanie, sprzątanie własnych wiadomości | `python3 scripts/irc_send_test.py scenario\|bad-login\|cleanup <log>` |
| `scripts/auth_token.py` | token REST (`~/.local/state/poorterm/token`, 600), sprawdzenie REST i `AUTHORIZATION` w IRC | `python3 scripts/auth_token.py login\|check\|irc [--bad]` |
| `scripts/fetch_emotes.py` | pobieranie emotek do `assets/emotes/` + `manifest.json` | `python3 scripts/fetch_emotes.py inbox/emotes.txt` |
| REA (`rea-agents`, npm) | statyczna analiza bundla klienta WWW; w praktyce dał tylko listę endpointów, resztę grep | `nvm use 26` — tylko polecenia analizy, **bez `rea setup`** |
| Craft Anything (`craft-anything-cli`) | `js-sources-restore`: rozbicie bundla na moduły i formatowanie do `cache/craft-restore/` | budowany z `cache/ext/craft-anything`, **bez `setup`** |
| DevTools Chrome | ramki WebSocket i zasoby klienta WWW `poorchat.net/channels/pancernik` | ręcznie, przez użytkownika |

**Zasady:**
- Podsłuch jest tylko do odczytu, co wymusza kod (`ensure_allowed`). Hasło w logu jest zastępowane `***`.
- Żadnych danych logowania w notatkach. Fragmenty ruchu przed wklejeniem trzeba zanonimizować
  (bez `user_id` innych osób, gdy nie są potrzebne).
