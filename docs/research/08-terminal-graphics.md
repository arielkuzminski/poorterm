# 08 — Grafika w terminalu

**Status:** zakończony

## Cel
Sprawdzić w praktyce, jak rysować emotki i miniatury w Windows Terminal z WSL i co to kosztuje.

## Fakty potwierdzone (2026-12-04)
- Windows Terminal 1.25.3131.0, sesja z `WT_SESSION`, `TERM=xterm-256color`.
- Sixel jest obsługiwany od Windows Terminal 1.22.
- Brak protokołów Kitty i iTerm2.

## Pytania otwarte
1. Czy WT odpowiada na `DA1` z atrybutem `4` (Sixel)? Jak wykryć wsparcie automatycznie?
2. Rozmiar komórki w pikselach (`CSI 16 t`), czyli ile pikseli ma emotka w 1 i 2 wierszach.
3. Jak WT zachowuje się przy przewijaniu z obrazkami Sixel: czy obrazki się przesuwają, znikają, zostawiają ślady?
4. Czy można rysować Sixel w środku wiersza tekstu (emotka między słowami)?
5. Wydajność: ile emotek na ekranie przed widocznym spowolnieniem?
6. Jak `ratatui-image` i `tcell` (senpai) radzą sobie z tym w praktyce?
7. Czy przez `tmux`/`screen` Sixel przechodzi (na przyszłość)?

## Metoda badania
- Mały skrypt testowy (`img2sixel` z pakietu `libsixel-bin`) rysujący obrazek w różnych miejscach.
- Prototypy w `ratatui-image` i w Go: lista 100 wierszy z emotkami, przewijanie, pomiar RAM i CPU.

## Kryterium zakończenia
Odpowiedzi na pytania 1–6 z zrzutami ekranu i pomiarami, rekomendacja dla ADR-0002 i ADR-0003.

## Wyniki
### Sonda v1 (`scripts/term_probe.sh`, WT 1.25, 2026-12-05)
- **Pytanie 1:** DA1 = `ESC[?61;4;6;7;14;21;22;23;24;28;32;42;52c` — atrybut `4` jest, więc Sixel da się wykryć automatycznie.
- **Pytanie 2:** `CSI 16 t` → komórka **10×20 px** (szer.×wys.); okno 1200×600 px = 120×30 znaków.
  Emotka na 1 wiersz = 20×20 px = 2 kolumny; na 2 wiersze = 40×40 px = 4 kolumny.
- **Pytanie 4 (ważne):** po narysowaniu obrazka WT **nie przesuwa kursora** — zostaje on w kolumnie początku
  obrazka, w jego ostatnim wierszu. **Tekst wypisany w komórkach obrazka zamazuje go.**
  Renderer musi po każdej emotce przesunąć kursor (`CSI n C`) o jej szerokość w kolumnach i rezerwować te komórki w buforze ekranu.
- **Pytanie 5:** 200 małych obrazków wysłanych w 24 ms — przepustowość nie jest problemem.

### Sonda v2 (2026-12-05, okno 156×41)
- **Emotki w linii tekstu działają** po przesunięciu kursora o szerokość obrazka (`CSI n C`): pojedyncze, dwie obok siebie
  i emotka 2-wierszowa; następna linia nie nachodzi na obrazek.
- **Czyszczenie:** nadpisanie komórek obrazka spacjami usuwa go — TUI może czyścić obrazki zwykłym tekstem.
- **Pytanie 3 (przewijanie):** obrazki przesuwają się razem z tekstem przy przewijaniu historii okna, bez śladów.
- **Pytanie 5:** 200 emotek 20×20 rysuje się płynnie; 362 ms to narzut `bash` (podproces na emotkę), nie terminala.
- Emotka 1-wierszowa ma dokładnie wysokość komórki, więc emotki w sąsiednich liniach stykają się w pionie —
  do rozważenia 1–2 px marginesu (np. obrazek 18 px w komórce 20 px).

### Prawdziwe emotki przez `img2sixel` 1.10.3 (2026-12-05, `cache/screens/emote-demo.png`)
- 20 px (1 wiersz): emotki rozpoznawalne, ale małe; 40 px (2 wiersze): wyraźnie czytelniejsze — wybór wysokości to decyzja UX dla M3.
- Kilka emotek 2-wierszowych z rzędu układa się „schodkami”: po obrazku na R wierszy kursor jest w jego ostatnim wierszu,
  więc przed następną emotką trzeba cofnąć go o R−1 wierszy (`CSI n A`) albo trzymać tekst w dolnym wierszu.
- Przezroczystość PNG jest spłaszczana do czarnego tła; na ciemnym motywie prawie niewidoczne.

