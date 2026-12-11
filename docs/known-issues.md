# Znane problemy

Uwagi z testów na żywo. Historię zmian trzyma git. Funkcje implementujemy dopiero po notatce w `research/` ze statusem „zakończony” i ADR w statusie *Accepted* (`CLAUDE.md`).

## Otwarte

### Brak dźwięku przy wzmiance i odpowiedzi do mnie
- **Oczekiwane:** jak w przeglądarce, czat pipczy, gdy ktoś oznaczy mój nick albo odpowie na moją wiadomość.
- **Stan:** wykrywanie (`is_addressed_to`, `mentions_nick` w `src/ui/layout.rs`) i wizualne podświetlenie (`MENTION_BG` w `src/ui/chat_view.rs`) są w kodzie; **brak sygnału dźwiękowego**.
- **Czego brakuje:** dokończenie [research 10](research/10-mentions-and-sound.md) (status „szkielet”) i osobny ADR (planowany 0010).
- **Do ustalenia:** czy wystarczy dzwonek terminala (`\x07`), czy ma być dźwięk w stylu WWW.

### Kodowanie UTF-8 na Windowsie
- **Stan:** program nie ustawia kodowania konsoli (brak `SetConsoleOutputCP`, `chcp`); pliki (`config.toml`, token) czytane jako UTF-8.
- **Do uzupełnienia:** objawy (które znaki, w jakiej powłoce).

### Niezweryfikowane terminale
- Na żywo sprawdzono tylko iTerm2 i Terminal.app (macOS). Ghostty, Kitty, WezTerm, foot i tmux — niezweryfikowane ([ADR-0007](adr/0007-cross-platform-macos-linux.md)). Objawy problemów z obrazkami dopisujemy z nazwą terminala i protokołem (`--protocol`).

## W trakcie poprawy w PR #1 (po code review)
Nie uznajemy tych punktów za naprawione, dopóki poprawki nie wejdą do PR.
- **Timeouty** połączeń i pobierania (HTTP, IRC) — w trakcie poprawy.
- **Wiadomości multiline** (`BATCH multiline`) — w trakcie poprawy.
- **Limity animacji GIF/APNG/WebP** (liczba klatek, budżet pamięci, dekodera) — w trakcie poprawy; docelowa polityka: [ADR-0008](adr/0008-animations.md) i [ADR-0009](adr/0009-cache-and-resource-limits.md) (*Proposed*).

## Rozwiązane (jedna linia)
- Brak podświetlenia wzmianek i własnych wiadomości — zaimplementowane (podświetlenie tła, podkreślony nick).
- Pliki audio i wideo — obsługiwane (`AttachmentKind::Video`/`Audio`, klawisz `p`, `config.player`; [ADR-0004](adr/0004-video-and-stream-handling.md)).
- GIF-y i APNG się nie ruszają — odtwarzanie animacji wdrożone; decyzja: [ADR-0008](adr/0008-animations.md) (*Accepted*), limity w trakcie poprawy (wyżej).
- Obrazki „coś tam nie tak” (HiDPI, protokół w iTerm2, fallback w Terminal.app, formaty) — rozwiązane w PR #1; zakres: [ADR-0007](adr/0007-cross-platform-macos-linux.md), polityka limitów: [ADR-0009](adr/0009-cache-and-resource-limits.md) (*Proposed*).
