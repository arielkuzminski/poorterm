# 01 — Protokół i znaczniki

**Status:** szkielet

## Cel
Pełna mapa tego, co serwer Poorchat wysyła i przyjmuje: CAP, znaczniki wiadomości, typy
komunikatów. To podstawa warstwy rozszerzeń.

## Fakty potwierdzone (2026-12-04)
- Serwer `irc.poorchat.net:6697` (TLS, certyfikat Let's Encrypt), oprogramowanie `PoorIRCd 1.0.0`,
  serwery `akita`, `beagle`, `dachshund`.poorchat.net (rozdział połączeń).
- `005`: `CASEMAPPING=strict-rfc1459 CHANTYPES=#& CHANMODES=,,slKP,McSreA CHANNELLEN=64
  NETWORK=Poorchat PREFIX=(qohv)~@%+ STATUSMSG=~@%+ USERMODES=,,,ap MODES=20 NICKLEN=32`.
- CAP LS: `batch cap-notify echo-message msgid multi-prefix labeled-response
  multiline=max-bytes=4096,max-lines=24 message-tags server-time` oraz `poorchat.net/status
  poorchat.net/clear poorchat.net/blocks poorchat.net/i18n poorchat.net/settings
  poorchat.net/shadowban poorchat.net/color poorchat.net/embed poorchat.net/subscription
  poorchat.net/subscriptiongifter poorchat.net/user-id poorchat.net/channel-id poorchat.net/vote
  poorchat.net/attachment poorchat.net/pin poorchat.net/poll`.
- Brak `chathistory`, `sasl`, `away-notify`, `account-tag`.
- Przy samym `message-tags` wiadomości mają `msgid`, a odpowiedzi także `reply` i `replymessage`.

## Pytania otwarte
1. Jakie znaczniki pojawiają się po włączeniu **wszystkich** CAP `poorchat.net/*`?
2. Jakie nowe polecenia albo komunikaty (np. `TAGMSG`, `NOTE`, `FAIL`, własne komendy) dochodzą
   z każdym CAP?
3. Których CAP używa klient WWW (podgląd ramek WebSocket)?
4. Jak używane są `batch` i `multiline`? Czy wiadomość wielowierszowa przychodzi jako batch?
5. Jak escapowane są wartości znaczników (`\s`, `\\`, JSON w środku znacznika)?
6. Czy `labeled-response` + `echo-message` dają potwierdzenie wysłania własnej wiadomości?

## Metoda badania
- Podsłuch z `CAP REQ` na każdy CAP osobno, a potem na wszystkie, przez ~1 h szczytu ruchu.
- Zestawienie: CAP → nowe znaczniki/komendy → przykład surowej linii.
- Porównanie z ruchem WebSocket klienta WWW.

## Kryterium zakończenia
Tabela „CAP → znaczniki → komendy → przykład” bez pustych wierszy oraz specyfikacja escapowania.

## Wyniki
_Puste._

## Wpływ na ADR
ADR-0002 (czy `senpai` obsłuży te znaczniki bez dużych zmian).
