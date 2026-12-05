# 02 — Odpowiedzi z cytatem

**Status:** zakończony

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

### Podsłuch 2026-12-05: 122 odpowiedzi (`#pancernik`, `#pancernik3`, `#biedaczattv`)
Zestaw kluczy `replymessage` — **identyczny we wszystkich 122**, zawsze w tej kolejności:

| Klucz | Wystąpienia | Postać |
|---|---|---|
| `id` | 122 | `msgid` oryginału; zawsze równe znacznikowi `reply` |
| `user_id` | 122 | liczba |
| `user_name` | 122 | tekst (brak konta usuniętego w próbce) |
| `user_channel_subscription` | 122 | JSON jako tekst `{"months","badge"}` (111) albo `null` (11 — autor bez subskrypcji) |
| `message` | 122 | base64; pusty (6) = oryginał był samym załącznikiem |
| `attachments` | 122 | `[]` (106) albo **okrojone** do `[{"type": …}]` z `image` lub `file` (16) — bez adresów |
| `embeds` | 122 | `[]` (117) albo okrojone do `[{"type","url"}]` (5) |
| `poll` | 122 | zawsze `null` w próbce |

Nie ma czasu oryginału, koloru ani rangi autora — cytat w terminalu to „↩ nick: treść” plus ewentualnie „[obraz]”/„[plik]”.
Czas oryginału da się odczytać z `id` (UUID v1, patrz research 01).

**Test wysyłania na `#pancernik3`** (`cache/sendtest-20261205-210054.log`, za zgodą użytkownika):
- `@label=<x>;+reply=<msgid> PRIVMSG #k :tekst` działa. Echo wraca z `msgid`, `label`, `reply` i doklejonym przez serwer `replymessage`.
  Inne połączenia dostają tę samą linię bez `label`.
- **Pytanie 5 (odpowiedź na odpowiedź):** da się odpowiadać na odpowiedź, ale `replymessage` zawiera **tylko bezpośredni oryginał**
  (jego `message` to sam tekst odpowiedzi, bez cytatu i bez `reply`). Potwierdza to ruch: 36 z 116 odpowiedzi z oryginałem w logu wskazywało na odpowiedź,
  i w żadnej nie było zagnieżdżenia. Łańcuch (`parent` → `parent`) widać tylko w osadzeniu `EMBED` typu `message`
  (link `https://poorchat.net/channels/<kanał>/<msgid>`, research 05) — do wyświetlania w terminalu wystarczy jeden poziom.
- **Pytanie 4 (odpowiedź na usuniętą wiadomość):** po `CLEARMESSAGE` wiadomość z `+reply=<msgid usuniętej>` przychodzi **bez `reply` i `replymessage`**
  — serwer po cichu je odrzuca i wiadomość wygląda jak zwykła (test 8, widoczne też w równoległym podsłuchu).
- **Usunięcie oryginału po fakcie:** serwer wysyła tylko `CLEARMESSAGE <msgid oryginału>`; odpowiedzi nie są aktualizowane ani usuwane
  (3 przypadki w ruchu, np. bot odpowiada na `.term`, po ~8 s oba znikają osobnymi `CLEARMESSAGE`). Klient powinien sam oznaczyć cytaty
  wskazujące na usunięty `msgid` (np. „↩ [usunięta]”), jeśli chce być zgodny z WWW.
- Długa wiadomość (~600 bajtów) wysłana jedną linią bez `BATCH`: serwer sam dzieli ją na `BATCH multiline` z `multiline-concat`
  (`msgid` i `label` są na linii `BATCH +`). `BATCH` od klienta też działa; serwer nadaje mu własny identyfikator, a linie z `multiline-concat` skleja.

Przykład (zanonimizowany): `@poorchat.net/user-id=<uid>;poorchat.net/color=#80FF00;msgid=f1b18504-…;reply=f0e77e2d-…;replymessage={"id":\s"f0e77e2d-…",\s"user_id":\s<uid>,\s"user_name":\s"nick1",\s"user_channel_subscription":\s"{\\"months\\":\s47,\s\\"badge\\":\s1}",\s"message":\s"<base64>",\s"attachments":\s[],\s"embeds":\s[],\s"poll":\snull} :nick2!nick2@nick2.poorchat.net PRIVMSG #pancernik :…`

## Wpływ na ADR
Brak bezpośredniego, ale wymaganie dla M1.
