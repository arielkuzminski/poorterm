# Znane problemy po testach (2026-12-09)

Uwagi z testów na żywo. Każdy punkt ma stan z kodu i to, czego brakuje, żeby ruszyć dalej.
Funkcje implementujemy dopiero po notatce w `research/` ze statusem „zakończony” i ADR w statusie *Accepted* (`CLAUDE.md`).

## 1. Brak dźwięku przy wzmiance i odpowiedzi do mnie

- **Oczekiwane:** jak w przeglądarce, czat pipczy, gdy ktoś oznaczy mój nick albo odpowie na moją wiadomość.
- **Stan w kodzie (zaktualizowane 2026-12-11):** wykrywanie wzmianek i odpowiedzi do aktualnego użytkownika (`is_addressed_to`, `mentions_nick` w `src/ui/layout.rs`) oraz **wizualne podświetlenie** (delikatne tło `MENTION_BG` w `src/ui/chat_view.rs` + podkreślenie własnego nicka) są już zaimplementowane. Nadal brak **sygnału dźwiękowego** (BEL lub pliku dźwiękowego).
- **Czego brakuje:** zakończenie notatki `docs/research/10-mentions-and-sound.md` (jak zachowuje się dźwięk w WWW) i osobny ADR o sposobie powiadomienia dźwiękowego.
- **Do ustalenia:** czy wystarczy dzwonek terminala (`\x07`), czy ma być dźwięk w stylu WWW.

## 2. Pliki audio i wideo („AV” i „V”, do potwierdzenia)

- **Stan w kodzie (zaktualizowane 2026-12-11):** załączniki wideo (`AttachmentKind::Video`), audio (`AttachmentKind::Audio` — rozpoznawane po typie i rozszerzeniach typu `.mid`, `.mp3`, `.ogg`, `.flac`, pokazywane jako `[audio]`) oraz pola `video_url`/`audio_url` w `EMBED` są obsługiwane. Klawisz `p` w trybie wyboru i podglądu otwiera link w zewnętrznym odtwarzaczu z `config.player` (ADR-0004), a bez niego w przeglądarce.
- **Do ustalenia:** czy pozostają jeszcze jakieś konkretne załączniki/osadzenia, które wyświetlają się niepoprawnie.

## 3. GIF-y i APNG się nie ruszają

- **Stan (zaktualizowane 2026-12-11):** zaimplementowano odtwarzanie animacji dla **GIF, APNG i animowanego WebP** (emotki, miniatury oraz pełnoekranowy podgląd) w `src/media.rs` (`AnimatedProtocol`, `encode_animated` — w `Iterm2` pojedynczy natywny animowany GIF bez migotania, w pozostałych protokołach strumieniowe kodowanie z limitem 48 klatek, koalescencją szybkich klatek ≥ 50 ms i limitem pamięci) oraz `src/run.rs` (harmonogram przerysowania tylko dla widocznych animacji + `BeginSynchronizedUpdate`/`EndSynchronizedUpdate`); decyzje opisane w `docs/adr/0008-animations.md` (*Proposed*).
- **Status:** rozwiązane.

## 4. Obrazki („coś tam nie tak”)

- **Stan (zaktualizowane 2026-12-11):** naprawiono szereg przyczyn błędów z obrazkami: limity pamięci i strumieniowanie w dekoderze APNG/GIF/WebP, wyścig zapisu w `DiskCache`, negatywny cache dla błędnych emotek, brak formatów BMP/ICO/TIFF, skalowanie emotek na HiDPI/Retina (`emote_canvas` + `/2x`), natywny protokół `Iterm2` + `ReportCellSize` (skala Retina) w iTerm2, bezpieczny fallback półbloków w `Terminal.app`, domyślne wymiary przy `width == 0`, przeliczanie podglądu przy `Resize` oraz dekodowanie w puli wątków poza UI. Zweryfikowane na żywo w iTerm2 i Terminal.app na macOS.
- **Do uzupełnienia:** jeśli problem wciąż występuje w konkretnym terminalu, dopisać objawy (puste miejsce, przycięcie, artefakty) oraz nazwę terminala i protokół (`--protocol`).

## 5. Kodowanie UTF-8 na Windowsie

- **Stan w kodzie:** program nie ustawia kodowania konsoli (brak `SetConsoleOutputCP` i `chcp`). Pliki (`config.toml`, token) czytane są jako UTF-8 (`std::fs::read_to_string`).
- **Do uzupełnienia:** objawy. Czy polskie znaki wyświetlają się źle w konsoli, w PowerShellu czy w pliku konfiguracji, i w jakiej powłoce uruchamiano program.
