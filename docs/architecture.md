# Architektura

Przegląd warstw zaimplementowanego klienta (`src/`). Wybór języka i bibliotek: [ADR-0002](adr/0002-language-and-tui-stack.md).

```
┌──────────────────────────────────────────────────────────────────────┐
│ UI (TUI)        okno czatu · podgląd · pasek stanu · pole wpisywania │
├──────────────────────────────────────────────────────────────────────┤
│ Układ i render  LayoutCache · Kitty · iTerm2 · Sixel · półbloki      │
├──────────────────────────────────────────────────────────────────────┤
│ Model kanału    oś czasu (2000) · odpowiedzi · odznaki · outbox      │
├──────────────────────────────────────────────────────────────────────┤
│ Zasoby (Pool)   HTTP (ureq) · cache dyskowy (100 MiB) · decode+LRU   │
├──────────────────────────────────────────────────────────────────────┤
│ Rozszerzenia    parser poorchat.net/* · BATCH multiline · reply      │
├──────────────────────────────────────────────────────────────────────┤
│ Połączenie IRC  TLS (rustls) · CAP · AUTHORIZATION/LOGIN · keepalive │
└──────────────────────────────────────────────────────────────────────┘
```

## Warstwy

- **Połączenie IRC (`src/irc/`):** TLS do `irc.poorchat.net:6697` (DNS w osobnym wątku z limitem 10 s, iteracja po adresach: 5 s na adres, 20 s łącznie; handshake TLS z limitem 10 s kończony przed pierwszym zapisem), negocjacja CAP, logowanie `AUTHORIZATION <token>` lub zapasowe `LOGIN` (`NOTICE LOGIN` honorowany tylko od `Poorchat`), odpowiedź na `PING` także przed `Ready`, limit 30 s na rejestrację i 5 s na odpowiedź po logowaniu, numeryki błędów `JOIN` (403, 405, 471, 473–476) kończące start czytelnym komunikatem, keepalive `PING` po 90 s ciszy (odpowiedź w 30 s), wykładniczy backoff ponawiania oraz opcjonalny maskowany log ruchu (`0600`, rotacja do `<plik>.1` po 10 MiB). Panika w wątku połączenia jest raportowana zdarzeniem rozłączenia.
- **Rozszerzenia Poorchata (`src/poorchat/`):** zamiana surowych znaczników (`reply`, `replymessage`, `poorchat.net/*`), `EMBED`, `ATTACHMENT`, `CLEARMESSAGE`, `EMOTICON` oraz `BATCH multiline` na typy domenowe. Dekoder trzyma najwyżej 64 otwarte batche (po 16 KiB), wypiera najstarszy, wyrzuca batche starsze niż 60 s i pamięta 64 identyfikatory porzuconych batchy (spóźnione linie są odrzucane po cichu). Jedyne miejsce znające format serwera.
- **Model kanału (`src/model/`, `src/emotes.rs`, `src/text.rs`):** bufor `Timeline` (limit 2000 wiadomości — wartość z kodu, bez osobnego ADR), scalanie historii REST z IRC (czas z UUIDv1 `msgid_time`, rangi z `353`/`MODE` i `user_status`), bufor sierot dla `EMBED`/`ATTACHMENT`, kolejka wysyłki `Outbox` (etykiety `label`, odstęp co najmniej 300 ms, limit 10 s na echo; wiadomość > 400 B idzie jako `BATCH multiline` tylko po uzgodnieniu capa `multiline` — w granicach jego limitów `max-bytes`/`max-lines` i nie więcej niż 4096 B — a bez capa jest obcinana do jednej linii z komunikatem w pasku stanu; `reply_to` jest walidowany), nazwy kanałów, `blocked` i `users` porównywane bez wielkości liter, indeks emotek po pierwszym znaku oraz sanityzacja znaków sterujących.
- **Zasoby i media (`src/net/`, `src/media.rs`, `src/api.rs`):** 4-wątkowa pula z priorytetem (`Visible` > `Background`; kolejka `Background` ma limit 256 zadań, a odrzucone zadanie zgłasza `ImageReady::Dropped`) wykonuje pobieranie HTTP (`ureq`), strumieniowe dekodowanie i kodowanie obrazków oraz animacji (GIF, APNG, animowany WebP — natywny animowany GIF dla iTerm2, a w pozostałych protokołach od 2 do 48 klatek, z budżetem kosztu 64 Mpx i odświeżaniem nie częściej niż co 50 ms; plus PNG, JPEG, BMP, ICO, TIFF) z limitami: bok ≤ 4096 px (`MAX_DIM`), ≤ 16 Mpx (`MAX_PIXELS`), alokacja dekodera ≤ 128 MiB (`MAX_ALLOC`), odpowiedź HTTP ≤ 10 MiB; przekierowania ręcznie (maks. 3, każdy cel przez `host_allowed`, z tokenem nigdy); błędy przejściowe z backoffem 30 s → 2 min → trwałe, skalowanie (HiDPI/Retina) oraz kodowanie `AnimatedProtocol` poza wątkiem UI. Cache dyskowy w `~/.cache/poorterm/` (atomowy zapis, wpis z pełnym URL w `.url`, okresowe przycinanie do 100 MiB, sprzątanie starych `*.tmp`, bezpośredni odczyt dla zasobów immutable), LRU emotek w RAM (32 MiB) i miniatur (16 MiB). [ADR-0006](adr/0006-emote-asset-source.md), [ADR-0008](adr/0008-animations.md); polityka cache i limitów jest wdrożona w kodzie i czeka na akceptację w [ADR-0009](adr/0009-cache-and-resource-limits.md) (*Proposed*).
- **Renderer i UI (`src/ui/`, `src/run.rs`, `src/opener.rs`):** `LayoutCache` przebudowuje wiersze po zmianie wiadomości, szerokości, emotek lub `my_nick` (podkreślenie własnego nicka, rozjaśnianie zbyt ciemnych kolorów nicków, delikatne tło wzmianek i odpowiedzi do użytkownika, bilans głosów w widoku parzących). Pasek stanu pokazuje kanał z liczbą obecnych użytkowników, nick i stan połączenia. `Picker` wybiera Kitty, iTerm2 (z wykrywaniem skali Retina przez `OSC 1337;ReportCellSize`), Sixel albo bezpieczne półbloki (`--protocol` / `config.protocol`; w półblokach emotki jako nazwy tekstowe); wejście: bracketed paste (wklejka obcinana do 4096 B z grafemową granicą), ruch myszy (`Moved`) ignorowany, Ctrl+C kończy program w każdym trybie, a AltGr (Ctrl+Alt) pisze znaki; pole wpisywania liczy grafemy (`unicode-segmentation`); rysowanie ramki używa DEC Mode 2026 (`BeginSynchronizedUpdate`/`EndSynchronizedUpdate`). Okno kanałów (`picker_key`, domyślnie `Ctrl+G`), `/join` i pamięć kanałów w `src/channel_memory.rs` (`~/.local/state/poorterm/channels.txt`; [ADR-0011](adr/0011-channel-picker-and-completion-ui.md)), lista podpowiedzi nicków przy `Tab`, widok parzących wiadomości z ostatnich 24h (`Mode::Hot`, `/hot` / `Ctrl+T`, `api::hot_messages`; [ADR-0012](adr/0012-hot-messages.md), *Accepted*), a także sygnał dźwiękowy `src/sound.rs` (syntetyczny „pip” przez `afplay` / `pw-play` / `paplay` / `aplay` / `SoundPlayer` na Windowsie, awaryjnie BEL; [ADR-0010](adr/0010-notification-sound.md)). Wieloplatformowy `opener` (`open`, `xdg-open`, `rundll32.exe`) i opcjonalny `config.player` z wyciszonym `stdio` oraz zbieraniem statusu procesu. [ADR-0003](adr/0003-terminal-image-protocol.md), [ADR-0004](adr/0004-video-and-stream-handling.md), [ADR-0005](adr/0005-credentials-storage.md), [ADR-0007](adr/0007-cross-platform-macos-linux.md).

