# 05 — Filmy i osadzenia

**Status:** szkielet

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
_Puste._

## Wpływ na ADR
ADR-0004.
