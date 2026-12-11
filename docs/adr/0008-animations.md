# ADR-0008: Odtwarzanie animacji (GIF, APNG, WebP)

- **Status:** Accepted (2026-12-11)
- **Data:** 2026-12-11
- **Aktualizacja:** 2026-12-11 (decyzja zaakceptowana przez właściciela repo)
- **Powiązany research:** [03 — emotki](../research/03-emotes.md), [04 — obrazki i załączniki](../research/04-images-and-attachments.md), [08 — grafika w terminalu](../research/08-terminal-graphics.md), [ADR-0006](0006-emote-asset-source.md)

## Kontekst
W v1 animowane emotki (62 z 224 emotek na `#pancernik` to APNG, 2–170 klatek; research 03) oraz załączniki GIF/WebP były wyświetlane jako pojedyncza statyczna klatka. [ADR-0006](0006-emote-asset-source.md) odłożył odtwarzanie animacji do etapu M4 z zastrzeżeniem: *„animacje APNG (do 170 klatek) wymagają osobnego budżetu pamięci i decyzji o częstotliwości odświeżania”*.

Ograniczenia:
- **Budżet RAM** klienta to docelowo `< 50 MB` (`vision.md`); trzymanie w pamięci 170 surowych bitmap RGBA dla dużej miniatury szybko ten limit przekroczy.
- **Przepustowość terminala:** protokoły `iTerm2` (OSC 1337) i `Sixel` wysyłają zakodowane piksele przy każdej zmianie klatki; zbyt wysoki klatkaż (np. 50 FPS z GIF-ów 20 ms) zatyka potok wyjścia i podnosi zużycie CPU.
- **Pętla UI:** nie może przerysowywać ekranu w ciemno co stały interwał, gdy na ekranie nie ma żadnych widocznych animacji.

## Rozważane opcje
1. **Dekodowanie wszystkich klatek na bieżąco w wątku UI (bez cache klatek).**
   - Plusy: minimalne zużycie RAM.
   - Minusy: ponowne dekodowanie/skalowanie/kodowanie PNG lub Sixel przy każdej klatce na głównym wątku — wyraźne przycięcia UI i wysokie CPU.
2. **Wstępne zakodowanie wszystkich klatek bez limitów.**
   - Plusy: proste odtwarzanie.
   - Minusy: jeden 170-klatkowy duży GIF/APNG potrafi zająć dziesiątki MB i wysycić RAM.
3. **Strumieniowe kodowanie w `Pool` do `AnimatedProtocol` z limitem klatek, koalescencją FPS, budżetem pamięci i harmonogramem tylko dla widocznych animacji.**
   - Klatki z dekodera (`GifDecoder`, `PngDecoder::apng`, `WebPDecoder`) są skalowane i kodowane do docelowego `Protocol` po jednej w wątku `Pool` (w RAM żyje najwyżej jedna surowa bitmapa naraz).
   - **Częstotliwość odświeżania:** zbyt krótkie klatki (`< 50 ms`) są łączone z poprzednią z zachowaniem realnego czasu odtwarzania (maks. ~20 FPS); brak czasu klatki (`0 ms`) dostaje `100 ms`.
   - **Budżet pamięci:** limit `48` zakodowanych klatek (z maks. `240` surowych klatek po koalescencji), limit szacowanego rozmiaru `512 KiB` na animowaną emotkę i `4 MiB` na animowaną miniaturę/podgląd; budżet LRU miniatur w `ImageStore` podniesiony z `8 MiB` do `16 MiB`.
   - **Odświeżanie UI:** klatka wybierana jest bezstanowo z czasu od startu (`elapsed % total`), a pętla `event_loop` liczy najkrótszy czas do następnej zmiany wyłącznie dla animacji widocznych na ekranie (lub aktywnego podglądu) — gdy brak widocznych animacji, nie ma żadnych dodatkowych przerysowań.
   - Plusy: płynne animacje GIF/APNG/WebP w emotkach, miniaturach i podglądzie; niski narzut CPU i kontrolowany RAM; zero nowych zależności.
   - Minusy: bardzo długie animacje (> 48 klatek po koalescencji albo > 4 MiB) zapętlają się po osiągnięciu limitu.

## Kryteria decyzji
- Zmieścić się w budżecie RAM (`< 50 MB`) przy aktywnym kanale z wieloma animowanymi emotkami i GIF-ami.
- Brak zauważalnego obciążenia CPU i brak zbędnych przerysowań, gdy na ekranie są tylko statyczne wiadomości.
- Działanie na wszystkich obsługiwanych protokołach (`Kitty`, `Iterm2`, `Sixel`, `Halfblocks`) bez dodatkowych crate'ów.

