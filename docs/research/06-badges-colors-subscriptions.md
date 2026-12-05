# 06 — Odznaki, kolory, subskrypcje

**Status:** zakończony (2026-12-05, z pytaniami otwartymi niżej)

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

### Jak klient wybiera odznakę (REA + bundle)
- **`poorchat.net/subscription`** = `{months, badge|null}` (253 przykłady w podsłuchu). Wartość `v = badge || months`;
  odznaka = największy próg `months ≤ v` z `GET /api/channels/<id>/badges` → `subscriber[{months,file}]`.
  `badge` to wybór użytkownika: `PRIVMSG #k :.subscription badge <months>` (`0` = domyślna).
- **`poorchat.net/subscriptiongifter`** = `{months, badge|null, week_position|null}`; tu `months` = liczba podarowanych.
  `week_position` 1–3 daje odznakę `top_gift_N`, w przeciwnym razie próg `gifts` z globalnego `/api/badges` dla trybu `g`.
- **Ranga przy nicku:** klient pokazuje tylko pierwszą z `q, o, h` (`filterModes`).
- **Własna subskrypcja** (`SUBSCRIPTION #k :<json>`): pola `id, channel_id, user_id, months, months_streak, begins_at, ends_at,
  announced_at, announce_available_at, created_at, settings{badge,color}`. Aktywna, gdy `ends_at > teraz`; ogłoszenie dostępne przez 14 dni.
- **Tryb `n`:** jest tylko w `/api/badges` (`{"mode":"n","file":"n"}`). Kod klienta go nie obsługuje, nie ma go w tłumaczeniach ani w `005`
  (`PREFIX=(qohv)`, `USERMODES=,,,ap`). Na razie ignorujemy.

### Potwierdzenie na ruchu (podsłuch 2026-12-05, 18:37–20:03 UTC, 401 `PRIVMSG` z `user-id`)
- **`poorchat.net/subscription`:** 346 wystąpień (343 `PRIVMSG` + 3 `BATCH +`), 39 różnych użytkowników. Zawsze dokładnie `{months, badge}`,
  nigdy `week_position`. `months` 2–62 (mediana na użytkownika 35): 2–5 → 4 os., 6–11 → 1, 12–23 → 10, 24–47 → 12, ≥ 48 → 12.
  `badge ≠ null` u **7 z 39** użytkowników (90 wiadomości), wartości 1, 12, 18, 36 — zawsze ≤ `months` (wybór niższej odznaki).
  58 wiadomości z `user-id` nie ma znacznika — autor bez subskrypcji.
- **`poorchat.net/subscriptiongifter`:** 139 wystąpień, 10 użytkowników, **zawsze razem z `subscription`**. Zawsze `{months, badge, week_position}`.
  `months` (liczba podarowanych) 4–417; `badge` zawsze `null`. `week_position ≠ null` u 4 z 10 (56 wiadomości), wartości **2, 3, 4, 5** —
  pozycja w tygodniowym rankingu nie kończy się na 3; odznakę `top_gift_N` dają tylko 1–3, dla 4+ liczy się próg `gifts`.
- `user_channel_subscription` w `replymessage` ma tylko `{months, badge}` (bez danych darczyńcy) albo `null`.
- **`SUBSCRIPTION`** po `JOIN` (5×) potwierdza listę pól. Na `#pancernik3` (`channel-id` 36) przyszła subskrypcja z `channel_id: 24` (`#pancernik`) —
  kanał poboczny dziedziczy subskrypcje kanału głównego; `announce_available_at` był tam `null`.
- **`NOTICE` z `poorchat.net/i18n`: nie wystąpił ani razu** (jedyne `NOTICE` to `LOGIN :You have been correctly logged in`).
  Nazw `gift_subscription` / `community_gift_subscription` nie potwierdzono — w tym czasie nikt nie podarował subskrypcji.
- Przykład: `@poorchat.net/user-id=<uid>;poorchat.net/color=#A813FF;msgid=…;poorchat.net/subscription={"months":\s62,\s"badge":\snull};poorchat.net/subscriptiongifter={"months":\s62,\s"badge":\snull,\s"week_position":\snull} :nick2!nick2@nick2.poorchat.net PRIVMSG #pancernik :…`

### Pytania otwarte po M0
Nie blokują M1; wracamy do nich w podanym etapie.
- `NOTICE` z `poorchat.net/i18n` o podarowanych subskrypcjach nie wystąpił — format z kodu klienta (M5).
- Tabela „znacznik → znaczenie → wyświetlenie w terminalu” — propozycja w `docs/ui-reference.md`, ostatecznie w projekcie M1.

## Wpływ na ADR
Brak.
