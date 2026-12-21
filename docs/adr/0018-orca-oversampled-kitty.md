# ADR-0018: Kitty z nadpróbkowaniem w terminalu Orca

- **Status:** Accepted (2026-12-21)
- **Data:** 2026-12-21
- **Powiązany research:** [17 — małe emotki w terminalu Orca](../research/17-orca-terminal-images.md)

## Kontekst
W terminalu aplikacji Orca (xterm.js, Windows) emotki były o połowę za niskie. Orca podaje rozmiar komórki w pikselach CSS (7×16 przy skalowaniu ekranu 150%), poorterm skaluje do niego bitmapy, a Sixel trafia na ekran piksel w piksel. Kitty wpasowuje obraz w komórki, ale z tak małej bitmapy wychodzi rozmyty. Sonda Kitty nie przechodzi przez ConPTY, więc tryb `auto` wybierał Sixel. Orca nie podaje współczynnika skali ekranu.

## Rozważane opcje
1. **W Orce Kitty z bitmapą 2× gęstszą niż komórka CSS.**
   - Plusy: rozmiar wyznacza terminal (siatka `c×r`), więc jest poprawny przy każdym skalowaniu; ostre emotki do 200%; ta sama technika co skala Retina dla iTerm2 (ADR-0003).
   - Minusy: 4× więcej pikseli na obrazek (pamięć, przesył, wcześniejsze przejście długich animacji na pierwszą klatkę); powyżej 200% lekkie rozmycie.
2. **Sixel z bitmapą przeskalowaną o zgadnięty współczynnik ekranu.**
   - Minusy: współczynnik jest nieznany (Orca go nie zgłasza); zły domysł daje za duże albo za małe emotki.
3. **Nic nie zmieniać, w dokumentacji zalecić `--protocol=kitty`.**
   - Minusy: emotki nadal rozmyte; użytkownik musi znać obejście.

## Kryteria decyzji
- W Orce emotki mają pełną wysokość wiersza i są ostre (sprawdzenie na żywo przy skalowaniu 150%).
- Brak zmian w innych terminalach.
- Jawny wybór `--protocol=sixel` / `iterm2` / `halfblocks` jest uszanowany.

## Decyzja
**Opcja 1.**

- `src/run.rs`: `is_orca()` (`TERM_PROGRAM=Orca` i brak `WT_SESSION`: okno Windows Terminal otwarte z Orki dziedziczy `TERM_PROGRAM`, a obsługuje tylko Sixel) i `orca_kitty_cell`. Ścieżka Orki działa tylko wtedy, gdy sonda faktycznie odpowiedziała rozmiarem komórki (`Capability::CellSize(Some(_))`); bez odpowiedzi zostają półbloki. W Orce, gdy tryb to `auto` albo wybrany protokół to Kitty, `build_picker` zwraca `Picker::from_fontsize` z komórką pomnożoną przez `ORCA_OVERSAMPLE = 2` i protokołem Kitty. Cała reszta (emotki, miniatury, podgląd) liczy rozmiary w komórkach, więc proporcje i układ się nie zmieniają, rośnie tylko gęstość bitmapy.
- Miniatury i podgląd dostają `density = ORCA_OVERSAMPLE` (`EncodeTarget::{Thumb,Full}`): mały obrazek jest powiększany najwyżej 2×, żeby wypełnił blok zarezerwowany przez układ (bez tego obrazek 150×150 zajmowałby 11×5 zamiast 14×6 komórek). Budżet miniatur w pamięci (`THUMB_BUDGET`) i limit bajtów animacji miniatury rosną o `density²`, więc mieści się tyle samo miniatur i klatek co gdzie indziej.
- `Picker::from_fontsize` nie przenosi `capabilities` z sondy (np. kompresji Kitty). Orca na Windowsie ich nie zgłasza, więc nic nie tracimy.
- Emotki: przy wysokości komórki 32 px `emote_url_for_height` wybiera źródło 2x, więc ostrość wynika też z lepszego pliku źródłowego.
- Potwierdzone na żywo (2026-12-21, Orca, Windows, 150%): emotki ostre i pełnej wysokości.
- Poprawki po przeglądzie kodu: wykluczenie Windows Terminal (`WT_SESSION`), warunek odpowiedzi sondy, wypełnianie bloku miniatur i skalowanie budżetów.

## Konsekwencje
- Ułatwia: poorterm działa w Orce bez ręcznych przełączników.
- Utrudnia: obrazki w Orce zajmują 4× więcej pamięci (budżety skalowane o `density²`, więc pamięć procesu rośnie do 4× przy pełnym buforze); limit bajtów animowanej emotki nie jest skalowany, więc długie animowane emotki wcześniej spadają do pierwszej klatki (ADR-0009).
- Trzeba: obserwować animacje i miniatury w Orce; sprawdzić Orkę na macOS/Linuksie, gdzie Kitty może przechodzić sondę bez ConPTY.
