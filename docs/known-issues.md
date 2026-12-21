# Znane problemy

Uwagi z testów na żywo. Historię zmian trzyma git. Funkcje implementujemy dopiero po notatce w `research/` ze statusem „zakończony” i ADR w statusie *Accepted* (`CLAUDE.md`).

## Otwarte

### Dźwięk przy wzmiance i odpowiedzi do mnie — wdrożony, potwierdzony na Windowsie
- **Oczekiwane:** jak w przeglądarce, czat pipczy, gdy ktoś oznaczy mój nick, odpowie na moją wiadomość albo napisze prywatnie.
- **Stan:** syntetyczny „pip” (`src/sound.rs`, [ADR-0010](adr/0010-notification-sound.md)) wdrożony bez zamknięcia [researchu 10](research/10-mentions-and-sound.md) (decyzja właściciela, 2026-12-12). Wymaga testu na żywo: karta w tle, linia `SETTINGS` z `sounds`.
- **Odtwarzacze:** macOS `afplay`; Linux `pw-play`, `paplay`, `aplay`; Windows `powershell.exe` (`SoundPlayer`, wdrożone 2026-12-12). W WSL2 brak odtwarzacza, więc działa tylko BEL (bywa wyciszony przez terminal).
- **Windows:** pip przy wzmiance słychać (potwierdzone 2026-12-16). Nie sprawdzono jeszcze PW z drugiego konta.
- **Wyłączenie:** `sound = false` w `config.toml`.

### Widok parzących wiadomości (24h) — wdrożony, do sprawdzenia na żywo
- **Stan:** tryb `Mode::Hot` (`/hot`, `Ctrl+T`; [ADR-0012](adr/0012-hot-messages.md), *Accepted*) pokryty testami jednostkowymi, czeka na test na żywym czacie (m.in. zachowanie endpointu bez tokenu oraz strona poza zakresem).

### Plusy i minusy na wiadomościach — wdrożone, do sprawdzenia na żywo
- **Stan:** `+`/`-` w trybie wyboru i w widoku parzących (`/hot`, [ADR-0013](adr/0013-message-votes.md), *Accepted*; zakres rozszerzony o parzące, zob. sekcja „Zakres” w ADR). Bilans przy nicku, tylko gdy różny od zera. W parzących bilans po głosie zmienia się od razu, bez czekania na echo serwera. Test na żywo z 2026-12-16 potwierdził odpowiedzi serwera na `1`, `-1` i `0`.
- **Do sprawdzenia:** czy po `-1` REST pokazuje jeden głos (zmiana zastępuje `+1`), wyświetlanie w tabeli po ponownym wejściu na kanał oraz porównanie z klientem WWW.
- **Znane ograniczenie:** oceniona wiadomość nie zlewa się już z poprzednią tego samego autora (bilans przerywa grupowanie).

### Lista ignorowanych — wdrożona, do sprawdzenia na żywo
- **Było:** wiadomości osoby z listy ignorowanych konta były widoczne, bo `BLOCKS` (JSON `[{name, expires_at}]`) był dzielony po przecinkach jak lista nicków; historia REST, parzące i pip w ogóle nie były filtrowane ([research 16](research/16-ignore-list.md)).
- **Stan:** ukrywanie na żywo, w historii (także doczytanej) i w parzących, cytaty ignorowanych usuwane, bez pipu, głosy ignorowanych poza bilansem, wygaśnięcie blokady liczone lokalnie; `/ignore`, `/unignore`, `/ignored` ([ADR-0017](adr/0017-ignore-list.md), *Accepted*). Ramka `BLOCKS` potwierdzona podsłuchem 2026-12-21.
- **Potwierdzone na żywo (2026-12-21):** zignorowanie osoby w przeglądarce od razu ukrywa ją w działającym poorterm (serwer rozsyła `BLOCK` do innych połączeń konta).
- **Potwierdzone na żywo (2026-12-21):** `/ignore` i `/unignore` wysłane z poorterm.
- **Do obserwacji:** samoczynne wygaśnięcie blokady czasowej bez restartu (zależy od tego, czy ramka `BLOCK` niesie `expires_at`).
- **Znane ograniczenia:** po `/unignore` wcześniej ukryte wiadomości nie wracają (świadomie, decyzja użytkownika); ustawienie `hide_blocked_lines: 0` (zwinięte „wiadomość usunięta”) i `blocked_words` nie są obsługiwane. Gdy przy otwartym widoku parzących ktoś zostanie zignorowany, jego wiadomości znikają, ale cytaty w parzących zostają do przeładowania strony.

