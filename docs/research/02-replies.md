# 02 — Odpowiedzi z cytatem

**Status:** szkielet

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
_Puste._

## Wpływ na ADR
Brak bezpośredniego, ale wymaganie dla M1.
