# ADR-0004: Obsługa filmów i streamów

- **Status:** Accepted (2026-12-05)
- **Data:** 2026-12-04
- **Aktualizacja:** 2026-12-05 (decyzja zaakceptowana przez użytkownika)
- **Rozszerzony przez:** [ADR-0007](0007-cross-platform-macos-linux.md) (zakres środowisk: opener `open`/`xdg-open`; uwaga „zwykły Linux poza zakresem” nieaktualna)
- **Powiązany research:** [05 — filmy i osadzenia](../research/05-video-and-embeds.md), [04 — obrazki i załączniki](../research/04-images-and-attachments.md)

## Kontekst
Na czacie pojawiają się linki do YouTube (np. ogłoszenia bota `@Pancernik` z adresami
`pancernik.info/youtube/<id>`) i załączniki wideo. Odtwarzanie w terminalu jest nieczytelne,
ciężkie i jest nie-celem ([vision](../vision.md)); cel 7 to „filmy i streamy otwierane jednym
klawiszem w zewnętrznym odtwarzaczu”.

Co ustalił research 04/05:
- **Podgląd daje serwer, nie klient.** Dla linków przychodzi `@msgid=<id> :serwer EMBED #k :<json>`
  (także w `batch`) z polami `type` (`video`, `gifv`, `iframe`, `link`, …), `url`, `title`, `provider`,
  `description`, `image[]`, `video[]`. Klient nie musi sam rozpoznawać YouTube ani pobierać metadanych.
- **Miniatura = `image[0]`** (w kliencie WWW to plakat odtwarzacza albo obrazek karty). Dla terminala
  wystarczy karta: dostawca, tytuł, miniatura i adres do otwarcia.
- **Załącznik wideo** przychodzi w znaczniku `poorchat.net/attachment` jako `type: video` z `video[{url,type}]`
  i ewentualnie `image[]` (podgląd); plik leży na `cdn.poorchat.net`.
- Tryb kanału `e` wyłącza osadzenia, a tekst w `<…>` nie dostaje podglądu — wtedy zostaje sam link.

**Sprawdzenie na tej maszynie (WSL2, Ubuntu 22.04, 2026-12-05, tylko odczyt, nic nie było otwierane):**

| Polecenie | Wynik |
|---|---|
| `wslview` (pakiet `wslu`) | **brak**, pakiet `wslu` niezainstalowany |
| `xdg-open` | jest (`/usr/bin/xdg-open`), ale bez `wslu` i bez `$BROWSER` nie ma skąd wiedzieć o przeglądarce Windows — nieprzydatny |
| `explorer.exe` | jest (`/mnt/c/WINDOWS/explorer.exe`) |
| `cmd.exe` | jest; start procesu ok. **0,06 s** |
| `powershell.exe` | jest (Windows PowerShell 5.1); start bez profilu ok. **0,26 s**; `pwsh.exe` brak |
| `rundll32.exe` | jest (`system32`) |
| `mpv` / `mpv.exe` / `vlc.exe` | **brak** w WSL i w `PATH` Windows (`where mpv vlc` — nic); brak w `Program Files` |
| **MPC-HC** | **zainstalowany:** `C:\Program Files\MPC-HC\mpc-hc64.exe`, wersja 1.9.22 (rozwidlenie clsid2) |
| `yt-dlp` | w WSL brak; **po stronie Windows jest** `yt-dlp.exe` 2025.11.12 (Python 3.11, w `PATH` Windows) |
| `ffmpeg` | po stronie Windows jest (pakiet winget `Gyan.FFmpeg`, 8.0.1) |
| Domyślna przeglądarka | `ChromeHTML` (Chrome), interop WSL włączony |

## Rozważane opcje
1. **Karta z miniaturą + klawisz otwierający w domyślnej przeglądarce Windows.** Miniatura z `EMBED.image[0]`
   (albo podglądu załącznika) rysowana jak obrazki z M2. Otwieranie przez narzędzie Windows dostępne
   z WSL bez instalacji: `rundll32.exe url.dll,FileProtocolHandler <url>`, `explorer.exe <url>`
   albo `cmd.exe /c start "" <url>`. Plusy: zero instalacji, działa dla każdego dostawcy (YouTube, Twitch, Kick,
   pliki z CDN), w przeglądarce użytkownik jest zalogowany do YouTube. Minusy: przeglądarka to właśnie to,
   co zjada RAM (problem z [vision](../vision.md)); `cmd.exe` interpretuje `&` i `^` w adresie, więc wymaga
   starannego cytowania; `explorer.exe` zwraca kod wyjścia 1 nawet przy sukcesie.
