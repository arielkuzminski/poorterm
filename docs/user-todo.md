# Zadania dla użytkownika

Rzeczy, których Claude nie zrobi sam albo które wymagają Twojej decyzji. Odhaczaj `[x]`.

## Potrzebne do ruszenia z researchem

- [ ] **1. Adresy emotek.** Bez nich nie ruszy M3 ani skrypt pobierający.
  1. W Chrome otwórz `https://poorchat.net/channels/pancernik`.
  2. `F12` → zakładka **Network**, zaznacz *Preserve log*, odśwież stronę (`F5`).
  3. W filtrze wpisz `emote`, potem `emoticon` i `img`. Jeśli widzisz zapytanie zwracające
     **JSON z listą emotek**, to jest najcenniejsze: skopiuj jego adres (*Copy → Copy URL*).
  4. Zapisz w `~/poorterm/inbox/emotes.txt`: adres JSON-a albo listę adresów obrazków, jeden na linię.
  5. Opcjonalnie: prawy klik na liście zapytań → *Save all as HAR* → `~/poorterm/inbox/poorchat.har`.
     > HAR może zawierać ciasteczka Twojej sesji. Katalog `inbox/` jest w `.gitignore`
     > i nie trafi do repo, ale nie wysyłaj tego pliku nikomu.

- [ ] **2. Przykładowe adresy** do `~/poorterm/inbox/samples.md`: załącznik graficzny, film
  wrzucony na czat, ankieta, przypięta wiadomość. Wystarczy po jednym, z godziną, kiedy się pojawił.

- [ ] **3. Zrzuty ekranu** funkcji, które chcesz mieć w terminalu (ankieta, przypięta wiadomość,
  odznaki, subskrypcje, okno emotek) do `~/poorterm/inbox/screens/`.

- [ ] **4. Priorytety.** Dopisz tutaj, co jest dla Ciebie najważniejsze i czy animowane emotki
  są konieczne, czy wystarczy pierwsza klatka.

- [ ] **5. Zgoda na research na Twoim koncie.** Claude będzie łączył się jako Wotan91 i tylko
  słuchał kanału, bez pisania. Potwierdź albo podaj inne konto do testów.

## Bezpieczeństwo

- [ ] **6. Zmień hasło na Poorchat.** Obecne padło w czacie z Claude. Potem podmień je w linii
  `autosendcmd` w `~/.irssi/config`.

## Co się stanie potem
Po zadaniu nr 1 Claude napisze `scripts/fetch_emotes`, który pobierze wszystkie emotki do
`assets/emotes/` i zbuduje `assets/emotes/manifest.json`. Specyfikacja:
[research 03](research/03-emotes.md#specyfikacja-skryptu-pobierającego).
