# ADR-0013: Plusy i minusy na wiadomościach

- **Status:** Accepted (2026-12-16)
- **Data:** 2026-12-12
- **Powiązany research:** [07 — ankiety, przypięte, status, moderacja](../research/07-polls-pins-status-moderation.md) (sekcja „Ocena wiadomości” i „Test wysyłania”), [01 — protokół i znaczniki](../research/01-protocol-and-tags.md) (wiersz `poorchat.net/vote`), [05 — osadzenia i pole `votes` w historii](../research/05-video-and-embeds.md)

## Kontekst
1. Klient WWW pozwala oceniać wiadomości (+1 / −1) i pokazuje wynik. Terminal dziś tego nie robi: nie ma klawisza do oceny i nie pokazuje, czy wiadomość ma plusy albo minusy. Zgłoszenie użytkownika z testów na Windowsie (`docs/known-issues.md`).
2. Protokół (research 07): wysyłanie to `PRIVMSG #k :.votemessage <1|0|-1> <msgid>`. Odbiór to `VOTEMESSAGE #k <msgid>` ze znacznikiem `poorchat.net/vote={"user_id", "user_name", "vote"}`, czyli jeden głos naraz. Historia z REST zawiera `votes[{user, vote, created_at}]`.
3. Serwer odmawia oceny własnych wiadomości **bez komunikatu** (test z 2026-12-05). Odmowy przychodzą bez odpowiedzi, więc UI nie może czekać na potwierdzenie.
4. Nieznane (research 07 tego nie rozstrzyga): co znaczy głos `0` (cofnięcie?), czy można zmienić już oddany głos (przy ankiecie zmiana została po cichu odrzucona), czy oceniać mogą wszyscy, czy tryb kanału `K` (karma) to zmienia, i jak wygląda zapis wyniku w historii dla wiadomości bez głosów.
5. Reguła projektu: funkcję wdrażamy dopiero po ADR w statusie *Accepted*. Research 07 ma status „zakończony”, ale jego część o ocenach jest oparta na jednym teście negatywnym i analizie klienta WWW.

## Rozważane opcje

### A. Klawisz oceny
1. **`+` i `-` w trybie wyboru wiadomości** (ten sam tryb, co `r`, `v`, `Enter`). Plusy: nie koliduje z pisaniem, bo działa tylko po wejściu w tryb wyboru; `+`/`-` są wolne w tym trybie. Minusy: wymaga wejścia w tryb wyboru. **Preferowana.**
2. **Skróty z `Ctrl`** (np. `Ctrl+↑`/`Ctrl+↓`). Plusy: działają w polu wpisywania. Minusy: `Ctrl+↑` przejmuje Mission Control na macOS, a terminal może je przechwycić.

### B. Pokazywanie wyniku
1. **Wynik netto przy nicku**, np. `+3` albo `−1`, tylko gdy wynik nie jest zerem. Plusy: zwięzłe, jedna kolumna. Minusy: nie widać, ile było plusów, a ile minusów. **Preferowana.**
2. **Dwie liczby** `▲3 ▼1`. Plusy: pełna informacja. Minusy: więcej miejsca w wąskim oknie terminala; symbole `▲`/`▼` muszą się wyświetlać we wszystkich terminalach (research 08).

### C. Źródło stanu i własny głos
1. **Stan per użytkownik** (mapa `user_id → głos`), zasilany historią REST `votes[]` i zdarzeniami `VOTEMESSAGE`. Nowy głos tego samego użytkownika zastępuje stary. Wynik = suma. Plusy: poprawny wynik także po ponownym otwarciu kanału. Minusy: zależy od tego, czy ponowny głos zastępuje (do sprawdzenia w teście na żywo, pkt 2).
2. **Tylko licznik z `VOTEMESSAGE`**, bez historii. Plusy: prosto. Minusy: po starcie wyniki są błędne.

## Kryteria decyzji
- Ocena działa na cudzych wiadomościach i nie daje fałszywego potwierdzenia na własnych.
- Wynik zgadza się z klientem WWW po odświeżeniu kanału (test na żywo, ten sam kanał, to samo konto).
- Brak nowych zależności; brak zmian w layoutach poza jednym znacznikiem przy wiadomości.
- Odmowa serwera (brak odpowiedzi) nie zostawia zaznaczonego głosu dłużej niż kilka sekund.

