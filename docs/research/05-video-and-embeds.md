# 05 — Filmy i osadzenia

**Status:** zakończony (2026-12-05, z pytaniami otwartymi niżej)

## Cel
Ustalić, jak na czacie pojawiają się filmy i streamy oraz jak najprościej otworzyć je z terminala.

## Fakty potwierdzone (2026-12-04)
- Bot `@Pancernik` ogłasza streamy wiadomością z linkiem `https://pancernik.info/youtube/<id>`.
- Serwer ogłasza CAP `poorchat.net/embed`.

## Pytania otwarte
1. Co niesie `poorchat.net/embed`: tytuł, miniaturę, dostawcę?
2. Jakie źródła wideo się pojawiają (YouTube, Twitch, Kick, załączniki MP4)?
3. Skąd wziąć miniaturę filmu (np. `img.youtube.com/vi/<id>/mqdefault.jpg`)?
4. Jak z WSL otworzyć adres w przeglądarce Windows (`wslview`, `explorer.exe`, `cmd.exe /c start`)?
5. Czy `mpv.exe` po stronie Windows jest realną, lżejszą alternatywą (z `yt-dlp`)?

## Metoda badania
- Podsłuch z `poorchat.net/embed` w czasie, gdy wrzucane są linki.
- Test poleceń otwierających z WSL.

## Kryterium zakończenia
Lista typów wideo z regułami rozpoznawania i sprawdzone polecenie otwierające.

## Wyniki
Źródła: analiza bundla `app.8c98a135.js` klienta WWW (2026-12-05, `cache/webclient/`, poza repo) oraz podsłuch IRC z 2026-12-05.

- Wideo z linków dostaje podgląd od serwera przez `EMBED` (typy `video`, `gifv`, `iframe`, z polami `title`, `provider`, `image[]`) — klient nie musi sam rozpoznawać YouTube.
  Szczegóły i lista dostawców — do podsłuchu. Patrz research 04 (pełny schemat `EMBED`).
- Jak klient WWW rysuje typy (REA + bundle): `video` — odtwarzacz z `video[0].url`, plakat z `image[0]`; `gifv` — zapętlone wideo z `video[0]`;
  `audio` — `audio[0].url`; `iframe` — ramka `iframe[0]` o podanych wymiarach; każdy inny typ (w praktyce `link`) — karta:
  dostawca, tytuł, opis, miniatura. Dla terminala wystarczy karta z miniaturą z `image[0]` i adres do otwarcia.

### Podsłuch 2026-12-05 (18:37–20:03 UTC): 15 ramek `EMBED`
Format: `@msgid=<msgid wiadomości z linkiem> :<serwer> EMBED #k :<json>`. Przychodzi 0,01–2,5 s po `PRIVMSG` z linkiem (linki do
`poorchat.net` i `schedule.pancernik.info` od razu, strony zewnętrzne do 2,5 s — serwer je pobiera). Znacznika `poorchat.net/embed` nie ma — jest tylko komenda.

| `type` | `provider` / domena | Liczba | `image[0]` | `video[0]` | Uwagi |
|---|---|---|---|---|---|
| `iframe` | — / `schedule.pancernik.info` | 4 | nie | nie | `iframe[0]` 1280×720; harmonogram streamów (m.in. w odpowiedzi bota na `.term`) |
| `message` | — / `poorchat.net/channels/<kanał>/<msgid>` | 4 | nie | nie | **nowy typ**: pełny obiekt wiadomości z łańcuchem `parent` (patrz niżej) |
| `link` | `YouTube` / `www.youtube.com` | 1 | tak (`i.ytimg.com/vi/<id>/maxresdefault.jpg`) | nie | `player[0].url` = `youtube.com/embed/<id>`, `color`, `title`, `description` |
| `link` | `Twitch` / `www.twitch.tv` (klip) | 1 | tak (`static-cdn.jtvnw.net`) | nie | `card: "player"`, `player[0].url` = `clips.twitch.tv/embed?clip=…`, `_video: []` |
| `link` | `Pancernik` / `pancernik.info` | 1 | nie | nie | `title`, `description`, `color` |
| `link` | opis serwisu („Kolarstwo szosowe, …”) / `naszosie.pl` | 1 | tak | nie | `card: "summary"` — `provider` to dowolny tekst, nie słownik |
| `image` | — / `cdn.7tv.app` | 1 | tak (`image/webp`) | nie | |
| `image` | — / `static.klipy.com` (GIF) | 1 | tak (`image/webp`, animowany) | nie | |
| `video` | — / `packaged-media.redd.it` | 1 | tak (klatka z MP4) | tak (`video/mp4`) | jedyny `video[0]` w próbce |

