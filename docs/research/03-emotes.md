# 03 — Emotki

**Status:** zakończony (2026-12-05, z pytaniami otwartymi niżej)

## Cel
Ustalić, skąd brać listę i obrazki emotek, jakie mają formaty i rozmiary oraz jak je rozpoznawać
w treści wiadomości.

## Fakty potwierdzone (2026-12-04)
- W IRC emotka przychodzi jako zwykły tekst, np. `ChairStare`, `PogChoomp`.
- Klient WWW pokazuje emotki jako obrazki, część wygląda na animowane.
- Źródło obrazków **nieznane**. Strona `poorchat.net/channels/pancernik` pobrana bez JS
  zwraca sam napis „Poorchat”, czyli to aplikacja SPA.

## Pytania otwarte
1. Czy istnieje endpoint JSON z listą emotek (globalnych i kanałowych)? Jaki adres, czy wymaga logowania?
2. Format obrazków (PNG/GIF/WebP/AVIF), rozmiary (1x/2x/4x?).
3. Emotki kanałowe vs globalne vs subskrybenckie: kto widzi które?
4. Jak klient rozpoznaje emotkę w tekście: całe słowo? wielkość liter? znacznik od serwera?
5. Jak często zmienia się zestaw (czy trzeba odświeżać przy każdym starcie)?
6. Ile jest emotek łącznie i ile zajmują na dysku?

## Metoda badania
- Analiza adresów z `inbox/emotes.txt` i `inbox/poorchat.har` dostarczonych przez użytkownika
  ([zadanie 1](../user-todo.md)).
- Przeszukanie bundli JS klienta WWW (`emote`, `emoticon`, `cdn.poorchat.net`).
- Porównanie listy z wiadomościami z podsłuchu: jaki procent słów-emotek rozpoznajemy.

## Kryterium zakończenia
Znany adres listy emotek albo pełna lista adresów, format i reguła rozpoznawania w tekście.

## Specyfikacja skryptu pobierającego
Skrypt `scripts/fetch_emotes` powstanie po dostarczeniu adresów. Teraz ustalamy tylko kontrakt.

**Wejście:** jedno z poniższych
- `inbox/emotes.txt`: adresy obrazków, jeden na linię (puste linie i `#` pomijane), albo
- adres endpointu JSON z listą emotek, albo
- `inbox/poorchat.har`: skrypt wyciąga z niego zapytania o obrazki emotek.

**Wyjście:**
- `assets/emotes/<name>.<ext>`: nazwa emotki taka, jak pisze się ją na czacie. Jeśli nazwa
  zawiera znaki niedozwolone w nazwie pliku, trzeba je zakodować.
- `assets/emotes/manifest.json`:
  ```json
  {
    "fetched_at": "2026-12-04T10:00:00Z",
    "source": "<adres listy albo ścieżka pliku wejściowego>",
    "emotes": [
      { "name": "ChairStare", "file": "ChairStare.png", "url": "https://...",
        "content_type": "image/png", "animated": false, "width": 28, "height": 28,
        "sha256": "..." }
    ]
  }
  ```

**Zachowanie:**
- Pomija pliki o zgodnym `sha256` (ponowne uruchomienie pobiera tylko nowe i zmienione).
- Ograniczenie równoległości (np. 4 pobrania naraz) i krótka przerwa, żeby nie obciążać CDN.
- `animated` ustalane z zawartości pliku (liczba klatek GIF/WebP), nie z rozszerzenia.
- Raport na koniec: pobrane / pominięte / błędy, z listą błędnych adresów.
- Brak danych logowania w skrypcie. Jeśli endpoint wymaga sesji, wracamy do ADR-0005.

## Wyniki
Źródła: analiza bundla `app.8c98a135.js` klienta WWW (2026-12-05, `cache/webclient/`, poza repo) oraz podsłuch IRC z 2026-12-05.

- **Lista globalna:** `GET https://poorchat.net/api/emoticons` — publiczna, bez logowania, 158 emotek. Pola: `channel_id`, `name`, `file`, `subscribers_only`, `created_at`.
- **Lista kanałowa:** `GET https://poorchat.net/api/channels/<id>/emoticons` — publiczna; dla `#pancernik` (id 24) 66 emotek, żadna nie jest `subscribers_only`.
- **Obrazki:** `https://static.poorchat.net/emoticons/<file>/{1x,2x,3x,4x}`. Wszystkie PNG, kwadratowe: 1x = 28 px, 2x = 56 px, 3x = 4x = 112 px (3x i 4x identyczne bajt w bajt).
  Adres bez skali zwraca HTML aplikacji z kodem 200, więc trzeba sprawdzać typ.
- **Animacje:** 62 z 224 to **APNG** (chunk `acTL`), od 2 do 170 klatek, mediana 15. Ważą 19,4 MiB z 22 MiB całego zestawu 4x.
- **Cache serwera:** brak `Cache-Control`; jest `ETag` i `Last-Modified`, `If-None-Match` daje 304. Daty modyfikacji 2016–2024, czyli zestaw zmienia się rzadko.
- **Rozpoznawanie w tekście:** najdłuższa nazwa wygrywa, **wielkość liter ma znaczenie** (`HAhaa` ≠ `haHAA`), znak przed i po emotce nie może być literą (dowolny alfabet) ani cyfrą; nie w bloku kodu.
- **Zmiany na żywo:** komenda `EMOTICON #k <akcja> :<json>` z obiektem emotki. Akcja `remove` usuwa emotkę kanału (po polu `file`),
  każda inna dodaje albo nadpisuje; lista jest potem sortowana (najpierw `subscribers_only`, dalej po nazwie). Dotyczy tylko emotek kanału.
- **Emoji:** `:shortcode:` idzie do IRC jako tekst; obrazki `static.poorchat.net/twemoji/svg/<hex>.svg`.
- **Emotki są przypisane do kanału.** Kanał filmowy `#biedaczattv` (id 20, `GET /api/channels?name=biedaczattv`) ma 318 własnych emotek;
  36 z nich ma te same nazwy co emotki globalne albo z `#pancernik`, ale **inne obrazki** (np. `Cheems`, `PogChoomp`).
  Klient musi rozpoznawać emotki w zestawie konkretnego kanału: **emotka kanałowa wygrywa** — klient WWW wprost pomija globalną, gdy kanał ma emotkę o tej samej nazwie
  (okno wyboru: `channelEmoticonNames`, podpowiadanie: `!channel.emoticons.find(name)`).
- **Lokalna kopia:** `scripts/fetch_emotes.py` pobrał 542 emotki (4x) do `assets/emotes/<sekcja>/` (`poorchat` 158, `pancernik` 66,
  `biedaczattv` 318; animowanych 258) z `manifest.json`; drugie uruchomienie pomija wszystko dzięki 304.

### Pytania otwarte po M0
Nie blokują M1; wracamy do nich w podanym etapie.
- Zasady widoczności emotek `subscribers_only` — żadna w `#pancernik` nie jest tak oznaczona (M3).

## Wpływ na ADR
ADR-0006 (lokalna kopia vs pobieranie na żądanie).
