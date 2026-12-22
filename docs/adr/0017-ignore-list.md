# ADR-0017: Lista ignorowanych

- **Status:** Accepted (2026-12-21)
- **Data:** 2026-12-21
- **Powiązany research:** [16 — lista ignorowanych](../research/16-ignore-list.md)

## Kontekst
Użytkownik ma na koncie osobę na liście ignorowanych („Lista zablokowanych” w ustawieniach WWW, z wygaśnięciem za 3 dni), a poorterm i tak pokazuje jej wiadomości. Research 16 ustalił, że serwer wysyła `BLOCKS :<json>` (`[{name, expires_at}]`), a poorterm dzielił ten parametr po przecinkach, więc filtr nigdy nie działał. Dodatkowo filtr nie obejmował historii REST, widoku parzących, dźwięku, głosów ani podpowiedzi, a `BLOCK`/`UNBLOCK` i wygaśnięcie blokady nie były obsługiwane.

## Rozważane opcje
1. **Jak klient WWW z domyślnym `hide_blocked_lines: 1`: wiadomości ignorowanych znikają wszędzie.**
   - Ukrywanie na żywo, w historii REST (także starszej) i w parzących; cytaty ignorowanych usuwane z odpowiedzi; brak pipu; głosy ignorowanych poza bilansem; brak ich nicków w `Tab`. Wygaśnięcie liczone lokalnie przy każdym sprawdzeniu.
   - Plusy: zgodne z tym, co użytkownik widzi w przeglądarce przy domyślnych ustawieniach; mała zmiana w modelu (bez nowego stanu wiadomości w układzie).
   - Minusy: brak wariantu `hide_blocked_lines: 0` („wiadomość usunięta” do odsłonięcia).
2. **Pełna zgodność z ustawieniami: także `hide_blocked_lines: 0` i `blocked_words`.**
   - Plusy: wierne odwzorowanie wszystkich ustawień konta.
   - Minusy: nowy stan „zwinięta” w `Message`, układzie i trybie wyboru (odsłanianie); `SETTINGS` trzeba przenosić między kanałami i przy zmianie w trakcie sesji; konto użytkownika tych ustawień nie używa.
3. **Lokalna lista w `config.toml`, niezależna od serwera.**
   - Minusy: rozjazd z listą konta w przeglądarce; serwer i tak ją przysyła.

## Kryteria decyzji
- Po zalogowaniu wiadomości osoby z `BLOCKS` nie pojawiają się ani na żywo, ani w historii (także doczytanej), ani w parzących — niezależnie od tego, czy historia przyszła przed `BLOCKS`.
- Wzmianka lub odpowiedź od ignorowanego nie daje pipu.
- Po `expires_at` nowe wiadomości tej osoby znów są widoczne, bez restartu.
- Ignorowanie można zmienić z poorterm, a zmiana działa od razu i trafia na serwer (ta sama lista co w przeglądarce).

## Decyzja
**Opcja 1**, z komendami do zmiany listy.

- **Dekoder (`src/poorchat/decoder.rs`):** `BLOCKS :<json>` → `ServerEvent::Blocks(Vec<BlockEntry>)` (`BlockEntry { name, expires_at: Option<DateTime<Utc>> }`; `expires_at` z sekund uniksowych, `null`/`0` = na zawsze; niepoprawny JSON → `Other`). `BLOCK <nick> [expires_at]` → `ServerEvent::Block`, `UNBLOCK <nick>` → `ServerEvent::Unblock`.
- **Model (`src/model/blocks.rs`, `src/model/channel.rs`):** `BlockList` (klucz: nick małymi literami) z `is_blocked(nick, now)` uwzględniającym wygaśnięcie. `Channel::on_blocks_changed` po każdej zmianie listy usuwa z bufora wiadomości ignorowanych i cytaty ich wiadomości oraz przelicza bilans głosów (głosy ignorowanych pomijane). `Channel::without_blocked` filtruje historię REST i parzące. `nicks_by_activity` (podpowiedzi `Tab`) pomija ignorowanych. `carry_over` czyści też odłożony bufor przy powrocie na kanał.
- **Pętla (`src/run.rs`):** filtr przed `merge_history` i `prepend_older`; pip tylko, gdy nadawca nie jest ignorowany.
- **Komendy (`src/ui/app.rs`):** `/ignore nick [1h|1d|7d|30d]` (bez czasu = na zawsze; czasy jak w menu WWW) wysyła `BLOCK <nick> [sekundy]`, `/unignore nick` wysyła `UNBLOCK <nick>`, `/ignored` (albo samo `/ignore`) otwiera okno `Mode::Ignored` (jak okno kanałów: nick i wygaśnięcie w kolumnach, `↑`/`↓`, `Del`/`u` = `UNBLOCK` zaznaczonej osoby, `Esc`/`Enter`/`q` zamyka). Pierwsza wersja pokazywała listę w pasku stanu, ale przy kilku osobach była ucinana (test użytkownika 2026-12-21). Lista zmienia się od razu (optymistycznie, jak w WWW); nick bierzemy w pisowni z listy użytkowników kanału; własnego nicka nie da się zignorować.
- **Bez zmian:** `SETTINGS` nadal nie jest czytany — zawsze ukrywamy jak przy `hide_blocked_lines: 1`; `blocked_words` nie jest obsługiwane.

## Konsekwencje
- Ułatwia: lista ignorowanych z przeglądarki działa w terminalu; można ją zmieniać bez przeglądarki.
- Świadomie: po `/unignore` (albo wygaśnięciu) wcześniej ukryte wiadomości i wycięte cytaty nie wracają do bufora — użytkownik uznał to za pożądane (2026-12-21). Mogą wrócić dopiero przy ponownym pobraniu historii (zmiana kanału, ponowne połączenie).
- Starsza historia: kursor doczytywania to najstarsza pozycja strony REST *przed* filtrem (`Channel::note_history`, `older_cursor`), więc strona złożona wyłącznie z wiadomości ignorowanych nie zatrzymuje doczytywania (komunikat w pasku stanu prosi o dalsze przewijanie).
- Po wygaśnięciu blokady `Channel::tick` przelicza bilans głosów (głosy tej osoby znów się liczą); wiadomości ukryte wcześniej nie wracają.
- Usunięcie wiadomości ignorowanego nie przerzuca przewiniętego widoku na dół: kotwica i zaznaczenie przechodzą na najbliższą zachowaną wiadomość (dotyczy też `CLEAR` i `CLEARMESSAGE`).
- Bezpieczeństwo komend (po przeglądzie kodu): nazwy komend porównujemy bez wielkości liter, a wiersz `/słowo` spoza listy (`/quit`, `/exit`, `/hot`, `/join`, `/ignore`, `/ignored`, `/unignore`) zostaje w polu z komunikatem „nieznana komenda” — literówka w `/ignore` nie zdradzi na kanale, kogo ignorujesz. Tekst zaczynający się od `/` wysyła się jako `//tekst`; `/r/polska` i podobne (z drugim `/`) idą bez zmian. W oknie listy litery działają tylko bez `Ctrl`/`Alt` (`Ctrl+U` nie zdejmuje ignora).
- Potwierdzone na żywo (2026-12-21): ignorowanie z przeglądarki działa od razu w poorterm, a `/ignore` i `/unignore` z poorterm działają.
