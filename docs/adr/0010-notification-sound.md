# ADR-0010: Dźwięk powiadomienia przy wzmiance i odpowiedzi do mnie

- **Status:** Accepted (2026-12-12)
- **Data:** 2026-12-12
- **Powiązany research:** [10 — wzmianki, odpowiedzi do mnie i dźwięk](../research/10-mentions-and-sound.md), [02 — odpowiedzi](../research/02-replies.md)

## Kontekst
1. Wiadomości skierowane do użytkownika są już wyróżniane wizualnie (`is_addressed_to`, `MENTION_BG`), ale nie ma sygnału dźwiękowego (`docs/known-issues.md`).
2. Analiza klienta WWW (research 10) pokazuje, że czat pipczy przy wzmiance nicka, odpowiedzi na moją wiadomość i wiadomości prywatnej, a nie przy zwykłej wiadomości na kanale. Własne wiadomości nie pipczą, a fokus karty nie ma znaczenia. Dźwięk jest domyślnie plikiem z serwera, a włącznik `sounds` jest na koncie.
3. Reguła projektu: bez plików audio z zewnątrz (użytkownik chce dźwięk syntetyczny, bez ściągania WAV/MP3).
4. Terminal nie ma jednego standardowego dźwięku. BEL (`\x07`) zależy od ustawień emulatora i często jest wyciszony albo zamieniony na mignięcie.

## Rozważane opcje
1. **Tylko BEL (`\x07`).** Plusy: zero zależności, działa wszędzie, w każdym terminalu. Minusy: brzmienie zależy od terminala, bywa wyciszony, nie da się ustawić tonu.
2. **Syntetyczny „pip” generowany w kodzie, odtwarzany systemowym odtwarzaczem.** Krótka fala sinusoidalna (ok. 0,15 s, ok. 880 Hz, obwiednia zanikająca), zapisana do bufora w pamięci i podana do odtwarzacza: `afplay` (macOS), `paplay`/`aplay` (Linux), PowerShell `SoundPlayer` (WSL2/Windows). Bez plików audio na dysku w repo. Minusy: zależność od narzędzi systemowych, wymaga osobnego pliku tymczasowego lub pipe.
3. **Biblioteka audio w Rust (np. `rodio`).** Plusy: jeden kod na wszystkie platformy. Minusy: nowa zależność z natywnymi bibliotekami audio, większy binarny, wymaga ALSA/CoreAudio, komplikuje build na WSL2.

## Kryteria decyzji
- Brak nowych zależności natywnych (build na macOS, Linux i WSL2 bez zmian).
- Brak plików audio w repo (zgodnie z wymaganiem użytkownika).
- Działa bez konfiguracji w typowych terminalach.
- Wyciszenie możliwe w konfiguracji.

## Decyzja (zaakceptowana 2026-12-12)
Opcja **2 z BEL jako awaryjnym**:
- Sygnał: syntetyczny „pip” generowany w kodzie. Jeśli odtwarzacz systemowy nie jest dostępny albo zwróci błąd, wysyłany jest BEL.
- Zdarzenia (zgodnie z WWW): wzmianka mojego nicka, odpowiedź na moją wiadomość, wiadomość prywatna od kogoś. Wiadomości własne i zwykłe wiadomości na kanale nie dzwonią.
- Własne słowa z listy (`custom_highlight`) mają osobny sygnał, dopiero w kolejnym ADR (poza zakresem tej decyzji).
- Fokus karty nie blokuje dźwięku (jak w WWW).
- Ustawienie w `config.toml`: `sound = true | false` (domyślnie `true`). Odczyt włącznika `sounds` z konta (`SETTINGS`) dopiero po potwierdzeniu w researchu 10, że serwer go wysyła.
- Nie ma wysyłania niczego na serwer; dźwięk jest tylko lokalny.

## Konsekwencje
- Dochodzi moduł dźwiękowy generujący próbki i wywołujący odtwarzacz systemowy. Jego uruchomienie ma nie blokować pętli UI (osobny wątek lub proces w tle).
- Trzeba obsłużyć brak odtwarzacza (fallback na BEL) i błędy procesu bez wycieku.
- Testy: generator fali (długość, zakres amplitudy), wybór zdarzenia (wzmianka, odpowiedź, PW, własna wiadomość, zwykła wiadomość), fallback.
- Przed kodem: research 10 do statusu „zakończony” (pytania o włącznik `sounds` z `SETTINGS` i test zdarzenia na żywo) i ten ADR do *Accepted*.

## Aneks (2026-12-12): stan wdrożenia
- Odtwarzacze: macOS `afplay`; Linux `pw-play` (PipeWire), zapasowo `paplay` i `aplay -q`.
- Windows (natywny build): `powershell.exe` z `System.Media.SoundPlayer` (PowerShell 5.1, bez okna konsoli; ścieżka w zmiennej `POORTERM_PIP`). Wdrożone 2026-12-12 po zgłoszeniu z testów na Windowsie, która pokazała brak dźwięku przy BEL-u. Dźwięk przy wzmiance na Windowsie potwierdzono na żywo 2026-12-16; PW z drugiego konta jeszcze nie sprawdzono.
- WSL2 (build Linuksa) nadal korzysta tylko z `pw-play`/`paplay`/`aplay`, a w WSL zwykle ich nie ma, więc działa BEL. Wyjście przez `powershell.exe` z WSL jest osobną decyzją.
- Między sygnałami obowiązuje odstęp 300 ms.