### Znacznik pozycji i `←←` — wdrożone, potwierdzone na żywo
- **Stan:** niebieski znacznik po prawej stronie paska stanu, gdy widok nie jest na najnowszych wiadomościach (`↑ wyżej w historii` / `↓ N nowych`, z podpowiedzią `←← na dół`), oraz gest `←←` (≤ 400 ms) wracający na dół i do pisania ([ADR-0016](adr/0016-scroll-indicator-and-jump-to-latest.md), *Accepted*). Pokryte testami jednostkowymi; działanie potwierdzone na żywo 2026-12-19 (Windows Terminal, `#pancernik3`).
- **Uwaga:** przytrzymanie `←` w trybie wyboru działa jak `←←` (powtarzanie klawisza) — świadomie, bo kończy się w tym samym miejscu.

### Kodowanie UTF-8 na Windowsie
- **Stan:** program nie ustawia kodowania konsoli (brak `SetConsoleOutputCP`, `chcp`); pliki (`config.toml`, token) czytane jako UTF-8.
- **Do uzupełnienia:** objawy (które znaki, w jakiej powłoce).

### Konsole (Fedora) — Sixel w trybie auto, do obserwacji na żywo
- **Stan:** tryb `auto` w Konsole wykrywa Sixel własną sondą (DA1 atrybut `4` + `CSI 16t`; [ADR-0014](adr/0014-konsole-sixel-detection.md), [research 13](research/13-konsole-graphics.md)). Test z `--protocol=sixel` na Konsole 26.12 dał ostre emotki i obrazki.
- **Do obserwacji:** znane błędy Sixela w Konsole (KDE 456354 — tekst nadpisuje obraz; 510927 — obraz w złym wierszu). Przy przewijaniu i nadpisywaniu tekstu trzeba sprawdzić, czy się pojawiają.
- **Zoom czcionki:** rozmiar komórki w pikselach jest liczony raz przy starcie, więc po zmianie zoomu proporcje Sixela mogą być złe; zmiana rozmiaru okna jej nie odświeża. Obejście: restart programu.
- **Brak odpowiedzi terminala:** półbloki (jak dotąd); wymuszenie `--protocol=sixel` pomija sondę.
- **Dźwięk pipa w Konsole:** `pw-play` może zakończyć się sukcesem przy wyciszonym sinku, a BEL zależy od ustawień dzwonka w profilu i powiadomień KDE — brak potwierdzenia na żywo.
- **Otwieranie linków:** `o` używa `xdg-open` i nie pokazuje błędu, gdy przeglądarka nie zostanie otwarta (kod wyjścia jest ignorowany).
- **Klikalne wielowierszowe linki (OSC 8):** zawinięte adresy wysyłają sekwencje OSC 8 ze wspólnym `id` ([ADR-0015](adr/0015-osc8-hyperlinks.md), *Accepted*), a adresy przekraczające limit `2048 B` są po cichu pomijane w OSC 8 (pozostają otwieralne przez `o` / `1`–`9`). Wymaga potwierdzenia na żywo w Konsole na Fedorze (w profilu Konsole musi być włączone *Zezwalaj na sekwencje ucieczki dla łączy* / `AllowEscapedLinks=true`) oraz w `Terminal.app` (brak wsparcia OSC 8 — oczekiwane ignorowanie sekwencji).
- **Klawisze:** `Alt+↑` i `Ctrl+↑` mogą być przechwytywane przez skróty KWin/KDE; `↑` i `j`/`k` działają.

### Orca (Windows) — małe emotki, naprawione
- **Było:** emotki o połowę za niskie (Sixel), a z `--protocol=kitty` rozmyte. Orca podaje komórkę w pikselach CSS (7×16 przy skalowaniu 150%), a poorterm skalował do niej bitmapy ([research 17](research/17-orca-terminal-images.md)).
- **Stan:** w Orce tryb `auto` wybiera Kitty z bitmapami 2× gęstszymi ([ADR-0018](adr/0018-orca-oversampled-kitty.md), *Accepted*); potwierdzone na żywo 2026-12-21 (ostre emotki pełnej wysokości).
- **Do obserwacji:** długie animacje i miniatury (4× więcej pikseli, wcześniejsze przejście na pierwszą klatkę), skalowanie ekranu powyżej 200%, Orca na macOS/Linuksie.

