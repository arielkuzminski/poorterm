# poorterm v1 — projekt

- **Data:** 2026-12-05
- **Status:** zaakceptowany przez użytkownika (2026-12-05)
- **Źródła:** `docs/research/01–09` (zakończone), ADR-0002–0006 (Accepted), `docs/ui-reference.md`, prototyp `prototypes/sixel-scroll/`

## Podejścia rozważane
| Podejście | Za | Przeciw | Wybór |
|---|---|---|---|
| **Wątki `std` + `mpsc`, `rustls`, `ureq`** | mało zależności i RAM, zgodne z synchronicznym ratatui i prototypem | ręczna pętla odczyt/zapis na TLS, własna kolejka priorytetów | **wybrane** |
| `tokio` + `tokio-rustls` + `reqwest` | naturalna współbieżność pobierania | cięższe, async obok synchronicznego UI | odrzucone dla v1 (wrócić przy WebSocket/wielu kanałach) |
| gotowa biblioteka IRC (`irc` crate) | mniej kodu protokołu | rozszerzenia `poorchat.net/*`, `BATCH multiline`, `AUTHORIZATION` i tak własne | odrzucone |

## Kontekst
M0 (research) zamknięty 2026-12-05: wszystkie notatki `docs/research/01–09` mają status „zakończony”,
ADR-0002–0006 *Accepted* (commit `533bdb0`). Roadmapa przewidywała M1 = sam tekst, M2 = obrazki, M3 = emotki.
**Użytkownik zmienił zakres:** „obsługa obrazków, podglądu linków oraz emotek powinna działać od razu”.
Pierwsza wersja (v1) łączy więc dawne M1+M2+M3. Cel: godzina czatu na `#pancernik` w Windows Terminal
bez przełączania na przeglądarkę — z emotkami, miniaturami załączników i kartami linków.

## Decyzje użytkownika (2026-12-05)
| Temat | Decyzja |
|---|---|
| Emotki | **1 wiersz** (2 kolumny × 1 wiersz, obrazek 18 px — jak prototyp) |
| Animowane emotki (258/542) | **jedna reprezentatywna, niepusta klatka**; animacje później |
| Obrazki i podglądy | **mała miniatura pod wiadomością (do ~6 wierszy) + tytuł/dostawca obok**; klawisz = duży podgląd na cały ekran, drugi klawisz = otwarcie w przeglądarce |
| Kanały | **jeden kanał** na sesję (konfiguracja albo `poorterm '#pancernik'`) |
| Filmy (ADR-0004) | karta z miniaturą + `rundll32.exe url.dll,FileProtocolHandler <url>` |
| Logowanie (ADR-0005) | `LOGIN` z `~/.config/poorterm/env` na start, token REST + `AUTHORIZATION` przed końcem v1 |
| Emotki — źródło (ADR-0006) | listy z API z `ETag`, cały zestaw kanału pobierany w tle, kanałowa wygrywa z globalną, cache `~/.cache/poorterm` |

**Poza v1:** ankiety, przypięte, moderacja (dawne M5), animacje, odtwarzacz filmów, wysyłanie załączników, wiele kanałów.

## Decyzje techniczne (koordynator)
- Jeden crate binarny `poorterm/` w katalogu głównym repo (obok `docs/`, `scripts/`); prototyp zostaje jako wzór.
- **Bez tokio:** wątki `std` + `std::sync::mpsc` — wątek IRC (TLS przez `rustls`), pula pobierania HTTP (`ureq`), pętla UI w wątku głównym
  (crossterm poll, jak prototyp). Mniej zależności i RAM, ratatui i tak jest synchroniczny.
- Parser IRC przeniesiony z `scripts/irctags.py` razem z jego przypadkami testowymi.

- Zależności: `ratatui 0.30`, `ratatui-image 12`, `crossterm 0.29`, `image 0.25` (png/jpeg/webp/gif), `rustls` + `webpki-roots`,
  `ureq`, `serde`/`serde_json`, `toml`, `base64`, `secrecy`, `chrono`, `unicode-width`, `rpassword`.
- Obrazki pobieramy tylko z `*.poorchat.net` (`signed_url` = gotowa miniatura), więc IP użytkownika nie trafia do obcych serwerów.

