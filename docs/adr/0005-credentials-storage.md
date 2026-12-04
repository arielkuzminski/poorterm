# ADR-0005: Przechowywanie danych logowania

- **Status:** Proposed
- **Data:** 2026-12-04
- **Powiązany research:** [09 — logowanie i sesja](../research/09-auth-and-session.md)

## Kontekst
Poorchat loguje przez `PRIVMSG Poorchat :LOGIN <user> <hasło>`, bez SASL. Na WSL zwykle nie
działa Secret Service (brak pęku kluczy). Hasło nie może trafić do repo.

## Rozważane opcje
1. **Plik konfiguracyjny z prawami `600`** w `~/.config/poorterm/` (tak jak teraz `irssi`).
2. **Zmienna środowiskowa** `POORTERM_PASSWORD`, np. ustawiana w `~/.bashrc` albo przez `pass`.
3. **Windows Credential Manager** wywoływany z WSL (np. przez `powershell.exe`).
4. **Token sesji klienta WWW** zamiast hasła, jeśli research pokaże, że serwer go przyjmuje.

## Kryteria decyzji
- Hasło nigdy w jawnym tekście w repo ani w logach.
- Prostota konfiguracji dla jednego użytkownika.

## Decyzja
_Do rozstrzygnięcia po researchu 09._

## Konsekwencje
_Do uzupełnienia._
