---
name: test-channel-pancernik3
description: "Wysyłanie testowych wiadomości wolno tylko na #pancernik3; #pancernik (największy ruch) i inne kanały — wyłącznie podsłuch"
metadata:
  node_type: memory
  type: project
  originSessionId: e1c9a82d-35e6-461d-b92c-530bd4102ff4
  modified: 2026-12-05T19:59:08.519Z
---

2026-12-05 użytkownik: „Jak chcesz pisać wiadomości i testować to śmiało rób to na pancernik3, ale największy ruch jest na pancernik, jeżeli chcesz zbierać dane”.

**Why:** #pancernik3 (channel-id 36) jest prawie pusty i służy do testów; #pancernik (id 24) to główny kanał z ruchem 24/7, nie wolno go zaśmiecać. To wyjątek od zasady „research tylko do odczytu” z CLAUDE.md projektu.

**How to apply:** Każde narzędzie wysyłające ma twardą białą listę kanałów = tylko `#pancernik3` (w kodzie, z testem). Dane do analizy zbieraj podsłuchem `scripts/irc_capture.py` na #pancernik (i #biedaczattv). Konto Wotan91 nie ma uprawnień do przypinania. Testy grożące blokadą konta (złe hasło na Wotan91, zalew wiadomości) nadal ostrożnie i z umiarem. Patrz [[self-verify-terminal-graphics]].
