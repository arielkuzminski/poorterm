# Research 12: Parzące wiadomości (ostatnie 24h)

- **Status:** zakończony
- **Etap:** M5 (funkcja dodatkowa poza v1)
- **Powiązany ADR:** [ADR-0012](../adr/0012-hot-messages.md)

## Cel
Ustalić, z jakiego endpointu REST klient WWW Poorchata pobiera „parzące” (najwyżej oceniane) wiadomości z ostatnich 24 godzin, jaki jest kształt odpowiedzi (paginacja, głosy, załączniki, osadzenia, odpowiedzi) i czy wymaga nagłówka `Authorization`.

## Fakty potwierdzone
Na podstawie przechwyconego żądania i odpowiedzi z klienta WWW (`poorchat.net/channels/pancernik`, DevTools Chrome, 2026-12-15; dane poniżej zanonimizowane):

- **Endpoint:** `GET https://poorchat.net/api/channels/<channel_id>/messages/hot?range=24&page=<page>`
- **Autoryzacja:** klient WWW wysyła nagłówek `Authorization: <token>` (ten sam token sesji co w `GET /api/channels/<id>/messages?before=…`).
- **Paginacja (Laravel paginator):**
  ```json
  {
    "current_page": 1,
    "last_page": 32,
    "per_page": 25,
    "total": 783,
    "data": [ ... ]
  }
  ```
- **Element w `data`:** ma taki sam kształt jak wpis z `GET /api/channels/<id>/messages/latest` (`type`, `id`, `channel_id`, `user_id`, `user_color`, `user_status`, `message`, `created_at`, `tags`, `reply`, `poll`, `attachments`, `embeds`, `user`, `parent`), poszerzony o pole `votes`:
  ```json
  {
    "type": "PRIVMSG",
    "id": "00000000-0000-11f1-8000-000000000001",
    "channel_id": 24,
    "user_id": 100,
    "user_color": "#0080FF",
    "user_status": "h,v",
    "message": "przykładowa treść",
    "created_at": "2026-12-15T21:25:29.000000Z",
    "tags": {
      "poorchat.net/subscription": "{\"months\": 12, \"badge\": null}"
    },
    "reply": null,
    "poll": null,
    "attachments": [],
    "embeds": [],
    "votes": [
      { "user_id": 101, "vote": 1, "created_at": "2026-12-15T21:25:33.000000Z", "user": { "id": 101, "name": "nick2" } },
      { "user_id": 102, "vote": -1, "created_at": "2026-12-15T21:25:35.000000Z", "user": { "id": 102, "name": "nick3" } }
    ],
    "user": { "id": 100, "name": "nick1" },
    "parent": null
  }
  ```
- **Głosy (`votes`):** tablica obiektów z polem `vote` o wartości `1` lub `-1`. Bilans wiadomości to suma `vote` (w badanej próbce występują zarówno głosy `+1`, jak i `-1`, np. 13×`+1` i 1×`-1` → bilans `+12`).
- **Kolejność w `data`:** malejąca według rankingu „parzących” (nie chronologiczna) — nie wolno sortować odpowiedzi po `created_at` ani scalać z główną osią czasu kanału.
- **Brzegowe przypadki formatu:**
  - `tags` bywa pustą tablicą JSON `[]` zamiast obiektu `{}` (typowe dla serializacji PHP/Laravel) — parser `parse_history_item` już traktuje `tags` przez `.as_object()`, więc znosi to bez błędu.
  - `parent` niesie pełny obiekt wiadomości, na którą odpowiadano — gotowy do wyświetlenia cytatu odpowiedzi.
  - Załączniki (obrazy, GIF/WebP, wideo) i osadzenia (`embeds`) mają ten sam schemat co w historii REST (`signed_url` w `attachments.poorchat.net` / `external-1.poorchat.net`), więc podlegają istniejącej białej liście hostów `*.poorchat.net`.

## Pytania otwarte
- Czy endpoint działa bez nagłówka `Authorization`, czy serwer zawsze wymaga tokenu (401/403)? Klient wysyła token, gdy jest dostępny, a przy HTTP 401/403 bez tokenu pokazuje czytelny komunikat „parzące wiadomości wymagają logowania tokenem”.
- Czy warto w przyszłości dodać przełączanie zakresu `range` (np. 1h / 24h / 7d) oraz oddawanie głosu z terminala? Poza zakresem pierwszej wersji (tylko podgląd 24h).

## Metoda badania
Analiza przechwyconego żądania `curl` i pełnej odpowiedzi JSON (strona 1) z klienta WWW Poorchata; porównanie pól z istniejącym parserem `src/api.rs`.

## Kryterium zakończenia
Potwierdzony URL, parametry query, struktura paginacji i sposób obliczania wyniku głosów. **Spełnione.**

## Wyniki
- Parser `HistoryItem` w `src/api.rs` można niemal w całości współdzielić: wystarczy opcjonalne pole `score: Option<i32>` wyliczane jako suma `votes[*].vote` dla endpointu `/messages/hot` (dla zwykłej historii zostaje `None`).
- Odpowiedź `/messages/hot` zachowuje kolejność rankingu (nie chronologiczną), więc potrzebuje osobnej `Timeline` i osobnego `LayoutCache`, a wiadomości z `score.is_some()` nie powinny zlewać się w kontynuację (`›`), nawet gdy dwie kolejne mają tego samego autora w odstępie < 5 min.

## Wpływ na ADR
Podstawa dla [ADR-0012: Przeglądanie parzących wiadomości (24h)](../adr/0012-hot-messages.md).
