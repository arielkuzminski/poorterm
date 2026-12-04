# 04 — Obrazki i załączniki

**Status:** szkielet

## Cel
Wyświetlanie miniatur załączników i obrazków z linków oraz ewentualne wysyłanie załączników.

## Fakty potwierdzone (2026-12-04)
- Załączniki leżą pod `https://cdn.poorchat.net/attachments/<id>/<uuid>/image.png`.
  `<id>` to prawdopodobnie identyfikator kanału (dla `#pancernik`: `24`).
- W IRC załącznik przychodzi jako sam adres w treści wiadomości.
- Serwer ogłasza CAP `poorchat.net/attachment` i `poorchat.net/embed`.

## Pytania otwarte
1. Co dodaje CAP `poorchat.net/attachment`: znacznik z typem, rozmiarem, wymiarami?
2. Czy CDN udostępnia miniatury (parametr rozmiaru), czy trzeba pobierać oryginał i skalować?
3. Jakie typy plików są dozwolone (obrazki, GIF, wideo)?
4. Jak klient WWW wysyła załącznik (upload HTTP → adres w wiadomości?) i czy wymaga to sesji WWW?
5. Czy obrazki z zewnętrznych linków (imgur, itp.) klient WWW też rozwija w podgląd?

## Metoda badania
- Podsłuch z `poorchat.net/attachment` i `poorchat.net/embed`.
- Przykładowe adresy od użytkownika ([zadanie 2](../user-todo.md)).
- `curl -I` na adresy CDN: nagłówki, rozmiary, obsługa parametrów.

## Kryterium zakończenia
Wiadomo, jak rozpoznać załącznik, skąd wziąć miniaturę i czy wysyłanie jest w zasięgu.

## Wyniki
_Puste._

## Wpływ na ADR
ADR-0003 (rozmiary miniatur w komórkach terminala).
