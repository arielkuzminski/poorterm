# ADR-0009: Polityka cache dyskowego i limitów zasobów

- **Status:** Accepted (2026-12-16)
- **Data:** 2026-12-11
- **Powiązany research:** [03 — emotki](../research/03-emotes.md), [04 — obrazki i załączniki](../research/04-images-and-attachments.md), [ADR-0002](0002-language-and-tui-stack.md), [ADR-0006](0006-emote-asset-source.md), [ADR-0008](0008-animations.md)

## Kontekst
Klient pobiera i dekoduje zasoby pochodzące częściowo od obcych użytkowników czatu (adresy obrazków, załączniki, animacje). [ADR-0006](0006-emote-asset-source.md) ustalił źródło emotek, [ADR-0008](0008-animations.md) — odtwarzanie animacji z budżetami pamięci, a [ADR-0002](0002-language-and-tui-stack.md) — stos (`ureq`, `image`, `rustls`). Żaden z nich nie rozstrzyga:
- ile i jak długo zasoby leżą na dysku,
- jakie limity chronią RAM i CPU przed złośliwymi lub zepsutymi plikami,
- skąd wolno automatycznie pobierać obrazki (pobranie z dowolnego hosta ujawnia adres IP użytkownika autorowi linku),
- jak traktować błędy pobierania.

Kod w PR #1 (po poprawkach z code review) realizuje wszystkie opisane tu zasady; ten ADR zbiera je jako decyzję, zaakceptowaną przez właściciela repo 2026-12-16. Liczby poniżej odpowiadają stałym w kodzie (`src/media.rs`, `src/net/`, `src/irc/conn.rs`).

## Rozważane opcje
1. **Brak polityki (cache bez limitu, obrazki z dowolnych hostów).**
   - Plusy: najprościej, działają obrazki z każdego serwisu.
   - Minusy: nieograniczony wzrost dysku, ujawnianie IP, podatność na „bomby dekompresyjne”.
2. **Cache z limitem, limity dekodera i allowlista hostów (`*.poorchat.net`) z rozróżnieniem błędów.**
   - Plusy: ograniczony dysk i RAM, brak wycieku IP do osób trzecich, mniej zbędnych ponowień.
   - Minusy: obrazki spoza Poorchata nie wyświetlają się inline (pozostaje link do otwarcia w przeglądarce); więcej parametrów do utrzymania.
3. **Jak opcja 2, ale z proxy pośredniczącym w pobieraniu zewnętrznych obrazków.**
   - Plusy: obrazki z dowolnych hostów bez ujawniania IP.
   - Minusy: zewnętrzna infrastruktura, której projekt nie ma i nie planuje.

## Kryteria decyzji
- Zajęty dysk i RAM ograniczone z góry (RAM łącznie < 50 MB, [vision](../vision.md)).
- Adres IP użytkownika nie trafia do hostów spoza allowlisty bez jego działania.
- Złośliwy lub uszkodzony plik nie może zawiesić ani wyczerpać zasobów klienta.
- Powierzchnia ataku dekodera rośnie tylko tam, gdzie jest uzasadnienie.

## Decyzja
Zaakceptowana 2026-12-16: **opcja 2**, w częściach opisanych niżej.

### Cache dyskowy
- Katalog `~/.cache/poorterm/` (XDG), limit **100 MiB** (`DEFAULT_CACHE_LIMIT`). Co 32 zapisy (`PRUNE_EVERY`) cache jest przycinany do limitu (usuwanie najstarszych), a pliki `*.tmp` po przerwanych zapisach starsze niż 1 godzina są sprzątane.
- Zapis atomowy (plik tymczasowy + zmiana nazwy).
- Klucz pliku to FNV-1a 64 z adresu, a obok treści (`.bin`) i ETagu (`.etag`) zapisywany jest **pełny URL** (`.url`); niezgodny lub brakujący `.url` oznacza brak trafienia, więc kolizja skrótu nie podstawia cudzego obrazka (znane ograniczenie wyścigu `.url`/`.bin`: [known-issues](../known-issues.md)).
- Odpowiedź HTTP jest czytana z limitem **10 MiB** (`MAX_BODY`), a cały klient HTTP ma timeout globalny 20 s.
- Pamięć RAM: emotki — LRU **32 MiB**, miniatury i podgląd — LRU **16 MiB** (`THUMB_BUDGET`).