## Zasady

- Warstwa rozszerzeń (`src/poorchat/`) jest jedynym miejscem zależnym od formatu Poorchata.
- Renderer nie wie nic o IRC — dostaje gotowe `VisualRow` i zakodowane `Protocol`.
- Obrazki automatycznie pobierane są wyłącznie z `https://*.poorchat.net` (ochrona IP użytkownika; zasada z [ADR-0009](adr/0009-cache-and-resource-limits.md), *Proposed*, wdrożona w kodzie); każdy obrazek i emotka mają reprezentację tekstową w trybie bez grafiki.
- Wątek UI nie wykonuje sieci ani ciężkiego dekodowania obrazków.
- Panika w wątku IRC, historii lub zadaniu puli jest łapana i zgłaszana zdarzeniem (bez znaków sterujących); hook paniki przywraca terminal tylko w wątku głównym.
- Sekrety: `POORTERM_PASSWORD` i `POORTERM_USER` nie trafiają do procesów potomnych; zapis sekretów przez plik tymczasowy `0600` i `rename` ([ADR-0005](adr/0005-credentials-storage.md), aneks).
- Znane ograniczenia (m.in. nieograniczony kanał zdarzeń do UI, spłaszczanie przezroczystości animacji dla iTerm2): [known-issues](known-issues.md).
