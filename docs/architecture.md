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

- **Połączenie IRC (`src/irc/`):** TLS do `irc.poorchat.net:6697` (iteracja po wszystkich adresach DNS), negocjacja CAP, logowanie `AUTHORIZATION <token>` lub zapasowe `LOGIN`, keepalive `PING` (detekcja zerwanego połączenia), wykładniczy backoff ponawiania oraz opcjonalny maskowany log ruchu (`0600`).
- **Rozszerzenia Poorchata (`src/poorchat/`):** zamiana surowych znaczników (`reply`, `replymessage`, `poorchat.net/*`), `EMBED`, `ATTACHMENT`, `CLEARMESSAGE`, `EMOTICON` oraz `BATCH multiline` na typy domenowe. Jedyne miejsce znające format serwera.
- **Model kanału (`src/model/`, `src/emotes.rs`, `src/text.rs`):** bufor `Timeline` (limit 2000 wiadomości — wartość z kodu, bez osobnego ADR), scalanie historii REST z IRC (czas z UUIDv1 `msgid_time`, rangi z `353`/`MODE` i `user_status`), bufor sierot dla `EMBED`/`ATTACHMENT`, kolejka wysyłki `Outbox` (etykiety `label`, `BATCH multiline` dla wiadomości > 400 B), indeks emotek po pierwszym znaku oraz sanityzacja znaków sterujących.
- **Zasoby i media (`src/net/`, `src/media.rs`, `src/api.rs`):** 4-wątkowa pula z priorytetem (`Visible` > `Background`) wykonuje pobieranie HTTP (`ureq`), strumieniowe dekodowanie i kodowanie obrazków oraz animacji (GIF, APNG, animowany WebP — natywny animowany GIF dla iTerm2, a w pozostałych protokołach do 48 klatek z koalescencją ≥ 50 ms; plus PNG, JPEG, BMP, ICO, TIFF) z limitami wymiarów i pamięci, skalowanie (HiDPI/Retina) oraz kodowanie `AnimatedProtocol` poza wątkiem UI. Cache dyskowy w `~/.cache/poorterm/` (atomowy zapis, przycinanie do 100 MiB, bezpośredni odczyt dla zasobów immutable) i LRU miniatur w RAM (16 MiB). [ADR-0006](adr/0006-emote-asset-source.md), [ADR-0008](adr/0008-animations.md); polityka cache i limitów (100 MiB, limity dekodera) czeka na akceptację w [ADR-0009](adr/0009-cache-and-resource-limits.md) (*Proposed*).
- **Renderer i UI (`src/ui/`, `src/run.rs`, `src/opener.rs`):** `LayoutCache` przebudowuje wiersze po zmianie wiadomości, szerokości, emotek lub `my_nick` (podkreślenie własnego nicka, rozjaśnianie zbyt ciemnych kolorów nicków, delikatne tło wzmianek i odpowiedzi do użytkownika). Pasek stanu pokazuje kanał z liczbą obecnych użytkowników, nick i stan połączenia. `Picker` wybiera Kitty, iTerm2 (z wykrywaniem skali Retina przez `OSC 1337;ReportCellSize`), Sixel albo bezpieczne półbloki (`--protocol` / `config.protocol`; w półblokach emotki jako nazwy tekstowe); rysowanie ramki używa DEC Mode 2026 (`BeginSynchronizedUpdate`/`EndSynchronizedUpdate`). Wieloplatformowy `opener` (`open`, `xdg-open`, `rundll32.exe`) i opcjonalny `config.player` z wyciszonym `stdio` oraz zbieraniem statusu procesu. [ADR-0003](adr/0003-terminal-image-protocol.md), [ADR-0004](adr/0004-video-and-stream-handling.md), [ADR-0005](adr/0005-credentials-storage.md), [ADR-0007](adr/0007-cross-platform-macos-linux.md).

## Zasady

- Warstwa rozszerzeń (`src/poorchat/`) jest jedynym miejscem zależnym od formatu Poorchata.
- Renderer nie wie nic o IRC — dostaje gotowe `VisualRow` i zakodowane `Protocol`.
- Obrazki automatycznie pobierane są wyłącznie z `https://*.poorchat.net` (ochrona IP użytkownika; zasada proponowana w [ADR-0009](adr/0009-cache-and-resource-limits.md), *Proposed*); każdy obrazek i emotka mają reprezentację tekstową w trybie bez grafiki.
- Wątek UI nie wykonuje sieci ani ciężkiego dekodowania obrazków.
