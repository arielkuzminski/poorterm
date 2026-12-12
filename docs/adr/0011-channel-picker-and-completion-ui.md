# ADR-0011: Okno wyboru kanału i lista podpowiedzi nicków

- **Status:** Accepted (2026-12-12)
- **Data:** 2026-12-12
- **Powiązany research:** [11 — lista kanałów i podpowiedzi nicków](../research/11-channel-list-and-completion.md), [02 — odpowiedzi](../research/02-replies.md)

## Kontekst
1. Kanał wybiera się dziś tylko przy starcie (argument `#kanał` albo `channel` w `config.toml`). Użytkownik chce przełączać kanały w trakcie pracy, z listą dostępnych kanałów, a nie z wpisywaniem nazw.
2. Tab w polu wpisywania uzupełnia nick od razu do pierwszego dopasowania i krąży po kolejnych. Gdy pasuje kilka nicków (np. `VR` → `VR4Y`, `VR4`, …), nie widać kandydatów, więc nie da się wybrać.

Research 11: brak REST-owej listy wszystkich kanałów w kliencie WWW; źródłem może być IRC `LIST` (do potwierdzenia).

## Rozważane opcje

### A. Przełączanie kanału
1. **Komenda `/join #kanał`** w polu wpisywania (jak `/quit`). Plusy: prosto, zgodne z istniejącym `/quit`. Minusy: trzeba znać nazwę.
2. **Okno „Kanały” (skrót)** z filtrowaną listą; `Enter` przechodzi, `Esc` zamyka. Plusy: widać wszystkie kanały. Minusy: trzeba źródła listy (research 11).
3. **Obie naraz:** okno to tylko widok na `/join`. **Preferowana.**

### B. Podpowiedzi nicków
1. **Dzisiejsze zachowanie** (cykl bez listy). Minusy: kandydatów nie widać.
2. **Popup nad polem** z listą dopasowań, gdy jest ich więcej niż jeden. Jeden kandydat → uzupełnij od razu jak dziś. **Preferowana.**

## Kryteria decyzji
- Wszystkie kanały widoczne bez pisania nazwy.
- Przy wielu dopasowaniach widać pełną listę (do 10 pozycji, reszta przewijana).
- Żaden skrót nie koliduje z `Enter` ani z innymi skrótami z README.

## Decyzja (propozycja, wymaga akceptacji)
- **Przełączanie kanału:** `/join #kanał` oraz okno kanałów pod skrótem. Skrót **do ustalenia po testach**: kandydat `Ctrl+K`; `Ctrl+J` odrzucony, dopóki nie sprawdzimy, czy nie przychodzi jako `Enter`.
- **Lista kanałów:** serwer nie ma listy zbiorczej (research 11: IRC `LIST` → 421, REST bez indeksu). Okno pokazuje: kanały z `channels = [...]` w `config.toml`, zapamiętane z poprzednich sesji i bieżący; `/join #kanał` dodatkowo sprawdza nazwę przez `GET /api/channels?name=`.
- **Podpowiedzi nicków przy Tab:**
  - jeden kandydat → uzupełnienie jak dziś,
  - wiele kandydatów → popup nad polem; `↑`/`↓` lub `Tab` wybiera, `Enter` zatwierdza, `Esc` zamyka; dalsze pisanie zawęża listę,
  - pierwszy wybór w popupie to najbardziej aktywny nick (kolejność jak `nicks_by_activity`).
- **Historia przy zmianie kanału:** do decyzji (research 11, pytanie 4). Propozycja: osobny bufor per kanał, żeby powrót nie gubił historii.

## Konsekwencje
- Ułatwia: przełączanie kanałów bez restartu, czytelny wybór nicka.
- Utrudnia: przy zmianie kanału trzeba obsłużyć `PART`/`JOIN`, pobranie historii i emotek nowego kanału, a także stan Tab i trybu wyboru.
- Trzeba: potwierdzić źródło listy kanałów (research 11) i skrót klawiszowy (test terminala), dopisać do README.

## Aneks (2026-12-12): stan wdrożenia
- Skrót okna kanałów jest **konfigurowalny** (`picker_key` w `config.toml`), domyślnie **`Ctrl+G`**. `Ctrl+K` odpadł: bywa przechwytywany przez inne aplikacje (np. Orca). Dopuszczalne litery: a–z poza `a`, `c`, `d`, `e`, `u`, `w` (zajęte przez edycję i przewijanie).
- Kanały otwarte przez `/join` lub okno zapisują się w `~/.local/state/poorterm/channels.txt` i wracają do okna przy następnym starcie.
- Lista podpowiedzi nicków przy `Tab` wdrożona zgodnie z decyzją.
