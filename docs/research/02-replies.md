# 02 — Odpowiedzi z cytatem

**Status:** w toku

## Cel
Wyświetlanie odpowiedzi z cytatem („↩ nick: treść”) oraz wysyłanie własnych odpowiedzi.

## Fakty potwierdzone (2026-12-04)
- Odpowiedź ma znaczniki `reply=<msgid oryginału>` oraz `replymessage=<JSON>`.
- JSON zawiera m.in. `id`, `user_id`, `user_name`, `user_channel_subscription` (zagnieżdżony JSON
  jako tekst) i `message` (treść oryginału w **base64**).
- Wartość znacznika ma spacje zakodowane jako `\s`.
- `irssi` 1.2.3 ignoruje te znaczniki, więc cytat znika.

## Pytania otwarte
1. **Jak klient WWW wysyła odpowiedź?** Znacznik klienta (`+reply`? `+draft/reply`?) czy własna komenda?
2. Czy serwer sam dokleja `replymessage`, czy trzeba go wysłać?
3. Pełna lista pól w `replymessage` (czy jest np. czas, załącznik albo emotki oryginału).
4. Co, jeśli oryginał został usunięty (`poorchat.net/clear`)?
5. Czy da się odpowiadać na odpowiedź (zagnieżdżenie)?

## Metoda badania
- DevTools → WS: wysłać odpowiedź z przeglądarki **na zgodę użytkownika** i podejrzeć ramkę.
- Podsłuch IRC: zebrać ≥ 20 odpowiedzi i zestawić pola JSON.

## Kryterium zakończenia
Udokumentowany format wysyłania i odbioru, z przykładami surowych linii.

## Wyniki
Źródła: analiza bundla `app.8c98a135.js` klienta WWW (2026-12-05, `cache/webclient/`, poza repo) oraz podsłuch IRC z 2026-12-05.

- **Wysyłanie (pytanie 1):** znacznik klienta `+reply=<msgid oryginału>`, nie `+draft/reply` i nie `TAGMSG`:
  `@label=<x>;+reply=<msgid> PRIVMSG #k :<tekst>`. Przy wiadomości wielowierszowej znaczniki idą na linię `BATCH +`.
- **`replymessage` dokleja serwer (pytanie 2)** — klient wysyła tylko `+reply`.
- **Pola `replymessage` (pytanie 3):** `id`, `user_id`, `user_name`, `user_channel_subscription` (JSON jako tekst), `message` (base64), `attachments`, `embeds`, `poll`.
  Brak `user_name` = konto usunięte. Dekoder: `irctags.decode_reply_message`.
- Pytania 4 i 5 (usunięty oryginał, zagnieżdżenie) — do sprawdzenia w podsłuchu.

## Wpływ na ADR
Brak bezpośredniego, ale wymaganie dla M1.
