# 01 — Protokół i znaczniki

**Status:** zakończony (2026-12-05, z pytaniami otwartymi niżej)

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

### Tabela CAP → znaczniki/komendy → przykład (podsłuch 2026-12-05)
Źródło: 5 logów `cache/capture-20261205-*.log` (18:37–20:03 UTC; `#pancernik`, `#pancernik3`, `#biedaczattv`), 1074 linie przychodzące,
plus `cache/sendtest-20261205-210054.log` (wysyłanie z etykietami). Liczby = wystąpienia w liniach przychodzących. Przykłady zanonimizowane
(`nickN`, `<uid>`, treść skrócona `…`); w surowych liniach spacje w wartościach znaczników to `\s`.

| CAP | Znacznik / komenda | Liczba → komendy | Przykład |
|---|---|---|---|
| `message-tags` + `msgid` | `msgid` | 424 → `PRIVMSG` 406, `EMBED` 15, `BATCH +` 3 | `@…;msgid=11392997-f0db-11f1-8de3-e3bdb1d95089;… :nick3!… PRIVMSG #pancernik :…` |
| `message-tags` (bez osobnego CAP) | `reply`, `replymessage` | 122 + 122 → `PRIVMSG` | `@…;reply=f0e77e2d-…;replymessage={"id":\s"f0e77e2d-…",\s"user_id":\s<uid>,\s"user_name":\s"nick1",…} :nick2!… PRIVMSG #pancernik :…` (research 02) |
| `server-time` | `time` | 5 → **tylko `001`** | `@time=2026-12-05T18:37:10.186Z :beagle.poorchat.net 001 Guest :Welcome to the Poorchat` |
| `batch` + `multiline` | `BATCH`, `batch`, `multiline-concat` | `BATCH` 6 (3×`+`, 3×`-`); `batch` 7, `multiline-concat` 3 → `PRIVMSG` | `@<uid,color,msgid,subscription> :nick5!… BATCH +iipiJv3ls multiline #pancernik3` → `@multiline-concat;batch=iipiJv3ls :nick5!… PRIVMSG #pancernik3 :…` → `:beagle.poorchat.net BATCH -iipiJv3ls` |
| `echo-message` | echo własnych linii | każda własna `PRIVMSG` (też `LOGIN`, 5×) | `@msgid=… :Guest!Guest@Guest.poorchat.net PRIVMSG Poorchat :LOGIN <nick> ***` |
| `labeled-response` | `label` | tylko w teście wysyłania: echo niesie `label` | `@…;msgid=9a3c1759-…;label=u3gb8jzf :nick5!… PRIVMSG #pancernik3 :poorterm test 1…` |
| `multi-prefix` | wiele prefiksów w `353` | 21 linii `353` | `:beagle.poorchat.net 353 <ja> = #pancernik :+nick1 %nick2 @+nick3 %+nick4 …` |
| `cap-notify` | `CAP NEW`/`DEL` | 0 | — (nie wystąpiło) |
| `poorchat.net/user-id` | `poorchat.net/user-id` | 685 → `PRIVMSG` 401, `JOIN` 154, `PART` 122, `NICK` 5, `BATCH +` 3 | `@poorchat.net/user-id=<uid>;poorchat.net/user-created-at=<unix>;poorchat.net/channel-id=24 :nick5!… JOIN #pancernik` |
| `poorchat.net/user-id` | `poorchat.net/user-created-at` (unix) | 391 → `JOIN` 154, `PART` 122, `PRIVMSG` 110, `NICK` 5 | jak wyżej; na `PRIVMSG` **tylko gdy nadawca jest na tym samym węźle serwera** co odbiorca (60/60 „ten sam węzeł”, 0/30 „inny węzeł”; węzeł z prefiksu `MODE +v` po wejściu) — nie polegać |
| `poorchat.net/channel-id` | `poorchat.net/channel-id` | 276 → `JOIN` 154, `PART` 122 | `… ;poorchat.net/channel-id=24 :nick6!… PART #pancernik :Connection reset` |
| `poorchat.net/color` | `poorchat.net/color` | 404 → `PRIVMSG` 401, `BATCH +` 3 | `@poorchat.net/user-id=<uid>;poorchat.net/color=#A813FF;msgid=… :nick2!… PRIVMSG #pancernik :dobsz mówi` |
| `poorchat.net/subscription` | `poorchat.net/subscription` | 346 → `PRIVMSG` 343, `BATCH +` 3 | `…;poorchat.net/subscription={"months":\s43,\s"badge":\s12} :nick3!… PRIVMSG #pancernik :…` |
| `poorchat.net/subscription` | `SUBSCRIPTION` | 5 → zawsze tuż po własnym `JOIN` | `:nick5!… SUBSCRIPTION #pancernik :{"id": …, "channel_id": 24, "user_id": <uid>, "months": 8, "begins_at": …, "settings": {"badge": null, "color": null}}` |
| `poorchat.net/subscriptiongifter` | `poorchat.net/subscriptiongifter` | 139 → `PRIVMSG` (zawsze razem z `subscription`) | `…;poorchat.net/subscriptiongifter={"months":\s62,\s"badge":\snull,\s"week_position":\snull} :nick2!… PRIVMSG #pancernik :…` |
| `poorchat.net/vote` | `VOTEMESSAGE` + `poorchat.net/vote` | 74 (`vote`: 1 ×69, −1 ×4, 0 ×1) | `@poorchat.net/vote={"user_id":\s<uid>,\s"user_name":\s"nick8",\s"vote":\s1} :beagle.poorchat.net VOTEMESSAGE #pancernik 34f40dd2-…` |
| `poorchat.net/clear` | `CLEARMESSAGE` | 18 (`CLEAR #k <nick>`: 0) | `:beagle.poorchat.net CLEARMESSAGE #pancernik d6761ef2-f0db-11f1-aea7-a34dd02e3d5c` |
| `poorchat.net/embed` | `EMBED` (+ `msgid` wiadomości z linkiem) | 15 | `@msgid=ef22549e-… :beagle.poorchat.net EMBED #pancernik :{"iframe": [{"height": 720, "url": "https://schedule.pancernik.info/embed/", "width": 1280}], "type": "iframe", "url": …}` (research 05) |
| `poorchat.net/attachment` | `poorchat.net/attachment` | 27 → `PRIVMSG` (`image` 22, `file` 3, `video` 1); komenda `ATTACHMENT`: 0 | `@poorchat.net/attachment=[{"id":\s"…",\s"image":\s[{…}],\s"name":\s"image.png",\s"size":\s435072,\s"type":\s"image",\s"url":\s"https://cdn.poorchat.net/attachments/24/…"}];… PRIVMSG #pancernik :` (research 04) |
| `poorchat.net/poll` | `poorchat.net/poll`, `POLLSTATE` | znacznik 3 → `PRIVMSG`; `POLLSTATE` 2 | `@poorchat.net/poll={"closes_at":\s…,\s"options":\s[…],\s"question":\s"…",\s"results_visibility":\s"voters_only",\s"total_votes":\s0};… PRIVMSG #pancernik3 :ankieta` (research 07) |
| `poorchat.net/pin` | `PINMESSAGE` | 0 | — (nie wystąpiło; format z kodu klienta wyżej) |
| `poorchat.net/status` | `poorchat.net/status` | 0 | — (rangi z `353` i `MODE`) |
| `poorchat.net/i18n` | `NOTICE` z `poorchat.net/i18n` | 0 (5× `NOTICE` to tylko `LOGIN :You have been correctly logged in`) | — |
| `poorchat.net/blocks` | `BLOCKS` | 0 | — |
| `poorchat.net/settings` | `SETTINGS` | 0 | — |
| `poorchat.net/shadowban` | ? | 0 (klient WWW tego CAP nie żąda) | — |