## Decyzja
**Decyzja (zaakceptowana przez właściciela repo 2026-12-11):** opcja 3 — strumieniowe kodowanie do `AnimatedProtocol` w puli wątków `Pool` z limitem 48 klatek, koalescencją klatek `< 50 ms` (maks. ~20 FPS), budżetami pamięci (`512 KiB` / emotka, `4 MiB` / miniatura, LRU `16 MiB`) oraz przerysowywaniem wyzwalanym wyłącznie przez widoczne animacje.

## Konsekwencje
- Zamyka wymaganie M4 z [ADR-0006](0006-emote-asset-source.md) (budżet pamięci i częstotliwość odświeżania dla APNG) oraz rozszerza je spójnie na GIF i animowany WebP.
- Obrazki statyczne (PNG, JPEG, BMP, ICO, TIFF, 1-klatkowy GIF/WebP) tworzą `AnimatedProtocol` z 1 klatką (`is_animated() == false`) i nie generują żadnych dodatkowych przerysowań.
- W protokole `Iterm2` (OSC 1337) animowane GIF-y (po weryfikacji pierwszej klatki, do `256 KiB` dla emotek i `2 MiB` dla miniatur/podglądu) są przesyłane bezpośrednio, a większe GIF-y oraz animowane APNG/WebP są raz konwertowane i skalowane w `Pool` do zapętlonego GIF-a wysyłanego jako pojedynczy obiekt `Protocol::ITerm2` — iTerm2 odtwarza animację natywnie w GPU bez okresowego czyszczenia klatek (`clear_area`) i bez migotania białym placeholderem dekodera.
- W protokołach `Kitty`, `Sixel` i `Halfblocks` odtwarzanie odbywa się klatka po klatce z atomowym odświeżaniem ekranu (`BeginSynchronizedUpdate` / `EndSynchronizedUpdate`, DEC Mode 2026), a dekodowanie, skalowanie i kodowanie klatek jest wykonane raz z góry w wątku `Pool`.
- Do obserwacji w dłuższym użyciu na żywo: zużycie RAM (`VmHWM` / RSS) po godzinie na `#pancernik` z pełnym zestawem animowanych emotek i kilkoma GIF-ami w LRU.
- **Zakres weryfikacji (akceptacja nie oznacza gwarancji):** odtwarzanie sprawdzone na żywo w **iTerm2** (natywny animowany GIF) i **Terminal.app** (półbloki, emotki jako tekst) — deklaracja autora PR; poprawki po code review nie były ponownie sprawdzane na żywo. Kod `cfg(unix)` zbudowano i przetestowano na Linuksie (WSL Ubuntu-24.04). **Niezweryfikowane:** Ghostty, Kitty, WezTerm, foot i tmux — ścieżka klatka po klatce (Kitty, Sixel) działa tam tylko według analizy kodu.
- Limity zasobów dekodera animacji i polityka cache są opisane w [ADR-0009](0009-cache-and-resource-limits.md) (*Proposed*).

## Aneks (2026-12-11): stan faktyczny kodu po poprawkach z code review PR #1
Decyzja i status (*Accepted*) bez zmian; poniżej różnice między tekstem wyżej a kodem (`src/media.rs`), uzgodnione po review:
- **Klatki nie są łączone ani pomijane przy kodowaniu.** Każda klatka zachowuje własny czas; limit ~20 FPS stosuje harmonogram odświeżania (`next_change_in` nie planuje zmiany częściej niż co 50 ms), a nie koalescencja klatek. Nie ma limitu 240 surowych klatek; stała `MAX_FRAMES` = 120 dotyczy wyłącznie szukania widocznej klatki statycznej.
- **Liczba klatek zależy od rozmiaru:** budżet kosztu `szerokość × wysokość × klatki` ≤ 64 Mpx, wynik ograniczony do zakresu 2–48 klatek. Po przekroczeniu budżetu (także 512 KiB / 4 MiB) animacja jest ucinana (traci ogon), a nie błędem — por. [known-issues](../known-issues.md).
- **Czasy klatek:** opóźnienie ≤ 10 ms jest traktowane jak 100 ms (zachowanie przeglądarek), `0 ms` także; górny limit pojedynczej klatki to 10 s.
- **Budżety pamięci:** LRU miniatur 16 MiB (`THUMB_BUDGET`), LRU emotek 32 MiB.
- **iTerm2:** natywne wysłanie GIF-a do 256 KiB (emotka) i 2 MiB (miniatura/podgląd); konwersja APNG, WebP i dużych GIF-ów do GIF-a spłaszcza przezroczystość na czarne tło (ograniczenie kodera GIF; [known-issues](../known-issues.md)).
- Wzmianka „maks. 240 surowych klatek” w opcji 3 jest nieaktualna; obowiązuje powyższy opis.