Odpowiedzi na pytania:
1. **Co niesie `EMBED`:** `type`, `url`, a zależnie od typu `title`, `description`, `provider`, `color`, `card`, `image[]` (`url`, `signed_url`, `type`, `width`, `height`),
   `video[]` (`url`, `type`), `player[]` (`url`), `iframe[]` (`url`, `width`, `height`), `message` + `message_id`. Szerokość/wysokość `image[0]`
   to już wymiary przeskalowanej miniatury (np. 704×396), nie oryginału.
2. **Źródła wideo:** YouTube i Twitch przychodzą jako **`link` z `provider` i `player[0]`**, nie jako `video` — rozpoznajemy po `provider`
   (albo po domenie `url`). `video` z `video[0]` dostają tylko bezpośrednie pliki (Reddit MP4). Kicka ani załączników MP4 przez `EMBED` nie było
   (załącznik wideo przyszedł raz w znaczniku `poorchat.net/attachment`, research 04).
3. **Miniatury:** brać z `image[0].signed_url` (pośrednik `external-1.poorchat.net`). `curl -sI` z User-Agent `poorterm-research` (10 zapytań):
   wszystkie dostępne **bez logowania**, `HTTP/2 200`, `cache-control: public, max-age=31536000`, `access-control-allow-origin: *`.
   `content-type` zgodny z `image[0].type`: `image/jpeg` (YouTube, Twitch, Reddit, naszosie.pl), `image/webp` (7TV, oraz GIF z Klipy przerobiony na animowany WebP, 2,2 MB).
   Pośrednik zmniejsza obraz (YouTube `maxresdefault` 233 kB → 62 kB) i dla wideo z Reddita podaje klatkę JPEG.
   Załączniki: `attachments.poorchat.net/…` (podpisany, 220 kB) i `cdn.poorchat.net/attachments/…` (oryginał, 435 kB) — oba publiczne, `image/png`.
   Bezpośrednio `i.ytimg.com/…/maxresdefault.jpg` i `img.youtube.com/vi/<id>/mqdefault.jpg` (16 kB) też działają, ale `signed_url` wystarcza dla każdego dostawcy.
   **Dekoder terminala musi obsłużyć JPEG, PNG i WebP (także animowany — wystarczy pierwsza klatka).**

Typ `message` (link do wiadomości na Poorchacie): `message` to obiekt `{id, channel_id, created_at, type, message, user{id,name}, user_id,
user_color, user_status ("h,v"), tags{poorchat.net/subscription, …}, attachments, embeds, poll, votes[{user, vote, created_at}], parent}`,
gdzie `parent` to taki sam obiekt oryginału (albo `null`). Terminal może pokazać to jako cytat „nick: treść”.

Pytania 4 i 5 (otwieranie z WSL, `mpv.exe` + `yt-dlp`) nie były jeszcze testowane.

### Pytania otwarte po M0
Nie blokują M1; wracamy do nich w podanym etapie.
- Pytania 4–5 (otwieranie z WSL, odtwarzacz): dostępne polecenia ustalone w ADR-0004 (`rundll32.exe`, MPC-HC, `yt-dlp.exe`), test na żywo w M4.

## Wpływ na ADR
ADR-0004.