### Prototyp `prototypes/sixel-scroll` (Rust, 2026-12-05) — pytanie 6
- Stos: `ratatui` 0.30.2, `ratatui-image` 12.0.0 (bez `chafa`, koder `icy_sixel` 0.5.1), `crossterm` 0.29, `image` 0.25.
- `Picker::from_query_stdio()` sam wykrywa w WT Sixel i komórkę 10×20 w 1–2 ms.
- Emotka w linii: własny widget (`ChatView`, ok. 40 linii) na gotowym `Image` w prostokącie 2×1; obrazek 18×18 px wyśrodkowany
  w 20×18 (2 px marginesu). Backend sam przesuwa kursor za obrazek — ręczne `CSI n C` niepotrzebne.
- **Przewijanie listy w TUI bez artefaktów:** zrzuty przed przewinięciem i po powrocie są identyczne piksel w piksel
  w obszarze wiadomości (sprawdzone niezależnie porównaniem pikseli; różnią się tylko pasek tytułu i stanu).
  To samo przy szybkim przewijaniu (klatka co 5 ms) i w trybie pełnego przerysowania.
- **RAM:** szczyt (VmHWM) 6,3–6,6 MB z 50 emotkami i 100 wiadomościami; 8,5 MB z 224 emotkami i 1000 wiadomości. Kryterium < 50 MB spełnione.
- **Czas klatki:** średnio 2,6–6,7 ms, maks. ~13 ms. Ruch ok. 110 KB na klatkę przewijania (każda emotka wysyłana ponownie) —
  ewentualna optymalizacja: obszary przewijania terminala (SU/SD).
- Animowane emotki z pustą pierwszą klatką (np. `WitamCza`) wyglądają jak puste miejsce — klient musi wybierać reprezentatywną klatkę albo animować (M4).
- Niezbadane: zmiana rozmiaru okna, `tmux` (pytanie 7, na przyszłość), fallback półblokami w praktyce.

### Spike v1 (2026-12-05)
Prototyp `prototypes/thumb-spike` (do wyrzucenia): 60 wiadomości, co piąta z miniaturą 26×6 komórek
(karta 260×120 px z dwóch emotek `pancernik`, kolorowy pasek po lewej — jeden kolor na wiersz komórek — i białe linie
na górnej i dolnej krawędzi; obok etykiety wierszy w tych samych kolorach). Zrzuty w `cache/screens/spike-*.png`,
pomiary w `cache/thumb-spike-metrics.txt`. Okno testowe miało 120×30 komórek; WT zgłasza komórkę 10×20 px,
na ekranie (skalowanie DPI) 12×23 px. Położenie pasków mierzone skryptem na pikselach zrzutu.

- **(a) `SlicedImage` z ujemnym `SignedPosition`:** rysuje przyciętą miniaturę **bez pasków, śmieci i przewijania ekranu**,
  także przy dolnej krawędzi (nic nie wchodzi na pasek stanu). Nie jest jednak co do piksela: biblioteka tnie obraz
  pasami Sixel po 6 px, a pominięcie K wierszy to `ceil(20·K/6)` pasów. Przy K = 3 (60 px, wspólna wielokrotność 20 i 6)
  obraz leży dokładnie na siatce (`spike-clip-top-3`); przy K = 1 i 4 treść jest **o 4 px za wysoko**, przy K = 2 i 5 — o 2 px
  (`spike-clip-top-1`, `spike-clip-top-5`), a pod obrazkiem zostaje tyle samo pustego pasa. Przycięcie od dołu
  (`spike-clip-bottom-2`) zachowuje górę na siatce i gubi 2–4 px ostatniego widocznego wiersza.
  Wysokość karty nie ma tu znaczenia (120 px = 20 pasów, już wielokrotność 6); przesunięcie zależy od liczby ukrytych wierszy.
  Wariant dokładny — własne przycięcie obrazka do widocznych wierszy i osobne kodowanie z pamięcią podręczną
  `(miniatura, skip, drop)` — leży na siatce co do piksela (`spike-crop-top-1`) i kosztuje ok. 1,5 ms na wariant
  (53 warianty w 82 ms), ruch na klatkę bez zmian.
  **Wniosek:** `SlicedImage` nadaje się do v1; skok 2–4 px widać tylko, gdy miniatura wychodzi górą poza listę. Ramka zamiast
  przyciętej miniatury niepotrzebna. Gdyby skok przeszkadzał — przejść na przycinanie z pamięcią podręczną (≤ 11 wariantów na miniaturę).
- **(b) `Send`:** asercje w czasie kompilacji przechodzą: `Picker` jest `Send + Sync + Clone`, `SlicedProtocol` jest `Send`,
  `Protocol` jest `Send + Sync`. Spike koduje wszystkie miniatury w wątku `encoder` (klon `Picker` do wątku, wynik kanałem `mpsc`):
  12 miniatur w 83–105 ms (z dekodowaniem PNG i składaniem karty). Zakodowana miniatura 260×120: 19–62 kB, średnio ok. 43 kB.
