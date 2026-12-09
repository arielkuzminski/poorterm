---
name: toolchain-corruption-segfault
description: "SIGSEGV rustc/ld na losowych crate'ach = wyzerowane bloki libLLVM.so po bluescreenie; naprawa reinstalacją toolchaina"
metadata:
  node_type: memory
  type: project
  originSessionId: bc7d50f2-b47f-4107-95ac-ed0184d1bfc8
  modified: 2026-12-07T06:24:36.688Z
---

2026-12-07: `rustc` (pxfm) i `ld`/`rust-lld` (rustix) padały z SIGSEGV przy każdej próbie, na różnych crate'ach. Przyczyna: bluescreen z 2026-12-05 wyzerował ~4,5 MB w `~/.rustup/.../libLLVM.so.*`. W `dmesg` pole `Code:` przy adresie awarii zawierało same `00` — to odróżnia uszkodzony plik od wadliwej pamięci RAM.

**Why:** po twardej awarii Windows pliki w vhdx WSL mogą mieć wyzerowane bloki; segfault wygląda jak problem sprzętowy, a jest problemem dysku.

**How to apply:** przy SIGSEGV kompilatora najpierw `dmesg | grep -A3 segfault` i sprawdzenie bajtów pliku pod offsetem (`xxd`). Naprawa: `rustup toolchain uninstall stable` + `rustup toolchain install stable --profile minimal -c clippy -c rustfmt`, potem `cargo clean`. Kontrolnie `git fsck` i `grep -rlP '\x00'` po źródłach (repo i `~/.cargo/registry` były całe). Opis jest też w planie v1, sekcja „Stan realizacji”. Powiązane: [[disk-space-cargo-worktrees]].
