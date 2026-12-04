# ADR-0001: Zapisujemy decyzje architektoniczne jako ADR

- **Status:** Accepted
- **Data:** 2026-12-04

## Kontekst
Projekt zaczyna od researchu niestandardowego protokołu i wyboru technologii. Decyzje będą
podejmowane w różnych sesjach z Claude, więc ich uzasadnienie musi przetrwać poza rozmową.

## Decyzja
Każdą istotną decyzję zapisujemy w `docs/adr/NNNN-tytul.md` według `0000-template.md`.
ADR zaczyna jako *Proposed* z opcjami i kryteriami, a po researchu przechodzi na *Accepted*
albo *Rejected*. Zmiany decyzji robimy nowym ADR-em, który zastępuje stary (*Superseded*).

## Konsekwencje
Implementacja funkcji czeka na rozstrzygnięcie powiązanego ADR-a. Historia decyzji jest w gicie.
