# Zadania dla użytkownika

Rzeczy, których Claude nie zrobi sam albo które wymagają Twojej decyzji. Odhaczaj `[x]`.

## Potrzebne do ruszenia z researchem

- [x] **1. Adresy emotek.** Dostarczone 2026-12-05: lista 218 emotek z okna wyboru
  (sekcje #pancernik i Poorchat, pozostałe to systemowe) w `inbox/emotes.txt`, adresy w jakości `4x`.
  HAR niepotrzebny, chyba że analiza klienta WWW nie znajdzie endpointu z pełną listą.

- [x] **2. Przykładowe adresy** — niepotrzebne: 2026-12-05 testy na żywo na `#pancernik3` (obrazek, MIDI, ankiety, usuwanie).
  Pierwotnie: do `~/poorterm/inbox/samples.md`: załącznik graficzny, film
  wrzucony na czat, ankieta, przypięta wiadomość. Wystarczy po jednym, z godziną, kiedy się pojawił.

- [x] **3. Zrzuty ekranu** — dostarczone w czacie 2026-12-05, opis w [`ui-reference.md`](ui-reference.md). Pierwotnie: funkcji, które chcesz mieć w terminalu (ankieta, przypięta wiadomość,
  odznaki, subskrypcje, okno emotek) do `~/poorterm/inbox/screens/`.

- [ ] **4. Priorytety** — *potrzebne na start M1*. Dopisz tutaj, co jest dla Ciebie najważniejsze i czy animowane emotki
  są konieczne, czy wystarczy pierwsza klatka.

- [x] **5. Zgoda na research na Twoim koncie.** Potwierdzona 2026-12-05: podsłuch jako Wotan91,
  tylko odczyt. Gwarancja w kodzie: `scripts/irc_capture.py` odrzuca każdą linię wychodzącą poza
  `CAP`, `USER`, `PONG`, `JOIN`, `QUIT` i `LOGIN`.

## Potrzebne do podsłuchu i testów grafiki

- [x] **7. Dane logowania poza repo.** Plik `~/.config/poorterm/env` (prawa `600`) utworzony 2026-12-05. Wzór:
  ```bash
  mkdir -p ~/.config/poorterm && touch ~/.config/poorterm/env && chmod 600 ~/.config/poorterm/env
  # w edytorze wpisz:
  export POORTERM_USER=Wotan91
  export POORTERM_PASSWORD='nowe-hasło'
  ```
  Opcjonalnie dopisz do `~/.bashrc`: `[ -f ~/.config/poorterm/env ] && . ~/.config/poorterm/env`
  (skrypty Claude i tak wczytują plik same).
  Hasła nie wklejaj do czatu. To rozwiązanie tymczasowe, docelowe wybierze ADR-0005.

- [x] **8. Pora streamu.** Niepotrzebne — `#pancernik` nadaje 24/7, podsłuch działa o każdej porze. Pierwotnie: Napisz, kiedy jest najbliższy stream na `#pancernik`. Wtedy
  pojawiają się ankiety i przypięte wiadomości, więc podsłuch ma największą wartość.

- [x] **9. Sonda terminala.** Zrobione 2026-12-05; kolejne testy grafiki Claude robi sam przez `scripts/wt_snapshot.sh`. W Windows Terminal (nie przez Claude) uruchom
  `~/poorterm/scripts/term_probe.sh`, wklej wynik do czatu, a zrzuty z testów 1 i 2 zapisz
  w `~/poorterm/inbox/screens/`.

- [x] **10. Instalacje.** `libsixel-bin` zainstalowany 2026-12-05. Rust zainstalowany przez Claude 2026-12-05. Zostaje opcjonalnie
  `sudo apt install -y libsixel-bin` (wymaga hasła do Ubuntu; w czacie: `! sudo apt install -y libsixel-bin`).

## Bezpieczeństwo

- [ ] **6. Zmień hasło na Poorchat** — *odroczone* (decyzja z 2026-12-05): obecne hasło zostaje
  na czas testów i zmieniamy je, gdy aplikacja będzie gotowa i przetestowana. Wtedy podmień je też
  w `~/.config/poorterm/env` i w linii `autosendcmd` w `~/.irssi/config`, a plik `~/.local/state/poorterm/token`
  usuń i zaloguj się ponownie (`python3 scripts/auth_token.py login`).

## Co się stanie potem
`scripts/fetch_emotes.py` pobiera emotki z `inbox/emotes.txt` do `assets/emotes/`
i buduje `assets/emotes/manifest.json`. Specyfikacja:
[research 03](research/03-emotes.md#specyfikacja-skryptu-pobierającego).
