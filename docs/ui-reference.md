# Wygląd klienta WWW — wzór dla poorterm

Na podstawie zrzutów od użytkownika z 2026-12-05 (`#pancernik` i `#pancernik3`, ciemny motyw). Zrzuty nie są w repo.
To wzór, nie wymóg pełnej zgodności (`vision.md`: „pełna zgodność wizualna” jest poza zakresem).

## Układ ekranu
- **Nagłówek:** wybór kanału `# pancernik ▾`, przycisk „Przedłuż subskrypcję”, ikona ustawień.
- **Lista wiadomości** na całą szerokość, najnowsze na dole.
- **Pole wpisywania** „Wpisz wiadomość” z przyciskami: `+` (załącznik), buźka (emotki/emoji), „Wyślij”.
  Pod nim ikony: lista użytkowników, płomień (zapewne karma/ranking), wyszukiwanie.

## Wiersz wiadomości
`HH:MM  [odznaki] nick: treść z emotkami`
- **Czas** szary, bez sekund.
- **Odznaki** przed nickiem, kwadratowe ikony ok. 18 px, kilka obok siebie: zielony miecz (ranga moderatorska),
  romby w kolorach zależnych od liczby miesięcy subskrypcji, prezent (darczyńca), niebieska gwiazda,
  kafelek z liczbą („1”, „2” — zapewne pozycja w tygodniowym rankingu darczyńców). Znaczenia potwierdzić z `/api/badges` (research 06).
- **Nick** pogrubiony, w kolorze z `poorchat.net/color`; po nim dwukropek.
- **Emotki** w linii tekstu, wyższe niż wiersz (ok. 1,5 linii) — w terminalu odpowiada to emotce na 2 wiersze (research 08).
  Długi ciąg emotek zawija się w wiele wierszy.
- **Kolejne wiadomości tego samego autora** nie powtarzają odznak ani nicka: tylko czas i znak `›`.
- **Wiadomości bota `Pancernik`** mają fragmenty pogrubione i jaskrawozielone — formatowanie kodami IRC (kolor, pogrubienie), trzeba je obsłużyć.
- **Wiadomość wielowierszowa** (`BATCH multiline`) — kolejne linie pod sobą, bez powtarzania czasu i nicka;
  linie z `multiline-concat` doklejone do poprzedniej bez łamania.

## Odpowiedź z cytatem
Nad odpowiedzią osobny, szary, mniejszy wiersz: `↩ nick: treść oryginału` (z emotkami w pomniejszeniu), ucięty wielokropkiem,
gdy nie mieści się w jednej linii. Pod nim normalny wiersz odpowiedzi. Cytat ma tylko jeden poziom (research 02).

## Osadzenia
Pod wiadomością szara ramka z tytułem osadzenia (np. lista z punktorem „RTX BLOCKYNESS FIXED…”) — karta linku z `EMBED` (research 05).

## Wnioski dla terminala (M1–M3)
| Element WWW | Propozycja w poorterm |
|---|---|
| czas `HH:MM` | szary, 5 kolumn |
| odznaki-obrazki | w M1 znaki z kolorem (np. `⚔` ranga, `◆` subskrypcja w kolorze progu, `🎁` darczyńca), w M3 opcjonalnie Sixel |
| nick w kolorze | kolor 24-bit z `poorchat.net/color`, rozjaśniony dla kontrastu jak w WWW |
| `›` dla kolejnej wiadomości | to samo, oszczędza miejsce |
| cytat odpowiedzi | szary wiersz `↩ nick: treść…` nad odpowiedzią, ucięty do szerokości |
| kody IRC (kolor, pogrubienie) | odwzorować w stylach ratatui |
| emotki | M1: nazwa tekstem w kolorze; M3: obrazek Sixel na 2 wiersze |