2. **Karta z miniaturą + zewnętrzny odtwarzacz Windows.** Pierwotnie `mpv.exe` + `yt-dlp`; **mpv nie jest zainstalowany**,
   ale jest MPC-HC 1.9.22 i `yt-dlp.exe` w `PATH` Windows (MPC-HC z clsid2 umie odtwarzać adresy YouTube przez `yt-dlp` —
   do potwierdzenia testem). Plusy: lżejsze niż karta przeglądarki, okno tylko z filmem. Minusy: zależność od zainstalowanych
   programów i aktualnego `yt-dlp` (YouTube często psuje ekstraktory), brak czatu YouTube i logowania, nie każdy dostawca działa.
3. **Sam link tekstowy**, bez miniatury. Plusy: najprostsze. Minusy: gubi tytuł i miniaturę, które serwer i tak dostarcza za darmo.

## Kryteria decyzji
- Liczba kroków od zobaczenia linku do oglądania.
- Czy rozwiązanie wymaga instalowania czegoś na Windowsie.

## Decyzja
**Decyzja (zaakceptowana 2026-12-05):** opcja 1 jako domyślna — **karta z miniaturą z `EMBED`
i jeden klawisz otwierający adres w domyślnej przeglądarce Windows** — z **konfigurowalnym poleceniem odtwarzacza**
(opcja 2) jako drugim, opcjonalnym klawiszem.

Uzasadnienie względem kryteriów:
- **Kroki:** wybór wiadomości + jeden klawisz; serwer daje tytuł i miniaturę, więc nie trzeba niczego rozpoznawać po stronie klienta.
- **Instalacje:** opcja 1 nie wymaga niczego — `rundll32.exe`, `explorer.exe` i `cmd.exe` są na tej maszynie, a `wslview` nie ma.
  Domyślny opener: `rundll32.exe url.dll,FileProtocolHandler <url>` (przekazuje adres bez interpretera poleceń, więc
  `&` w adresie YouTube nie wymaga cytowania); zapasowy: `explorer.exe <url>`. Wybór potwierdza test w M4.
- **Odtwarzacz:** mpv nie jest zainstalowany, więc nie może być domyślny. MPC-HC + `yt-dlp.exe` już są, więc drugi klawisz
  z poleceniem w konfiguracji (np. `player = ["/mnt/c/Program Files/MPC-HC/mpc-hc64.exe", "{url}"]`) kosztuje niewiele
  i nie wymaga instalacji; gdy polecenie nie jest ustawione, klawisz po prostu otwiera przeglądarkę.

## Konsekwencje
- **M2:** renderer miniatur obsługuje też `EMBED.image[0]` i podgląd załącznika wideo (ten sam kod co obrazki).
  Karta: dostawca, tytuł, miniatura; przy trybie kanału `e` albo bez `EMBED` — sam link.
- **M1/M2:** model wiadomości przechowuje `embeds[]` dopisywane późniejszą komendą `EMBED` po `msgid` (wiadomość może się przerysować).
- **M4:** moduł `opener` (wywołanie przez `std::process::Command`, nigdy przez powłokę):
  - przepuszcza tylko adresy `http`/`https` bez znaków sterujących (adres pochodzi od obcych użytkowników);
  - nie blokuje interfejsu (proces w tle, wynik ignorowany poza błędem uruchomienia);
  - test ręczny: link YouTube z `&t=`, link `pancernik.info/youtube/<id>`, plik MP4 z `cdn.poorchat.net`.
- **M4, opcjonalnie:** klawisz „odtwarzacz” z poleceniem z konfiguracji; sprawdzić, czy MPC-HC 1.9.22 faktycznie odtwarza YouTube przez `yt-dlp`.
- Do sprawdzenia w podsłuchu (research 05): czy linki `pancernik.info/youtube/<id>` dostają `EMBED` i jakich dostawców serwer rozpoznaje.
- Uruchomienie poza WSL (zwykły Linux) wymaga innego openera (`xdg-open`) — poza zakresem, ale moduł `opener` powinien to umożliwiać.
