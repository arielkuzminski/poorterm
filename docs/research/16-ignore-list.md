# Research 16: Lista ignorowanych (blokady użytkowników)

- **Status:** zakończony
- **Etap:** M5 (funkcje kanału dla zwykłego użytkownika)
- **Powiązany ADR:** [ADR-0017](../adr/0017-ignore-list.md)

## Cel
Ustalić, jak klient WWW Poorchata obsługuje listę ignorowanych osób („Lista zablokowanych” w ustawieniach), i dlaczego poorterm mimo to pokazuje wiadomości osoby z tej listy (zgłoszenie użytkownika z 2026-12-21).

## Fakty potwierdzone

### Ramki serwera (podsłuch tylko do odczytu, 2026-12-21)
`scripts/auth_token.py irc` (token z `~/.local/state/poorterm/token`, tylko `JOIN #pancernik3` i `QUIT`, log `cache/authirc-20261221-104302.log`, poza repo). Zaraz po `AUTHORIZATION`, przed `JOIN`:

```
:<nick>!<nick>@<nick>.poorchat.net SETTINGS :{"allow_private_messages": 0, "color": …, "custom_highlight": …, "font_size": "xs", "show_time": 1, "sounds": 1}
:<nick>!<nick>@<nick>.poorchat.net BLOCKS :[{"name": "BloodDeath", "expires_at": 1798111274}]
```

- `BLOCKS` niesie **JSON**: tablicę obiektów `{name, expires_at}`. `expires_at` to sekundy uniksowe (`1798111274` = 2026-12-24 ok. 10:41, zgodnie z „wygasa za 3 dni” w ustawieniach WWW) albo `null` dla blokady bez końca.
- `SETTINGS` tego konta nie zawiera `hide_blocked_lines` ani `blocked_words` — obowiązują wartości domyślne klienta WWW (niżej).

### Przyczyna błędu w poorterm
- `src/poorchat/decoder.rs` dzielił parametr `BLOCKS` po przecinkach jak listę nicków. Z powyższej ramki powstawały „nicki” `[{"name": "BloodDeath"` i ` "expires_at": 1798111274}]`, więc filtr w `Channel::on_message` nigdy nie trafiał.
- Nawet z poprawnym parserem filtr działał tylko na wiadomości IRC na żywo. **Historia z REST** (`merge_history`, `prepend_older`) i **widok parzących** nie były filtrowane, a sygnał dźwiękowy (`sound::is_pip_event`) liczył się przed filtrem — wzmianka od ignorowanego dawałaby pip.
- `BLOCK` i `UNBLOCK` (zmiana listy w trakcie sesji) nie były obsługiwane, a wygaśnięcie blokady nie było znane.

### Klient WWW (`app.117e169b.js`, pobrany 2026-12-21, analiza bundla)
- **Stan:** `blocks` (lista nicków) i `blockExpires` (`nick → expires_at`). Getter `isBlocked(nick)`: nick jest na liście **i** (`expires_at` brak **albo** `expires_at * 1000 > Date.now() + serverTimeOffsetMs`). Wygaśnięcie liczy więc klient — serwer nie wysyła nic, gdy blokada mija.
- **Ramki:** `IRC_BLOCKS` → `SET_BLOCKS(JSON.parse(params[0]))`; `IRC_BLOCK` → `ADD_BLOCK(params[0])` i `SET_BLOCK_EXPIRY(params[1] ? parseInt(params[1]) : null)`; `IRC_UNBLOCK` → `REMOVE_BLOCK(params[0])`.
- **Wysyłanie:** menu użytkownika — `BLOCK <nick> [sekundy]` z czasami *1 godzina* (3600), *1 dzień* (86400), *7 dni* (604800), *30 dni* (2592000) i *Na zawsze* (bez parametru); ustawienia „Lista zablokowanych” — `BLOCK <nick>` i `UNBLOCK <nick>`. Lista zmienia się w kliencie od razu (optymistycznie), bez czekania na odpowiedź.
- **Wiadomości na żywo** (`addEvent`): wiadomość (`message`/`action`) od ignorowanego przy `hide_blocked_lines` jest **odrzucana**; bez tej opcji dostaje `is_cleared` (zwinięta „wiadomość usunięta”, do odsłonięcia kliknięciem). Cytat odpowiedzi, którego autor jest ignorowany, jest usuwany (`reply = null`) — sama odpowiedź innej osoby zostaje.
- **Historia REST** (`Ws`): ta sama reguła — `null` przy `hide_blocked_lines`, inaczej `is_cleared`.
- **Wzmianki i dźwięk:** sprawdzane dopiero po odrzuceniu wiadomości ignorowanego, więc nie dzwonią.
- **Głosy:** głosy ignorowanych nie liczą się do sumy i nie uruchamiają animacji.
- **Podpowiedzi nicków** (`@` i `Tab`): ignorowani są pomijani.
- **Domyślne ustawienia:** `hide_blocked_lines: 1`, `blocked_words: ""`. Nicki są porównywane dokładnie (`indexOf`); serwer ma `CASEMAPPING=strict-rfc1459`, więc nicki nie powtarzają się w innej wielkości liter.
- **`blocked_words`** (ukrywanie po słowach) używa tej samej ścieżki co blokada osoby. Konto użytkownika go nie ustawia.

### Test na żywo (2026-12-21, Windows Terminal, `#pancernik3`)
- Użytkownik w przeglądarce zignorował inną osobę na 1 godzinę, a w działającym poorterm (to samo konto) jej wiadomości zniknęły od razu, bez odświeżania. Serwer rozsyła więc `BLOCK` do **innych połączeń** tego samego konta, a poorterm go obsługuje.
- `/ignore nick 1h` i `/unignore nick` wysłane z poorterm działają (test użytkownika). Lista w pasku stanu była ucinana przy kilku osobach — zastąpiona oknem (ADR-0017).

## Pytania otwarte
- Czy ramka `BLOCK` niesie `expires_at` (blokada na 1 godzinę powinna sama wygasnąć bez restartu)? Czy serwer odsyła `BLOCK`/`UNBLOCK` także na połączenie, które je wysłało? Format znamy tylko z kodu klienta WWW.
- Wariant `hide_blocked_lines: 0` (zwinięte „wiadomość usunięta”) i `blocked_words` — nie wdrażamy teraz (ADR-0017).

## Metoda badania
1. Analiza kodu poorterm: `decoder.rs` (`BLOCKS`), `channel.rs` (`blocked`, `on_message`), `run.rs` (historia, starsza historia, pip), `app.rs` (parzące, podpowiedzi).
2. Pobranie publicznego bundla `poorchat.net/js/app.117e169b.js` i wycięcie fragmentów wokół `BLOCKS`, `BLOCK`, `UNBLOCK`, `isBlocked`, `hide_blocked_lines`, `is_cleared`.
3. Podsłuch tylko do odczytu na koncie użytkownika (bez wysyłania wiadomości) i zrzut ekranu ustawień WWW od użytkownika („BloodDeath — wygasa za 3 dni”).

## Kryterium zakończenia
Znany format `BLOCKS`/`BLOCK`/`UNBLOCK` z ramki na żywo lub z kodu klienta WWW, przyczyna błędu w poorterm i lista miejsc, w których klient WWW ukrywa ignorowanych. **Spełnione.**

## Wpływ na ADR
Podstawa dla [ADR-0017: Lista ignorowanych](../adr/0017-ignore-list.md).
