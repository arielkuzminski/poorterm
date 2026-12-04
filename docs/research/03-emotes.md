# 03 — Emotki

**Status:** szkielet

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
_Puste._

## Wpływ na ADR
ADR-0006 (lokalna kopia vs pobieranie na żądanie).