### Limity dekodera
- Maksymalny bok obrazka `MAX_DIM` = 4096 px, maksymalna liczba pikseli `MAX_PIXELS` = 4096 × 4096, limit alokacji dekodera `MAX_ALLOC` = 128 MiB (2 × największy bufor RGBA, bo dekoder trzyma jednocześnie płótno i bufor klatki).
- Animacje: od 2 do 48 zakodowanych klatek, przy budżecie kosztu `szerokość × wysokość × klatki` ≤ 64 Mpx (duże kadry dostają mniej klatek); limit szacowanego rozmiaru 512 KiB na emotkę i 4 MiB na miniaturę/podgląd (por. [ADR-0008](0008-animations.md)). Po przekroczeniu budżetu animacja jest ucinana (traci ogon).
- Czasy klatek: klatki ≤ 10 ms są traktowane jak 100 ms (zachowanie przeglądarek), górny limit pojedynczej klatki to 10 s.
- Przekroczenie limitu obrazka kończy się błędem „za duży”, nie próbą dekodowania.

### Allowlista hostów
Obrazki, miniatury i emotki pobierane **automatycznie** wyłącznie z `https://*.poorchat.net` (oraz `poorchat.net`), z weryfikacją hosta (nie sufiksu tekstowego: `evilpoorchat.net` jest odrzucany). `host_allowed` jest ścisły: tylko schemat `https`, host złożony ze znaków `[a-z0-9.-]` (bez adresów IP i znaków specjalnych), port opcjonalny w zakresie 1–65535.
**Przekierowania** (301, 302, 303, 307, 308) są podążane ręcznie, maksymalnie 3 razy, a **każdy** krok przechodzi `host_allowed`; inny schemat lub host spoza listy kończy się odrzuceniem. Żądania z nagłówkiem `Authorization` (token) nie podążają za przekierowaniami wcale. Powód: ochrona adresu IP użytkownika przed autorami linków i tokenu przed wysłaniem pod obcy adres. Pozostałe linki można otworzyć ręcznie w przeglądarce.

### Błędy trwałe i przejściowe
Błędy trwałe (np. 404, nierozpoznany format, plik przekraczający limity, host spoza allowlisty) są zapamiętywane negatywnie, żeby nie ponawiać pobrania. Błędy przejściowe (timeout, błąd sieci, 5xx, 429) są ponawiane z backoffem: po 1. błędzie po 30 s, po 2. po 2 min, po 3. kolejnym błędzie przejściowym wpis staje się trwały. Wygaśnięcie backoffu wybudza pętlę UI i wywołuje ponowienie bez czekania na inne zdarzenie.

### Kolejka zadań
Pula 4 wątków (`IMAGE_WORKERS`) ma priorytety `Visible` > `Background`. Kolejka `Background` ma limit **256** zadań (`DEFAULT_MAX_BACKGROUND`); najstarsze są odrzucane (`Visible` nigdy), a UI dostaje `ImageReady::Dropped` i zwalnia zarezerwowany zasób, żeby mógł zostać zgłoszony ponownie.

### Sieć IRC
Połączenie TLS: DNS z limitem 10 s, 5 s na adres i 20 s łącznie na DNS i próby TCP, handshake TLS z limitem 10 s zakończony przed pierwszym zapisem do gniazda. Rejestracja (do `Ready`) ma limit 30 s, brak odpowiedzi po logowaniu — 5 s. Log IRC rotuje się do `<plik>.1` po przekroczeniu 10 MiB.

### Formaty i zależności
- Do dekodera dochodzą formaty **BMP, ICO i TIFF** (obok PNG, JPEG, GIF, WebP). Koszt: większa powierzchnia ataku (więcej kodu parsującego z crate `image`), zmniejszana limitami dekodera i allowlistą hostów. Jeśli koszt przeważy, formaty można wyłączyć bez zmiany reszty decyzji.
- Nowe **bezpośrednie** zależności dodane w ramach poprawek PR #1 (obie były już tranzytywnie w `Cargo.lock`, więc nie zwiększają drzewa zależności):
  - `unicode-segmentation` — podział tekstu na klastry grafemów przy zawijaniu i edycji;
  - `libc` pod `cfg(unix)` — odczyt odpowiedzi terminala (`ReportCellSize` iTerm2) przez `poll` na stdin z limitem czasu.
- Wymagany Rust: `rust-version = "1.88"`.

## Konsekwencje
- Obrazki spoza `*.poorchat.net` nie są wyświetlane inline; klient pokazuje link.
- Liczby w tym ADR uzgodniono z kodem (po poprawkach z code review); `docs/architecture.md` je powtarza. Zmiana stałych w kodzie wymaga aktualizacji obu dokumentów.
- Nie zmienia budżetów animacji z [ADR-0008](0008-animations.md); uzupełnia je limitami dekodera i polityką cache.
- Sprzątanie plików `*.tmp` po przerwanym zapisie jest wykonywane przy przycinaniu cache (próg 1 godzina), więc działa także po awarii procesu; to zachowanie ma test jednostkowy, nie było sprawdzane na żywo.
