# ADR-0006: Źródło emotek

- **Status:** Accepted (2026-12-05)
- **Data:** 2026-12-04
- **Aktualizacja:** 2026-12-05 (decyzja zaakceptowana przez użytkownika)
- **Powiązany research:** [03 — emotki](../research/03-emotes.md), [08 — grafika w terminalu](../research/08-terminal-graphics.md)

## Kontekst
Serwer IRC przesyła emotki jako tekst (np. `ChairStare`); obrazki trzeba pobrać osobno.

Co ustalił research 03:
- **Endpointy są publiczne, bez logowania:** lista globalna `GET https://poorchat.net/api/emoticons` (158 emotek)
  i kanałowa `GET https://poorchat.net/api/channels/<id>/emoticons` (`#pancernik`, id 24: 66). Pola: `channel_id`, `name`, `file`,
  `subscribers_only`, `created_at`.
- **Obrazki:** `https://static.poorchat.net/emoticons/<file>/{1x,2x,3x,4x}`, PNG, kwadratowe 28/56/112/112 px (3x = 4x).
  Adres bez skali zwraca HTML z kodem 200 — trzeba sprawdzać typ odpowiedzi.
- **Animacje:** 258 z 542 pobranych emotek to APNG (od 2 do 170 klatek); w zestawie globalnym i `#pancernik` 62 z 224 ważą 19,4 MiB z 22 MiB (4x).
- **Emotki są per kanał i kanałowa wygrywa z globalną:** `#biedaczattv` (id 20) ma 318 własnych emotek, 36 z nich ma te same nazwy
  co globalne albo z `#pancernik`, ale inne obrazki. Zestaw kanału = globalne + kanałowe, przy kolizji nazw kanałowa.
- **Zmiany na żywo:** `EMOTICON #k <akcja> :<json>` dodaje, nadpisuje albo (`remove`) usuwa emotkę kanału.
- **Cache HTTP:** brak `Cache-Control`, ale jest `ETag` i `Last-Modified`; `If-None-Match` daje 304. Daty plików 2016–2024 — zestaw zmienia się rzadko.
- **Rozpoznawanie w tekście:** najdłuższa nazwa wygrywa, wielkość liter ma znaczenie, przed i po emotce nie może być litera ani cyfra, nie w bloku kodu.
- `scripts/fetch_emotes.py` pobrał już 542 emotki (4x) do `assets/emotes/<sekcja>/` z `manifest.json`; drugie uruchomienie pomija wszystko dzięki 304.

## Rozważane opcje
1. **Lokalna kopia pobrana skryptem** (`scripts/fetch_emotes.py` → `assets/emotes/` + `manifest.json`), odświeżana ręcznie.
   Plusy: start bez sieci, skrypt już istnieje. Minusy: lista kanałów zaszyta w skrypcie — wejście na nowy kanał wymaga ręcznego
   pobrania; zmiany `EMOTICON` i nowe emotki niewidoczne do następnego uruchomienia skryptu; 22 MiB+ na dysku, także dla nieużywanych emotek.
2. **Pobieranie na żądanie** z API, z pamięcią podręczną na dysku. Plusy: zawsze aktualne. Minusy: bez listy nie da się rozpoznać emotki
   w tekście ani podpowiadać nazw (`Tab`), więc „na żądanie” i tak wymaga listy z góry.
3. **Hybryda:** listy z API przy starcie i przy wejściu na kanał (z `ETag`/304 i zapisem na dysk), obrazki pobierane leniwie
   przy pierwszym wyświetleniu, z pamięcią podręczną na dysku. Plusy: aktualne listy, mały koszt startu (dwa małe JSON-y albo 304),
   na dysk trafia tylko to, co widać na czacie. Minusy: pierwsze wystąpienie emotki rysuje się z opóźnieniem (najpierw tekst, potem obrazek);
   więcej kodu (kolejka pobrań, cache).

## Kryteria decyzji
- Czy istnieje publiczny endpoint z listą emotek (research 03) — **tak, oba bez logowania**.
- Jak często zmienia się zestaw emotek — **rzadko (daty 2016–2024), ale są zmiany na żywo (`EMOTICON`) i zestawy per kanał**.
- Czas startu klienta i zużycie dysku.