- **(c) `Resize`:** wystarcza `terminal.clear()` + nowy układ + korekta przewinięcia. Symulacja (`--shrink-after-ms`, rysowanie w połowie
  szerokości i wysokości, ta sama funkcja co przy zdarzeniu `Resize`) jest czysta **z `clear()` i bez niego**
  (`spike-shrink`, `spike-shrink-noclear`): komórki, które w poprzedniej klatce były `Skip` pod obrazkiem, różnią się od nowych
  (`diff_option` wchodzi do porównania komórek), więc ratatui nadpisuje je spacjami i stare obrazki znikają.
  **Prawdziwa zmiana rozmiaru okna WT jest możliwa z zewnątrz** (`SetWindowPos`, `prototypes/thumb-spike/wt_resize.ps1`):
  120×30 → 58×16, przyszło `Event::Resize`, po tej samej ścieżce ekran czysty (`spike-real-resize`); klatka 63–69 kB.
  Uwagi dla klienta: ratatui i tak czyści ekran w `autoresize` przy zmianie rozmiaru; przewinięcie trzeba kotwiczyć do wiadomości,
  a nie do liczby wierszy od dołu; przy szerokości mniejszej niż miniatura `SlicedImage` z Sixel nie rysuje nic — potrzebny zastępczy napis.
- **(d) Pełnoekranowy podgląd:** karta w 4× (1040×480) dopasowana `Resize::Fit` do obszaru w ramce: kodowanie 32–37 ms
  (robić w wątku roboczym albo pokazać „ładowanie”), klatka otwarcia 300 kB, zamknięcia 153 kB (`spike-preview-open`).
  Po zamknięciu obszar czatu jest identyczny z zrzutem bez podglądu (`spike-preview-closed` vs `spike-clip-top-1`) poza 6 pikselami
  na prawej krawędzi miniatur (wygładzanie przy skalowaniu) — **bez resztek**, bez dodatkowego czyszczenia (ten sam mechanizm `Skip` co w (c)).
- **(e) Znaki odznak** (`spike-badges`; kolumna ratatui i kolumna surowego `Print`):
  - Szerokość 1 i czysty glif w kolorze tekstu: `◆` U+25C6, `♦` U+2666, `●` U+25CF, `■` U+25A0, `▲` U+25B2, `♠` U+2660,
    `♣` U+2663, `♥` U+2665, `✓` U+2713, `†` U+2020, `§` U+00A7.
  - Szerokość 1, ale glif wystaje na sąsiednią komórkę: `★` U+2605, `✚` U+271A (lekko), `✦` U+2726, `☆` U+2606 (dotykają następnego znaku).
  - `⚔` U+2694 bez VS16: WT przesuwa kursor o 1, ale rysuje **kolorowe emoji na ok. 2 komórki**, bez koloru tekstu — odpada.
  - **Każdy znak z VS16 (U+FE0F) WT rysuje na 2 kolumny.** Dla `◆️ ★️ ✚️ ●️` `unicode-width` liczy 1, więc tekst za nimi
    **przesuwa się o kolumnę** — klient musi usuwać U+FE0F z odznak (i nie dodawać go). `⚔️ ♦️` mają zgodną szerokość 2, ale zajmują 2 kolumny.
  - Proponowane stałe (Task 14, `ui::badges`): ranga `†` (zielony; `q`/`o`/`h` różnią się kolorem), subskrypcja `◆` w kolorze progu,
    darczyńca `♥`, niebieska gwiazda z interfejsu WWW → `●` niebieski, ranking darczyńców → cyfra na kolorowym tle.
- **Ruch bajtów przy przewijaniu:** każda klatka wysyła ponownie wszystkie widoczne miniatury (~36 kB na miniaturę, częściowo widoczne mniej).
  Przy miniaturze w każdej wiadomości w oknie 120×30 widać najwyżej 5 miniatur: średnio 174 kB, maks. 212 kB na klatkę,
  czas klatki średnio 4,4–5,2 ms, maks. 16–18 ms (tak samo w trybie przycinania). Dla 6 miniatur (wyższe okno) szacunkowo ok. 215–250 kB na klatkę.
  Przy 3 miniaturach (co piąta wiadomość): 136 kB na klatkę. WT rysuje to płynnie; RAM (VmHWM) 12–14 MB.

## Rekomendacja
ADR-0002: Rust + `ratatui` + `ratatui-image`. ADR-0003: Sixel z automatycznym wykryciem, fallback półblokami.

## Wpływ na ADR
ADR-0002 i ADR-0003.
