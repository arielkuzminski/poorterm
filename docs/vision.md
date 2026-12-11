# Wizja

## Problem
Czat Poorchat (`#pancernik`) w przeglądarce wymaga otwartego Chrome, co na laptopie z WSL
zjada RAM. Zwykły klient IRC (`irssi`) działa i jest lekki, ale gubi większość tego, co czyni
Poorchat wygodnym: emotki widać jako tekst, obrazki jako linki, odpowiedzi tracą cytat,
a odznak, kolorów, ankiet i przypiętych wiadomości nie ma wcale.

## Cele
1. Czytanie i pisanie na kanałach Poorchata w terminalu, z automatycznym logowaniem.
2. Odpowiedzi z cytatem: wyświetlanie i wysyłanie.
3. Emotki jako obrazki w linii tekstu.
4. Miniatury obrazków i załączników w czacie.
5. Kolory nicków, odznaki i subskrypcje jak w przeglądarce.
6. Ankiety, przypięte wiadomości i komunikaty moderacji, przynajmniej w trybie tekstowym.
7. Filmy i streamy otwierane jednym klawiszem w zewnętrznym odtwarzaczu.

## Nie-cele
- Odtwarzanie wideo w terminalu.
- Obsługa innych sieci IRC niż Poorchat.
- Funkcje moderatorskie poza tym, co widzi zwykły użytkownik.
- Pełna zgodność wizualna z klientem WWW.

## Ograniczenia
- **Środowiska:** macOS (Ghostty, Kitty, WezTerm, iTerm2, Terminal.app), Linux (Kitty, Ghostty, WezTerm, foot, półbloki) oraz WSL2 + Windows Terminal ≥ 1.22 (Sixel). Automatyczny wybór protokołu graficznego z bezpiecznym fallbackiem do półbloków Unicode ([ADR-0007](adr/0007-cross-platform-macos-linux.md)). W WSL2: `TERM=xterm-256color`.
- **Budżet RAM:** docelowo < 50 MB razem z pamięcią podręczną obrazków (polityka cache: [ADR-0009](adr/0009-cache-and-resource-limits.md), *Proposed*).
- **Historia tylko przez REST:** Poorchat nie ogłasza CAP `chathistory`, ale API klienta WWW zwraca
  ostatnie 50 wiadomości kanału bez logowania, a starsze strony po zalogowaniu (research 09).
- **Protokół częściowo niestandardowy:** rozszerzenia `poorchat.net/*` nie mają publicznej
  dokumentacji, trzeba je odtworzyć z ruchu i z klienta WWW.

## Kryterium sukcesu
Użytkownik przez tydzień korzysta z czatu wyłącznie w poorterm i nie musi otwierać
przeglądarki, poza filmami i ewentualnie wysyłaniem załączników.