## Decyzja
**Decyzja (zaakceptowana 2026-12-05):** opcja 3 — **hybryda**: listy z API, obrazki leniwie, pamięć podręczna na dysku z `ETag`.

- Przy starcie: lista globalna, przy wejściu na kanał: lista kanału (`/api/channels?name=<nazwa>` → id → `/emoticons`).
  Odpowiedzi zapisane w `~/.cache/poorterm/emotes/` i odświeżane warunkowo (`If-None-Match`); bez sieci — ostatnia zapisana lista.
- Zestaw kanału = globalne + kanałowe, **kanałowa wygrywa** przy tej samej nazwie; komenda `EMOTICON` zmienia zestaw kanału w pamięci.
- **Uzupełnienie użytkownika przy akceptacji:** przy wejściu na kanał klient **pobiera w tle cały zestaw emotek kanału i globalnych**
  (w używanej skali, z limitem równoległości i warunkowo przez `ETag`/304), żeby emotki były od razu, a nie dopiero po pierwszym wystąpieniu.
  Pobieranie leniwe zostaje jako zapas dla emotek dodanych na żywo (`EMOTICON`) i gdy pobieranie w tle jeszcze trwa.
- Obrazek pobierany przy pierwszym wystąpieniu w widocznej wiadomości (albo w podpowiedziach), zapisany jako
  `~/.cache/poorterm/emotes/img/<file>/<skala>` z `ETag`; dopóki go nie ma, wyświetlany jest tekst nazwy.
- Skala do pobierania zależy od wysokości emotki (decyzja UX w M3, ADR-0003): przy komórce 10×20 px 1 wiersz → `1x` (28 px, pomniejszone),
  2 wiersze → `2x` (56 px).

Uzasadnienie względem kryteriów:
- Endpointy są publiczne, więc nie ma powodu utrzymywać ręcznie odświeżanej kopii (opcja 1) — a zestawy per kanał i `EMOTICON`
  i tak by ją szybko zdezaktualizowały.
- Start: dwa małe zapytania JSON, przy niezmienionym zestawie 304; listy z dysku pozwalają wystartować offline.
- Dysk (przed uzupełnieniem o pobieranie w tle): zamiast całego zestawu 4x (22 MiB dla dwóch kanałów, więcej z `#biedaczattv`) tylko emotki, które faktycznie pojawiły się na czacie, w jednej skali.

## Konsekwencje
- **M1:** klient REST z obsługą `ETag`/304 (wspólny z historią z research 09); id kanału z `/api/channels?name=` (potrzebne też do historii i CDN).
- **M3:**
  - moduł emotek: zestaw per kanał, rozpoznawanie w tekście według reguł z research 03 (najdłuższa nazwa, wielkość liter, granice słowa,
    pomijanie bloków kodu), dopełnianie nazw klawiszem `Tab` z zestawu bieżącego kanału;
  - kolejka pobrań z limitem równoległości (np. 4), sprawdzanie `Content-Type` (adres bez skali zwraca HTML z kodem 200);
  - pamięć RAM: dekodowane są tylko emotki widoczne na ekranie, z limitem (LRU), żeby zmieścić się w < 50 MB;
  - APNG w M3 rysowane jako pierwsza klatka; animacja — M4.
- **M4:** animacje APNG (do 170 klatek) wymagają osobnego budżetu pamięci i decyzji o częstotliwości odświeżania.
- `scripts/fetch_emotes.py` i `assets/emotes/` zostają narzędziem researchu i testów (np. do sprawdzania RAM z 224 emotkami), nie są źródłem dla klienta.
- Emotki `subscribers_only`: na razie żadna w `#pancernik` nie jest tak oznaczona; zasady ich widoczności do ustalenia, gdy się pojawią.
- Emoji (`:shortcode:`, `static.poorchat.net/twemoji/svg/…`) to osobny temat — wymagają rasteryzacji SVG, poza tym ADR.
