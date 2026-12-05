# 04 — Obrazki i załączniki

**Status:** w toku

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
Źródła: analiza bundla `app.8c98a135.js` klienta WWW (2026-12-05, `cache/webclient/`, poza repo) oraz podsłuch IRC z 2026-12-05.

- **Wysyłanie (pytanie 4):** dwa kroki, wymaga tokenu sesji WWW:
  `POST https://poorchat.net/api/v2/channels/<id>/attachments {name,type,size}` → `{id,name,type,url,token,upload_id}`,
  potem `PUT <url>` z `X-Upload-Token`, na koniec `@label=…;+attachments=<JSON> PRIVMSG`. Limity klienta: 3 pliki, 2 MB (subskrybent 50 MB). Prefiks `SPOILER_` = spoiler.
- **Odbiór:** znacznik `poorchat.net/attachment` albo późniejsza komenda `ATTACHMENT #k :<json>` z `msgid`.
- **Osadzenia (pytanie 5):** podglądy generuje serwer (`EMBED`); typy `image_grid, gifv, video, audio, image, iframe, file, message, link`;
  pola m.in. `url, image[], video[], title, description, provider, signed_url`. Tryb kanału `e` je wyłącza, tekst w `<…>` nie dostaje podglądu.
- Do sprawdzenia: schemat JSON w podsłuchu, miniatury na CDN (`curl -I`).

## Wpływ na ADR
ADR-0003 (rozmiary miniatur w komórkach terminala).