## Architektura (jeden crate: `src/lib.rs` z logiką i testami + cienki `src/main.rs`)
| Moduł | Odpowiedzialność | Wzór / źródło wiedzy |
|---|---|---|
| `irc::proto` | parser/serializer linii, escapowanie znaczników | `scripts/irctags.py` + `test_irctags.py` |
| `poorchat::tags` | `color`, `subscription(+gifter)`, `replymessage` (base64 JSON), `attachment`, `EMBED`, czas z `msgid` (UUIDv1) | research 01, 02, 04, 05, 06 |
| `poorchat::decoder` | `RawMessage` → `ServerEvent`; składanie `BATCH multiline` | research 01 |
| `irc::session` | czysta maszyna stanów: CAP → `USER` → `001` → `LOGIN`/`AUTHORIZATION` (5 s ciszy = błąd) → `JOIN`; PING | `scripts/irc_capture.py`, research 09 |
| `irc::conn` | wątek TLS 6697, odczyt z limitem 100 ms + opróżnianie kolejki wysyłki, ponowne łączenie, log z `redact` | `irc_capture.py` (`redact`) |
| `auth`, `config` | token w `~/.local/state/poorterm/token` (600/700), `POST /api/auth/login`, 402, hasło bez echa; `config.toml` + argument kanału | `scripts/auth_token.py` (`save_secret`) |
| `net`, `api` | pula 4 wątków z priorytetem (widoczne > tło), `ETag`/304, `Content-Type`, `~/.cache/poorterm`; historia, id kanału, listy emotek | `scripts/fetch_emotes.py`, research 03, 09 |
| `model` | `Channel{timeline, users, emotes, outbox}`; scalanie REST+IRC bez duplikatów, EMBED/ATTACHMENT po `msgid` (bufor sierot), `CLEARMESSAGE`, `EMOTICON`, `Outbox` (label → `Pending`/`Failed` po 10 s) | research 02, 03, 07 |
| `text` | kody IRC → style, spoiler `14,14`, adresy, dopasowanie emotek (najdłuższa, wielkość liter, granice słowa) | research 03, 04 |
| `media` | dekodowanie (APNG → niepusta klatka, JPEG, WebP/GIF → 1. klatka) z `image::Limits`; kodowanie Sixel raz, w wątku; LRU miniatur ~8 MB | prototyp `load_emotes` |
| `ui::layout`, `ui::chat_view` | wiadomość × szerokość → wiersze (tekst, emotka 2×1, blok miniatury z kartą obok, `›`, wiersz cytatu `↩`); kotwica przewijania `(MsgId, offset)` | prototyp `layout()`, `ChatView`; `docs/ui-reference.md` |
| `ui::input`, `ui::app` | edytor linii, Tab (nicki, potem emotki), tryb wyboru (`↑`/`Ctrl+↑`: `r` odpowiedź, `Enter` duży podgląd, `o` przeglądarka), PgUp/PgDn + doładowanie starszej historii | — |
| `opener` | `rundll32.exe url.dll,FileProtocolHandler <url>`, tylko `http(s)` bez znaków sterujących | ADR-0004 |

Kluczowe szczegóły:
- **Miniatury częściowo widoczne** rysuje `ratatui_image::sliced::SlicedImage` (zwykły `Image` przy przyciętym prostokącie nie rysuje nic — `sixel.rs:78`, sprawdzone).
- **Stała wysokość od razu:** wymiary z `image[0].width/height` → blok o docelowej wysokości (≤ 6 wierszy) z ramką „[obraz]” do czasu pobrania; emotka zawsze 2×1 (przed pobraniem `··`), więc tekst nie skacze.
- **Przewijanie:** widok przewinięty nie przesuwa się przy nowych wiadomościach; pasek stanu „↓ N nowych”.
- **Fallback półblokami:** emotki jako tekst nazwy, miniatury półblokami.

## Kolejność prac (TDD, `cargo test` zielone po każdym zadaniu; litera = grupa równoległa dla subagentów)
1. Szkielet crate'a (panic hook przywraca terminal, `q` kończy).
2. **[S] Spike ryzyk** w prototypie: miniatury 6-wierszowe przez `SlicedImage` przycięte z góry/dołu, zmiana rozmiaru okna, pełnoekranowy podgląd i jego zamknięcie, szerokość znaków odznak w WT — zrzuty `scripts/wt_snapshot.sh`.
3. **[A]** `irc::proto` → `poorchat::tags` → `poorchat::decoder` (fixture'y `tests/fixtures/*.irc` — syntetyczne/zanonimizowane, nie z `cache/`).
4. **[B]** `irc::session` + `irc::conn` (test ręczny: połączenie tylko do odczytu).
5. **[C]** `auth` + `config`, potem `net` + `api` (HTTP za traitem z atrapą w testach).
6. **[A]** `text` (formatowanie IRC, dopasowanie emotek).
7. `model` (scalanie, EMBED przed/po wiadomości, CLEARMESSAGE, Outbox, kanałowa > globalna).
8. `media` (syntetyczny APNG z pustą 1. klatką, limity, LRU, wymiary w komórkach).
9. `ui::layout` → `ChatView` + kotwica przewijania (`TestBackend`, picker półblokowy).
10. Edytor + Tab + wysyłanie z `+reply`; tryb wyboru, duży podgląd, `opener`.
11. Spięcie całości: hasło/token → `Picker` → tryb surowy → wątki → REST 50 → `JOIN` → emotki w tle.
12. Starsza historia z tokenem, limit bufora (np. 2000 wiadomości), odznaki znakami, logi z maskowaniem.

## Ryzyka i wczesna weryfikacja
- Przycinanie Sixel po pasach 6 px przy wierszu 20 px (możliwe przesunięcie/pasek) → spike; zapas: wysokość miniatur wielokrotnością 60 px albo ramka zamiast obrazka przy przycięciu.
- Zmiana rozmiaru okna niezbadana → spike (`terminal.clear()` + nowy układ).
- Szerokość znaków odznak/emoji w WT → zrzut wiersza z odznakami, wybór znaków o szerokości 1.
- Przepustowość przewijania z miniaturami (~0,3–0,5 MB/klatkę) → pomiar w spike; zapas: ograniczenie klatek przy szybkim przewijaniu.
- RAM szczytowy przy dekodowaniu → `image::Limits`, max 4 zadania, pomiar `VmHWM`.
- rustls z limitem czasu odczytu → test w zadaniu 4.

## Weryfikacja końcowa
- `cargo test` (wszystkie moduły) i `cargo clippy -- -D warnings` zielone; `python3 -m unittest discover -s scripts` nadal zielone.
- `scripts/wt_snapshot.sh` na prawdziwym `#pancernik`: emotki w linii, miniatura załącznika, karta YouTube, cytat odpowiedzi, przewinięcie
  w górę i powrót bez śmieci, zmiana rozmiaru okna — oceniam zrzuty sam.
- Wysłanie wiadomości i odpowiedzi na `#pancernik3` (potem sprzątanie `.removemessage`); echo zamienia `Pending` w wiadomość.
- `VmHWM` po godzinie na `#pancernik` < 50 MB; brak hasła i tokenu w logach (`grep -F`).
- Kryterium użytkownika: godzina czatu bez przeglądarki.