### Niezweryfikowane terminale i platformy
- Na żywo sprawdzono tylko iTerm2 i Terminal.app (macOS) — to deklaracja autora PR z [ADR-0007](adr/0007-cross-platform-macos-linux.md) i [ADR-0008](adr/0008-animations.md); poprawki po code review nie były ponownie sprawdzane na żywo na macOS ani w iTerm2.
- Kod `cfg(unix)` (m.in. odczyt odpowiedzi terminala przez `libc::poll`, prawa `0600`) zbudowano i przetestowano na Linuksie (WSL Ubuntu-24.04, Rust 1.100.1: 313 testów, `clippy` bez ostrzeżeń); na Windowsie przechodzi 310 testów. Stan z 2026-12-12 (Fedora, Linux): 338 testów przechodzi.
- Niezweryfikowane: Ghostty, Kitty, WezTerm, foot i tmux. Objawy problemów z obrazkami dopisujemy z nazwą terminala i protokołem (`--protocol`).

### Ograniczenia znane i świadomie pozostawione (po PR #1)
- **Przezroczystość animacji dla iTerm2:** animacje konwertowane do GIF-a (APNG, animowany WebP, duży GIF) są spłaszczane na czarne tło (`flatten_on_black` w `src/media.rs`); małe GIF-y wysyłane natywnie i obrazki statyczne zachowują przezroczystość.
- **Ucinanie animacji:** po przekroczeniu budżetu (koszt `szerokość × wysokość × klatki` > 64 Mpx, 48 klatek, 4 MiB dla miniatury/podglądu albo 512 KiB dla emotki) animacja jest ucinana — traci ogon i zapętla się wcześniej.
- **`Pool::submit_with_generation`** (pomijanie zadań z wygasłą generacją) jest przetestowane, ale nie używane produkcyjnie.
- **Kanał zdarzeń do UI jest nieograniczony** (`mpsc::channel`); przy bardzo szybkim strumieniu zdarzeń kolejka może rosnąć.
- **Log IRC:** `O_NOFOLLOW` zastąpiono sprawdzeniem `symlink_metadata`, które nie jest atomowe (okno wyścigu między sprawdzeniem a otwarciem).
- **Logowanie tokenem:** jawne odrzucenie tokenu (`AuthRejected`) nie jest wykrywane — serwer milczy, więc kończy się to limitem czasu (`AuthTimeout`, token zostaje zachowany).
- **Cache dyskowy:** przy kolizji FNV-1a 64 dwóch adresów `.url` i `.bin` mogą się wyścigowo rozjechać; `get` traktuje niezgodny adres jako brak trafienia, więc skutkiem jest ponowne pobranie, nie zły obrazek.
- **Formatowanie:** `cargo fmt --check` nie przechodzi (dług sprzed PR #1; `main` też).

## Rozwiązane (jedna linia)
- Brak podświetlenia wzmianek i własnych wiadomości — zaimplementowane (podświetlenie tła, podkreślony nick).
- Pliki audio i wideo — obsługiwane (`AttachmentKind::Video`/`Audio`, klawisz `p`, `config.player`; [ADR-0004](adr/0004-video-and-stream-handling.md)).
- GIF-y i APNG się nie ruszają — odtwarzanie animacji wdrożone ([ADR-0008](adr/0008-animations.md), *Accepted*); limity klatek, pikseli i pamięci wdrożone ([ADR-0009](adr/0009-cache-and-resource-limits.md), *Accepted*).
- Brak timeoutów połączeń i pobierania — wdrożone (TLS 10 s, DNS 10 s, rejestracja 30 s, HTTP 20 s; [ADR-0009](adr/0009-cache-and-resource-limits.md)).
- Wiadomości multiline — wdrożone tylko po uzgodnieniu capa `multiline`, bez capa tekst jest obcinany do jednej linii z komunikatem w pasku stanu ([tutorial](tutorial.md)).
- Wycieki sekretów (hasło w środowisku procesów potomnych, prawa pliku tokenu, kasowanie tokenu przy timeoucie, fallback `LOGIN` po odrzuceniu 4xx) — naprawione ([ADR-0005](adr/0005-credentials-storage.md), aneks).
- Panika w wątku IRC, historii lub puli obrazków zrywała sesję bez śladu — raportowana teraz zdarzeniem; hook paniki przywraca terminal tylko w wątku głównym.
- Obrazki „coś tam nie tak” (HiDPI, protokół w iTerm2, fallback w Terminal.app, formaty) — rozwiązane w PR #1; zakres: [ADR-0007](adr/0007-cross-platform-macos-linux.md), polityka limitów: [ADR-0009](adr/0009-cache-and-resource-limits.md) (*Accepted*, wdrożona w kodzie).
