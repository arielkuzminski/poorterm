# 04 — Obrazki i załączniki

**Status:** zakończony (2026-12-05, z pytaniami otwartymi niżej)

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
- Do sprawdzenia: miniatury na CDN (`curl -I`).

### Schematy (REA + bezpośredni odczyt bundla, sprawdzone na 22 znacznikach i 14 ramkach `EMBED` z podsłuchu)
- **Znacznik `poorchat.net/attachment`** na `PRIVMSG` = tablica JSON. Element:
  `{id, type: image|video|file, name, size, url, image?[{url,signed_url,width,height,type}], video?[{url,type}]}`.
  Komenda `ATTACHMENT #k :<obiekt>` (z `msgid`) dopisuje jeden element do istniejącej wiadomości.
- Załączniki rysuje ten sam komponent co osadzenia (`Embed`), więc schemat jest wspólny.
- **Wysyłanie, krok 3:** element tablicy `+attachments` = `{id, name, type, upload_id, token, parts:[<ciało odpowiedzi na PUT>]}`.
  Kształt `parts` nie wynika z kodu (pewność średnia) — do sprawdzenia przy pierwszym wysłaniu, na zgodę użytkownika.
- **`EMBED`:** `@msgid=<id wiadomości> :serwer EMBED #k :<json>`; dopisuje do `embeds[]` wiadomości o tym `msgid`, może przyjść w `batch`.
  Pola: `type, url, title, description, provider, color` (kolor paska), `image[]`, `video[]`, `audio[]`, `iframe[{url,width,height}]`,
  `player[{url}]`, `large_image`, `name`, `size`. Pola `card` i `_video` są w ramkach, ale klient ich nie używa.
- **`image_grid` składa klient**, nie serwer: kolejne osadzenia `image` łączy w siatkę (`groupEmbeds`).
- **Typ `message`** = cytat innej wiadomości: `{type, url, message_id, message:{…format historii…}}`.
- **Spoiler:** nazwa pliku z prefiksem `SPOILER_` albo adres w tekście w kolorze IRC `14,14`. Terminal: zamiast miniatury pokazać „[spoiler]”.

### Test na żywo na `#pancernik3` (2026-12-05)
- Załącznik przychodzi jako `PRIVMSG` z **pustą treścią** i znacznikiem `poorchat.net/attachment`. Liczba w ścieżce CDN to **id kanału** (`#pancernik3` = 36) — potwierdzone.
- **Obrazek (pytanie 2 — miniatury):** `url` (`cdn.poorchat.net`) = oryginał (1102×520, 850 kB); `image[0].signed_url`
  (`attachments.poorchat.net`) = **gotowy pomniejszony podgląd** 704×332 (486 kB, `Cache-Control: public, max-age=31536000`),
  a `width`/`height` w znaczniku opisują podgląd. poorterm pobiera `signed_url`.
- **Plik inny niż obrazek** (MIDI): `type: "file"`, tylko `{id, name, size, url}`, bez `image[]`; CDN zwraca `audio/mid`.
  W terminalu: „📎 nazwa (rozmiar)” z otwarciem w przeglądarce.

### Pytania otwarte po M0
Nie blokują M1; wracamy do nich w podanym etapie.
- Kształt `parts` przy wysyłaniu załącznika — sprawdzić przy pierwszym wysłaniu, jeśli wysyłanie wejdzie w zakres.

## Wpływ na ADR
ADR-0003 (rozmiary miniatur w komórkach terminala).
