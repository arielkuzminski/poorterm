# 01 — Protokół i znaczniki

**Status:** w toku

## Cel
Pełna mapa tego, co serwer Poorchat wysyła i przyjmuje: CAP, znaczniki wiadomości, typy
komunikatów. To podstawa warstwy rozszerzeń.

## Fakty potwierdzone (2026-12-04)
- Serwer `irc.poorchat.net:6697` (TLS, certyfikat Let's Encrypt), oprogramowanie `PoorIRCd 1.0.0`,
  serwery `akita`, `beagle`, `dachshund`.poorchat.net (rozdział połączeń).
- `005`: `CASEMAPPING=strict-rfc1459 CHANTYPES=#& CHANMODES=,,slKP,McSreA CHANNELLEN=64
  NETWORK=Poorchat PREFIX=(qohv)~@%+ STATUSMSG=~@%+ USERMODES=,,,ap MODES=20 NICKLEN=32`.
- CAP LS: `batch cap-notify echo-message msgid multi-prefix labeled-response
  multiline=max-bytes=4096,max-lines=24 message-tags server-time` oraz `poorchat.net/status
  poorchat.net/clear poorchat.net/blocks poorchat.net/i18n poorchat.net/settings
  poorchat.net/shadowban poorchat.net/color poorchat.net/embed poorchat.net/subscription
  poorchat.net/subscriptiongifter poorchat.net/user-id poorchat.net/channel-id poorchat.net/vote
  poorchat.net/attachment poorchat.net/pin poorchat.net/poll`.
- Brak `chathistory`, `sasl`, `away-notify`, `account-tag`.
- Przy samym `message-tags` wiadomości mają `msgid`, a odpowiedzi także `reply` i `replymessage`.

## Pytania otwarte
1. Jakie znaczniki pojawiają się po włączeniu **wszystkich** CAP `poorchat.net/*`?
2. Jakie nowe polecenia albo komunikaty (np. `TAGMSG`, `NOTE`, `FAIL`, własne komendy) dochodzą
   z każdym CAP?
3. Których CAP używa klient WWW (podgląd ramek WebSocket)?
4. Jak używane są `batch` i `multiline`? Czy wiadomość wielowierszowa przychodzi jako batch?
5. Jak escapowane są wartości znaczników (`\s`, `\\`, JSON w środku znacznika)?
6. Czy `labeled-response` + `echo-message` dają potwierdzenie wysłania własnej wiadomości?

## Metoda badania
- Podsłuch z `CAP REQ` na każdy CAP osobno, a potem na wszystkie, przez ~1 h szczytu ruchu.
- Zestawienie: CAP → nowe znaczniki/komendy → przykład surowej linii.
- Porównanie z ruchem WebSocket klienta WWW.

## Kryterium zakończenia
Tabela „CAP → znaczniki → komendy → przykład” bez pustych wierszy oraz specyfikacja escapowania.

## Wyniki
Źródła: analiza bundla `app.8c98a135.js` klienta WWW (2026-12-05, `cache/webclient/`, poza repo) oraz podsłuch IRC z 2026-12-05.

### Klient WWW (2026-12-05)
- Łączy się przez **WebSocket `wss://irc.poorchat.net`** z podprotokołem `base64`: każda ramka to base64 linii IRC w UTF-8 zakończonej `\r\n`.
  To alternatywa dla TLS na 6697, z tym samym protokołem IRC.
- Rejestracja: `CAP LS` → `CAP REQ` (wszystkie CAP poza `poorchat.net/shadowban`) → `CAP END` → `USER Poorchat 0 * :Poorchat`. **Bez `NICK`.**
- Po `001`: `AUTHORIZATION <token>`, potem `JOIN #kanał` i `MODE #kanał` (stąd komunikat o braku uprawnień do trybów).
- Każda wysyłana linia ma `@label=<8 znaków base36>`; z `echo-message` + `labeled-response` klient czeka na echo z tym samym `label` (odpowiedź na pytanie 6: tak).
- Wiadomość wielowierszowa: `BATCH +<id> multiline #k` → linie `@batch=<id>[;multiline-concat] PRIVMSG` → `BATCH -<id>`. Limity z `CAP LS` (`max-bytes=4096,max-lines=24`).
- Escapowanie wartości: `\`→`\\`, `;`→`\:`, spacja→`\s`, CR→`\r`, LF→`\n` (pełna specyfikacja IRCv3; parser `scripts/irctags.py` to obsługuje).

### Komendy serwera spoza RFC (z kodu klienta)
| Komenda | Format | Dotyczy |
|---|---|---|
| `SUBSCRIPTION` | `SUBSCRIPTION #k :<json>` | subskrypcja (potwierdzone w podsłuchu: przychodzi po `JOIN`) |
| `EMOTICON` | `EMOTICON #k <akcja> :<json>` | zmiana zestawu emotek na żywo |
| `ATTACHMENT` | `ATTACHMENT #k :<json>` (+ `msgid`) | załącznik dołączony później |
| `EMBED` | `EMBED … <json>` | podgląd linku generowany przez serwer |
| `POLLSTATE` | `POLLSTATE #k <msgid> :<json>` | stan ankiety |
| `VOTEMESSAGE` | + znacznik `poorchat.net/vote` | ocena wiadomości |
| `PINMESSAGE` | `PINMESSAGE #k pin|unpin <msgid> [json]` | przypięcie |
| `CLEARMESSAGE` / `CLEAR` | `CLEARMESSAGE #k <msgid>`, `CLEAR #k <nick>` | usuwanie |
| `BLOCKS` / `BLOCK` / `UNBLOCK` | `BLOCKS :[{name,expires_at}]` | blokady użytkownika |
| `SETTINGS` | `SETTINGS :<json>` (w obie strony) | ustawienia konta na serwerze |
| `SLOW`, `BAN`, `OPEN`/`CLOSE`/`READ` | — | stan kanału, rozmowy prywatne |

### Podsłuch (2026-12-05)
- Serwer przyjął wszystkie 22 żądane CAP (`ACK`).
- **`echo-message` odsyła także `PRIVMSG Poorchat :LOGIN …` z hasłem** — każdy log ruchu przychodzącego musi to ukrywać (naprawione w `irc_capture.py`).
- Po logowaniu serwer zmienia nick linią `@poorchat.net/user-id=…;poorchat.net/user-created-at=<unix> :Guest!… NICK <nick>`.
- Przy `JOIN` przychodzi znacznik `poorchat.net/channel-id` (dla `#pancernik`: **24**).

### Schematy JSON komend
Ustalone z kodu klienta (REA + bezpośredni odczyt, 2026-12-05) i częściowo sprawdzone w podsłuchu:
`EMBED`, `ATTACHMENT` — research 04; `SUBSCRIPTION` — 06; `BAN`, `SLOW`, `CLEARMESSAGE`, `PINMESSAGE`, `POLLSTATE` — 07;
`EMOTICON` — 03; historia przez REST — 09. Schemat `SLOW` nieznany (klient go nie czyta).

### Podsłuch godzinny `#pancernik` (2026-12-05, 819 linii)
- Komendy: `PRIVMSG` 342, `JOIN` 133, `PART` 102, `MODE` 77 (tylko `+v`/`+h` tuż po wejściu), `VOTEMESSAGE` 67, `PING` 59, `EMBED` 14, `CLEARMESSAGE` 7.
- Znaczniki: `user-id`, `msgid`, `color`, `subscription`, `subscriptiongifter`, `reply`+`replymessage` (101), `vote`, `attachment` (24), `channel-id`.
- **`poorchat.net/status` nie przyszedł ani razu** mimo `ACK` — rangi trzeba śledzić z `353` i `MODE`.
- Wejścia i wyjścia nie są ukrywane przez serwer — klient powinien je zwijać.
- Wiadomość wielowierszowa (test na `#pancernik3`): `BATCH +<id> multiline #k` niesie `msgid` i znaczniki nadawcy, linie z `batch=<id>` (+`multiline-concat`), `BATCH -<id>`.

### Do potwierdzenia długim podsłuchem
Pełna tabela „CAP → znaczniki → przykład surowej linii”.

## Wpływ na ADR
ADR-0002 (czy `senpai` obsłuży te znaczniki bez dużych zmian).
