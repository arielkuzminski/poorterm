# 06 — Odznaki, kolory, subskrypcje

**Status:** w toku

## Cel
Odtworzyć kolory nicków, odznaki (ikony przy nicku) i informacje o subskrypcjach.

## Fakty potwierdzone (2026-12-04)
- Prefiksy rang IRC: `~` (q), `@` (o), `%` (h), `+` (v).
- Serwer ogłasza CAP `poorchat.net/color`, `poorchat.net/subscription`, `poorchat.net/subscriptiongifter`,
  `poorchat.net/user-id`.
- `replymessage` zawiera `user_channel_subscription` z polami `months` i `badge`.
- W przeglądarce przy nickach widać kolorowe ikony (romb, gwiazdka, prezent).

## Pytania otwarte
1. W jakiej postaci przychodzi kolor nicka (hex? indeks palety?)?
2. Skąd brać obrazki odznak? Czy da się je zastąpić znakami Unicode i kolorem?
3. Co oznaczają poszczególne ikony (ranga, subskrypcja, liczba miesięcy, prezent)?
4. Kiedy przychodzą komunikaty o nowych i podarowanych subskrypcjach i jak wyglądają?

## Metoda badania
- Podsłuch z tymi CAP i porównanie ze zrzutami z przeglądarki ([zadanie 3](../user-todo.md)).

## Kryterium zakończenia
Tabela: znacznik → znaczenie → sposób wyświetlenia w terminalu.

## Wyniki
Źródła: analiza bundla `app.8c98a135.js` klienta WWW (2026-12-05, `cache/webclient/`, poza repo) oraz podsłuch IRC z 2026-12-05.

- **Kolor nicka (pytanie 1):** znacznik `poorchat.net/color` = `#rrggbb` (też `#rgb`). Klient WWW rozjaśnia kolor, aż kontrast z tłem `#121317` wyniesie ≥ 2,14.
- **Odznaki (pytanie 2):** `GET https://poorchat.net/api/badges` (publiczne) mapuje tryb na plik; obrazek `https://static.poorchat.net/badges/<file>/{1x,2x,4x}`, wyświetlany 18×18 px.
  Odznaki kanałowe (subskrypcja wg miesięcy, `top_gift_1..3`): `GET /api/channels/<id>/badges`.
- **Znaczenia trybów (pytanie 3):** `a` Administrator, `m` Moderator Globalny, `q` Właściciel, `o` Moderator, `h` Wyróżniony, `v` Subskrybent, `g` darczyńca (progi 1…1000 podarowanych). Znaczenie `n` nieznane.
  Znacznik `poorchat.net/status` niesie litery trybów nadawcy.
- **Subskrypcje (pytanie 4):** komenda `SUBSCRIPTION #k :<json>` (w podsłuchu: pola `id, channel_id, user_id, months, begins_at, ends_at…`),
  ogłoszenia prezentów jako `NOTICE` ze znacznikiem `poorchat.net/i18n` (`gift_subscription`, `community_gift_subscription`).
- Odznaki specjalne zakodowane w kliencie: `retrochat`, `retrochat2`, `wosp30`.

## Wpływ na ADR
Brak.