## Decyzja (zaakceptowana 2026-12-16)
Wariant **A.1 + B.1 + C.1**:
- `+` i `-` w trybie wyboru wiadomości wysyłają `.votemessage 1` / `-1`. Ponowne naciśnięcie tego samego klawisza cofa głos (wysyła `0`).
- Bilans netto przy nicku, tylko gdy różny od zera.
- Stan głosów per nick, zasilany zdarzeniami `VOTEMESSAGE` i historią REST `votes[]`. Własną ocenę pokazujemy od razu (optymistycznie); bez echa serwera w 10 s (`ECHO_TIMEOUT`) stan się cofa i pojawia się komunikat „serwer nie przyjął oceny”.
- Nie oceniamy własnych wiadomości (lokalna blokada, bez wysyłania).

Test na żywo wykonany 2026-12-16 (sekcja poniżej) potwierdził odpowiedzi serwera na wszystkie trzy wartości.

## Test na żywo (przed *Accepted*)
Wymaga **wyraźnej zgody użytkownika**, bo to działanie na jego koncie (`CLAUDE.md`: research na koncie tylko do odczytu; bez zgody nic nie wysyłamy):
1. Jeden głos `+1` na cudzej wiadomości na `#pancernik3` → czy przychodzi `VOTEMESSAGE` z tym samym `msgid`.
2. Zmiana na `-1` na tej samej wiadomości → czy przychodzi nowy `VOTEMESSAGE` i czy REST pokazuje jeden głos, czy dwa.
3. `0` na tej samej wiadomości → czy głos znika (`votes` bez naszego wpisu).
4. Porównanie z klientem WWW po odświeżeniu.

### Wynik (2026-12-16, konto Wotan91, `#pancernik3`)
Cel: wiadomość użytkownika FxK z historii REST (`msgid` = UUID z REST). Skrypt testowy wysłał `.votemessage` kolejno `1`, `-1`, `0`.

| Krok | Odpowiedź serwera (`VOTEMESSAGE`) | Uwagi |
|---|---|---|
| 1. `1` | `{"user_id": 81730, "user_name": "Wotan91", "vote": 1}` | przychodzi, ten sam `msgid` |
| 2. `-1` | `{"user_id": 81730, "user_name": "Wotan91", "vote": -1}` | przychodzi jako nowy `VOTEMESSAGE` |
| 3. `0` | `{"user_id": 81730, "user_name": "Wotan91", "vote": 0}` | przychodzi |

- Odmowy bez odpowiedzi nie było w żadnym z trzech kroków.
- Stan końcowy w REST (`GET /api/channels/36/messages`): `votes: []`, czyli po `0` nie ma naszego głosu.
- **Nie sprawdzono:** czy po `-1` REST pokazuje jeden głos (zmiana zastąpiła `+1`), czy dwa. Test z pośrednim odczytem REST po kroku 1 i 2 nie był wykonany.
- **Nie sprawdzono:** porównania z klientem WWW (punkt 4).
- Każdy krok wysłał realny głos widoczny dla innych na kanale.

## Konsekwencje
- Ułatwia: ocenianie wiadomości z terminala, zgodność z WWW.
- Utrudnia: stan per użytkownik trzeba trzymać w pamięci dla każdej wiadomości w buforze (limit pamięci, ADR-0009); odmowy serwera wymagają timeoutu UI.
- Trzeba: rozszerzyć parser o znacznik `poorchat.net/vote` i zdarzenie `VOTEMESSAGE`, pole `votes` w historii REST, obsługę klawiszy w trybie wyboru i pozycję wyniku w `layout`. Po akceptacji dopisać do `docs/tutorial.md` i tabeli klawiszy w `README.md`.

## Zakres: widok parzących (`/hot`)
- **Data:** 2026-12-16. **Powód:** `+`/`-` nie działały w widoku parzących, bo `hot_key` ich nie obsługiwał (zgłoszenie użytkownika). Widok parzących nie ma trybu wyboru, więc klawisze działają tam bezpośrednio, na zaznaczonej wiadomości.
- Obowiązuje ta sama semantyka: `+` i `=` wysyłają `1`, `-` wysyła `-1`, ponowne naciśnięcie cofa głos (`0`).
- Bilans w widoku parzących (`HotView::timeline`) koryguje się od razu o zmianę własnego głosu. Echo serwera aktualizuje tylko oś czasu kanału, więc przy kolejnym wejściu do `/hot` bilans pochodzi z REST.
