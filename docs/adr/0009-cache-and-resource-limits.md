# ADR-0009: Polityka cache dyskowego i limitów zasobów

- **Status:** Proposed
- **Data:** 2026-12-11
- **Powiązany research:** [03 — emotki](../research/03-emotes.md), [04 — obrazki i załączniki](../research/04-images-and-attachments.md), [ADR-0002](0002-language-and-tui-stack.md), [ADR-0006](0006-emote-asset-source.md), [ADR-0008](0008-animations.md)

## Kontekst
Klient pobiera i dekoduje zasoby pochodzące częściowo od obcych użytkowników czatu (adresy obrazków, załączniki, animacje). [ADR-0006](0006-emote-asset-source.md) ustalił źródło emotek, [ADR-0008](0008-animations.md) — odtwarzanie animacji z budżetami pamięci, a [ADR-0002](0002-language-and-tui-stack.md) — stos (`ureq`, `image`, `rustls`). Żaden z nich nie rozstrzyga:
- ile i jak długo zasoby leżą na dysku,
- jakie limity chronią RAM i CPU przed złośliwymi lub zepsutymi plikami,
- skąd wolno automatycznie pobierać obrazki (pobranie z dowolnego hosta ujawnia adres IP użytkownika autorowi linku),
- jak traktować błędy pobierania.

Kod w PR #1 realizuje część tych zasad (cache 100 MiB, `MAX_DIM`, `MAX_ALLOC`, allowlista hostów), a część jest w trakcie poprawy po code review; ten ADR zbiera je jako decyzję do zaakceptowania. Liczby są **docelowe**, szczegóły może doprecyzować implementacja.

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
Propozycja: **opcja 2**, w pięciu częściach.

### Cache dyskowy
- Katalog `~/.cache/poorterm/` (XDG), docelowy limit **100 MiB** z okresowym przycinaniem (usuwanie najstarszych) i sprzątaniem plików tymczasowych po przerwanych zapisach.
- Zapis atomowy (plik tymczasowy + zmiana nazwy).
- Wpis jest dopasowywany po **pełnym URL** (a nie po samej nazwie pliku), żeby różne zasoby nie kolidowały.

### Limity dekodera
Docelowo: maksymalny wymiar obrazka (`MAX_DIM`, obecnie 4096 px), limit alokacji dekodera (`MAX_ALLOC`, obecnie 64 MiB), limit liczby klatek (surowych i zakodowanych — por. [ADR-0008](0008-animations.md)) oraz budżet animacji w megapikselach (suma pikseli klatek jednej animacji). Przekroczenie limitu kończy się błędem „za duży”, nie próbą dekodowania.

### Allowlista hostów
Obrazki, miniatury i emotki pobierane **automatycznie** wyłącznie z `https://*.poorchat.net` (oraz `poorchat.net`), z weryfikacją hosta (nie sufiksu tekstowego: `evilpoorchat.net` jest odrzucany). **Przekierowania są podążane tylko wtedy, gdy cel też leży w allowliście.** Powód: ochrona adresu IP użytkownika przed autorami linków. Pozostałe linki można otworzyć ręcznie w przeglądarce.

### Błędy trwałe i przejściowe
Błędy trwałe (np. 404, nierozpoznany format, plik przekraczający limity) są zapamiętywane negatywnie, żeby nie ponawiać pobrania. Błędy przejściowe (timeout, błąd sieci, 5xx) są ponawiane z narastającym opóźnieniem (backoff) i nie zapisują wpisu negatywnego na stałe.

### Formaty i zależności
- Do dekodera dochodzą formaty **BMP, ICO i TIFF** (obok PNG, JPEG, GIF, WebP). Koszt: większa powierzchnia ataku (więcej kodu parsującego z crate `image`), zmniejszana limitami dekodera i allowlistą hostów. Jeśli koszt przeważy, formaty można wyłączyć bez zmiany reszty decyzji.
- Nowa **bezpośrednia** zależność (dodawana w ramach poprawek PR #1) `unicode-segmentation` (do podziału tekstu na klastry grafemów przy zawijaniu i edycji). Jest już tranzytywnie w `Cargo.lock`, więc nie zwiększa drzewa zależności.

## Konsekwencje
- Obrazki spoza `*.poorchat.net` nie są wyświetlane inline; klient pokazuje link.
- Po akceptacji trzeba uzgodnić z kodem dokładne liczby (limit cache, `MAX_DIM`, `MAX_ALLOC`, liczba klatek, budżet Mpx) i zaktualizować `docs/architecture.md`.
- Nie zmienia budżetów animacji z [ADR-0008](0008-animations.md); uzupełnia je limitami dekodera i polityką cache.
- Do sprawdzenia: czy przycinanie cache i sprzątanie plików tymczasowych działa także po awarii procesu (test z przerwanym zapisem).
