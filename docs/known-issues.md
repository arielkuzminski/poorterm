# Znane problemy po testach (2026-12-09)

Uwagi z testów na żywo. Każdy punkt ma stan z kodu i to, czego brakuje, żeby ruszyć dalej.
Funkcje implementujemy dopiero po notatce w `research/` ze statusem „zakończony” i ADR w statusie *Accepted* (`CLAUDE.md`).

## 1. Brak dźwięku przy wzmiance i odpowiedzi do mnie

- **Oczekiwane:** jak w przeglądarce, czat pipczy, gdy ktoś oznaczy mój nick albo odpowie na moją wiadomość.
- **Stan w kodzie:** brak dzwonka (BEL) i brak wykrywania wzmianki albo odpowiedzi do mnie. Mój nick jest znany po `NetEvent::Ready` (`src/run.rs`, `app.channel.my_nick`), ale nie jest z niego nigdzie korzystane.
- **Czego brakuje:** notatka w `docs/research/` (jak Poorchat sygnalizuje wzmiankę i odpowiedź, jak wygląda dźwięk w WWW) i ADR o sposobie powiadomienia (BEL albo plik dźwiękowy).
- **Do ustalenia:** czy wystarczy dzwonek terminala, czy ma być dźwięk w stylu WWW.

## 2. Pliki audio i wideo („AV” i „V”, do potwierdzenia)

- **Stan w kodzie:** załącznik wideo jest rozpoznawany (`AttachmentKind::Video`, `src/poorchat/tags.rs`), a embed z polem `video` ma `video_url`. Odtwarzanie jest w M4 (`docs/roadmap.md`). Audio (np. MIDI) jest pokazywane jako `[plik]`.
- **Do ustalenia:** co dokładnie „nie działa”. Czy chodzi o brak odtwarzania (zaplanowany M4), czy o coś, co powinno się wyświetlić, a nie wyświetla.

## 3. GIF-y i APNG się nie ruszają

- **Stan:** zamierzone w v1. Pierwsza klatka jest rysowana, animacja to M4 (`docs/adr/0006-emote-asset-source.md`, linia 68; `src/media.rs`, `decode_representative`).
- **Status:** znane ograniczenie, nie nowy błąd.

## 4. Obrazki („coś tam nie tak”)

- **Stan:** nieokreślony. Brak szczegółów w zgłoszeniu.
- **Do uzupełnienia:** co dokładnie widać (puste miejsce, zła wielkość, przycięcie, zniekształcenie) i w jakim terminalu oraz na jakim motywie.

## 5. Kodowanie UTF-8 na Windowsie

- **Stan w kodzie:** program nie ustawia kodowania konsoli (brak `SetConsoleOutputCP` i `chcp`). Pliki (`config.toml`, token) czytane są jako UTF-8 (`std::fs::read_to_string`).
- **Do uzupełnienia:** objawy. Czy polskie znaki wyświetlają się źle w konsoli, w PowerShellu czy w pliku konfiguracji, i w jakiej powłoce uruchamiano program.
