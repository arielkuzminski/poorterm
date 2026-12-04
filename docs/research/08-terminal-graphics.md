# 08 — Grafika w terminalu

**Status:** szkielet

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
_Puste._

## Wpływ na ADR
ADR-0002 i ADR-0003.
