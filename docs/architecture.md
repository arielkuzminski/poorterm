# Architektura (szkic)

> Szkic do weryfikacji po researchu. Wybór języka i bibliotek: [ADR-0002](adr/0002-language-and-tui-stack.md).

```
┌──────────────────────────────────────────────────────────────┐
│ UI (TUI)        lista kanałów · okno czatu · pole wpisywania │
├──────────────────────────────────────────────────────────────┤
│ Renderer        tekst · Sixel · półbloki Unicode (fallback)  │
├──────────────────────────────────────────────────────────────┤
│ Model kanału    wiadomości, odpowiedzi, użytkownicy, ankiety │
├──────────────────────────────────────────────────────────────┤
│ Zasoby          emotki · miniatury · pamięć podręczna (LRU)  │
├──────────────────────────────────────────────────────────────┤
│ Rozszerzenia    parser znaczników poorchat.net/* i reply     │
├──────────────────────────────────────────────────────────────┤
│ Połączenie IRC  TLS, CAP, LOGIN, ponowne łączenie            │
└──────────────────────────────────────────────────────────────┘
```

## Warstwy
- **Połączenie IRC:** TLS do `irc.poorchat.net:6697`, negocjacja CAP, logowanie
  `PRIVMSG Poorchat :LOGIN`, ponowne łączenie z wykładniczym opóźnieniem. Szczegóły: research 01, 09.
- **Rozszerzenia Poorchata:** zamiana surowych znaczników (`reply`, `replymessage`,
  `poorchat.net/*`) na typy domenowe. Jedyne miejsce, które zna format serwera.
- **Model kanału:** bufor wiadomości z limitem, indeks po `msgid` (dla odpowiedzi),
  lista użytkowników z odznakami i kolorami, stan ankiet i przypiętych.
- **Zasoby:** pobieranie emotek i miniatur w tle, pamięć podręczna na dysku
  (`~/.cache/poorterm/`) i w RAM z limitem rozmiaru. Źródło emotek: [ADR-0006](adr/0006-emote-asset-source.md).
- **Renderer:** wybór protokołu graficznego wg możliwości terminala. [ADR-0003](adr/0003-terminal-image-protocol.md).
- **UI:** jedno okno kanału, pasek kanałów, pole wpisywania z dopełnianiem nicków i emotek.
  Filmy przez zewnętrzny odtwarzacz: [ADR-0004](adr/0004-video-and-stream-handling.md).

## Zasady
- Warstwa rozszerzeń jest jedynym miejscem zależnym od formatu Poorchata. Zmiana po stronie
  serwera ma dotykać tylko jej.
- Renderer nie wie nic o IRC, dostaje gotowe elementy (tekst, obrazek, emotka).
- Każdy obrazek ma wersję tekstową, czyli nazwę emotki albo link, na wypadek braku grafiki.
