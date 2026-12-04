# poorterm

Lekki klient terminalowy dla [Poorchat](https://poorchat.net), który ma przenieść do terminala
to, czego brakuje w zwykłym kliencie IRC: emotki, obrazki, odpowiedzi z cytatem, odznaki,
ankiety i przypięte wiadomości. Cel: czytać i pisać na czacie bez otwierania Chrome, przy
zużyciu RAM rzędu kilkudziesięciu MB.

> **Status: etap dokumentacji.** Nie ma jeszcze kodu. Najpierw research każdej funkcji,
> potem decyzje (ADR), dopiero potem implementacja.

## Mapa dokumentów

| Dokument | Po co |
|---|---|
| [Wizja](docs/vision.md) | problem, cele, nie-cele, ograniczenia |
| [Architektura](docs/architecture.md) | szkic warstw klienta |
| [Mapa drogowa](docs/roadmap.md) | etapy M0–M5 z kryteriami „gotowe” |
| [Zadania dla użytkownika](docs/user-todo.md) | co trzeba dostarczyć, żeby ruszyć dalej |
| [ADR](docs/adr/) | zapis decyzji architektonicznych |
| [Research](docs/research/README.md) | notatki badawcze, po jednej na funkcję |

## Stan obecny
Do czasu powstania klienta czat działa w `irssi` z konfiguracją w `~/.irssi/config`
(automatyczne logowanie i wejście na `#pancernik`).
