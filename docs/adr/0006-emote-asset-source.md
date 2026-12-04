# ADR-0006: Źródło emotek

- **Status:** Proposed
- **Data:** 2026-12-04
- **Powiązany research:** [03 — emotki](../research/03-emotes.md)

## Kontekst
Serwer IRC przesyła emotki jako tekst (np. `ChairStare`). Obrazki pobiera klient WWW z osobnego
źródła, którego jeszcze nie znamy. Emotki mogą być globalne i kanałowe, statyczne i animowane.

## Rozważane opcje
1. **Lokalna kopia pobrana skryptem** (`scripts/fetch_emotes` → `assets/emotes/` + `manifest.json`),
   odświeżana ręcznie.
2. **Pobieranie na żądanie** z API Poorchata, z pamięcią podręczną na dysku.
3. **Hybryda:** lista z API przy starcie, obrazki pobierane leniwie przy pierwszym użyciu.

## Kryteria decyzji
- Czy istnieje publiczny endpoint z listą emotek (research 03).
- Jak często zmienia się zestaw emotek.
- Czas startu klienta i zużycie dysku.

## Decyzja
_Do rozstrzygnięcia po researchu 03 i dostarczeniu adresów emotek przez użytkownika._

## Konsekwencje
_Do uzupełnienia._
