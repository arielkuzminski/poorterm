# 05 — Filmy i osadzenia

**Status:** w toku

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

## Wpływ na ADR
ADR-0004.
