---
name: self-verify-terminal-graphics
description: Nie proś użytkownika o zrzuty ekranu ani ręczne testy terminala — weryfikuj sam przez scripts/wt_snapshot.sh
metadata:
  node_type: memory
  type: feedback
  originSessionId: e1c9a82d-35e6-461d-b92c-530bd4102ff4
  modified: 2026-12-05T18:56:46.148Z
---

Testy grafiki w Windows Terminal (Sixel, renderowanie TUI) weryfikuję sam: `scripts/wt_snapshot.sh <nazwa> <opóźnienie_s> <polecenie...>`
otwiera nowe okno WT, uruchamia polecenie, robi zrzut tylko tego okna do `cache/screens/<nazwa>.png` i zamyka okno; potem czytam PNG.

**Why:** 2026-12-05 użytkownik wprost: „Ty no weź to jakoś sam przetestuj, ja nie będę jak małpa ci screenshotów robić”.

**How to apply:** Każdy test wizualny w terminalu (sonda, prototyp ratatui-image, przyszły klient) puszczaj przez `wt_snapshot.sh`
i oceniaj zrzut sam. Do użytkownika wracaj tylko z wynikiem. Pułapki: `wt.exe` nie przyjmuje `;` w poleceniu (dlatego skrypt w pliku)
ani `--size` po `-w new` — każdy błąd wt.exe wyskakuje użytkownikowi jako okno dialogowe, więc testuj ostrożnie.
Interaktywne skrypty potrzebują trybu bez pytań (np. `PROBE_AUTO=1`).