Wnioski z tabeli:
- **`msgid` to UUID w wersji 1** — zawiera czas serwera (zgodność z czasem odbioru ±0,15 s). Ponieważ `time` przychodzi tylko na `001`,
  czas wiadomości bierzemy z `msgid`, a w ostateczności z zegara lokalnego.
- Linie wewnątrz `BATCH multiline` nie mają `msgid`, `user-id` ani `color` — wszystko jest na linii `BATCH +`.
- Brak w podsłuchu (CAP przyjęte, ruchu nie było): `status`, `i18n`, `pin`, `blocks`, `settings`, `shadowban`, `cap-notify` oraz komendy `CLEAR`, `ATTACHMENT`, `EMOTICON`, `SLOW`, `BAN`.
  Ich format znamy tylko z kodu klienta. Trwający dwugodzinny podsłuch (`capture-20261205-2059.log`) może jeszcze złapać `i18n` (prezenty).

### Pytania otwarte po M0
Nie blokują M1; wracamy do nich w podanym etapie.
- Znaczniki `poorchat.net/status`, `i18n`, `pin`, `shadowban`, `cap-notify` nie wystąpiły w ruchu — format tylko z kodu klienta (M5).
- Komendy `CLEAR`, `ATTACHMENT`, `EMOTICON`, `SLOW`, `BAN` nie wystąpiły — format tylko z kodu klienta (M5).
- `BLOCKS` i `SETTINGS` przychodzą po `AUTHORIZATION` (research 09) — szczegóły pól przy implementacji (M1/M5).

## Wpływ na ADR
ADR-0002 (czy `senpai` obsłuży te znaczniki bez dużych zmian).
