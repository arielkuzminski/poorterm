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

- `src/run.rs`: `is_orca()` (`TERM_PROGRAM=Orca`) i `orca_kitty_cell`. W Orce, gdy tryb to `auto` albo wybrany protokół to Kitty, `build_picker` zwraca `Picker::from_fontsize` z komórką pomnożoną przez `ORCA_OVERSAMPLE = 2` i protokołem Kitty. Cała reszta (emotki, miniatury, podgląd) liczy rozmiary w komórkach, więc proporcje i układ się nie zmieniają, rośnie tylko gęstość bitmapy.
- Potwierdzone na żywo (2026-12-21, Orca, Windows, 150%): emotki ostre i pełnej wysokości.

## Konsekwencje
- Ułatwia: poorterm działa w Orce bez ręcznych przełączników.
- Utrudnia: obrazki w Orce zajmują 4× więcej pamięci; długie animacje wcześniej spadają do pierwszej klatki (limity z ADR-0009).
- Trzeba: obserwować animacje i miniatury w Orce; sprawdzić Orkę na macOS/Linuksie, gdzie Kitty może przechodzić sondę bez ConPTY.
