# poorterm — zasady projektu

- **Identyfikatory w kodzie po angielsku**, zawsze. Dokumenty, komentarze i opisy commitów po polsku.
- **Zero haseł i tokenów w repo.** Dane logowania tylko w plikach z `.gitignore` albo w zmiennych środowiskowych.
  `inbox/` jest ignorowany, bo HAR z przeglądarki może zawierać ciasteczka sesji.
- **Research przed kodem.** Funkcję implementujemy dopiero, gdy jej notatka w `docs/research/`
  ma status „zakończony”, a powiązany ADR status *Accepted*.
- **Każda istotna decyzja = ADR** w `docs/adr/` według szablonu `0000-template.md`.
- **Research na koncie użytkownika: tylko odczyt.** Bez wysyłania wiadomości na kanał bez wyraźnej zgody.
- Środowiska docelowe: macOS (Ghostty/Kitty/WezTerm/iTerm2/Terminal.app), Linux (Kitty/Ghostty/WezTerm/foot/półbloki) oraz WSL2 + Windows Terminal 1.25 (Sixel), `TERM=xterm-256color` w WSL2.
