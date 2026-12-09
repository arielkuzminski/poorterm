---
name: disk-space-cargo-worktrees
description: "Równoległe worktree z osobnymi target/ Rusta zapchały dysk C: (ext4.vhdx rośnie i się nie kurczy) — wspólny CARGO_TARGET_DIR, mało agentów naraz"
metadata:
  node_type: memory
  type: project
  originSessionId: e1c9a82d-35e6-461d-b92c-530bd4102ff4
  modified: 2026-12-05T22:06:36.083Z
---

2026-12-05: sześciu agentów w osobnych worktree (`.claude/worktrees/agent-*`) kompilowało crate poorterm, każdy z własnym `target/` (~1,2–1,5 GB, plus spike w `--release`). Plik `ext4.vhdx` WSL na C: urósł do 35 GB, na C: zostało ~13 MB, wywaliło WSL, Windows i sesję. Dysk C: ma 238 GB i był prawie pełny już wcześniej (~10 GB wolnego).

**Why:** vhdx rośnie przy zapisie i sam się nie zmniejsza. Od 2026-12-05 jest w trybie sparse, ale `fstrim` oddał tylko 21 MiB (bloki zwolnione przed włączeniem sparse są już oznaczone jako przycięte); `diskpart compact` nie działa na plikach sparse.

**How to apply:**
- Przed kompilacją sprawdź `powershell.exe -NoProfile -Command "(Get-PSDrive C).Free/1GB"` i uruchom strażnika `.superpowers/disk-guard.sh` przez Monitor (zabija cargo poniżej 0,7 GB). Nie proś użytkownika o kolejne zabiegi na dysku — był wściekły; wystarczy restart Windows i `memory=8GB`.
- Wszyscy agenci budują oszczędnie do jednego katalogu: `CARGO_TARGET_DIR=/home/wotan91/poorterm/target CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0` (701 MB zamiast 1,5 GB). Po włączeniu sparse + mount `discard` kasowanie w WSL oddaje miejsce na C:. Nie używaj `pkill -f cargo` w poleceniu zawierającym słowo cargo — zabija własną powłokę.
- (Nieaktualne od bluescreena, patrz niżej: teraz 1 agent i `CARGO_BUILD_JOBS=1`.) Wcześniej: 2–3 agentów i `CARGO_BUILD_JOBS=2` — RAM 15,9 GB, a `.wslconfig` daje WSL 16 GB, więc równoległe rustc wypchnęły pagefile.sys do 9,7 GB (to druga połowa utraconego miejsca na C:).
- Po scaleniu worktree usuwaj go razem z artefaktami.
- 2026-12-05 22:55: bluescreen 0x1A/0x3F (MEMORY_MANAGEMENT, błąd CRC przy odczycie strony z pagefile), choć kompilował już tylko jeden agent z `CARGO_BUILD_JOBS=2`. Od tego czasu kompiluje naraz najwyżej jeden agent z `CARGO_BUILD_JOBS=1`, a strażnik przerywa kompilację, gdy w Windows lub w WSL zostaje mniej niż 1,5 GB RAM. Użytkownik zgodził się na zmianę `.wslconfig`: od 2026-12-05 jest tam `memory=8GB` i `autoMemoryReclaim=dropCache`, a kopia starego pliku leży w `.wslconfig.bak-2026-12-05`. Zmiana działa od następnego uruchomienia WSL.
Powiązane: [[no-extra-confirmations]], [[self-verify-terminal-graphics]].
