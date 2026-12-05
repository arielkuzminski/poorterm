#!/usr/bin/env bash
# Uruchamia polecenie w NOWYM oknie Windows Terminal, robi zrzut tego okna do PNG i je zamyka.
# Pozwala Claude samodzielnie sprawdzać grafikę (Sixel) bez ręcznych zrzutów użytkownika.
#
# Użycie: scripts/wt_snapshot.sh <nazwa> <opóźnienie_s> <polecenie...>
#   Wynik: cache/screens/<nazwa>.png
# Przykład: scripts/wt_snapshot.sh probe 4 env PROBE_AUTO=1 scripts/term_probe.sh
set -euo pipefail

name=$1; delay=$2; shift 2
root=$(cd "$(dirname "$0")/.." && pwd)
out_dir="$root/cache/screens"; mkdir -p "$out_dir"
title="poorterm-snap-$name-$$"
done_flag="$out_dir/.$title.done"
png="$out_dir/$name.png"
rm -f "$done_flag" "$png"

# Polecenie w oknie zapisujemy do pliku: wt.exe traktuje ';' w wierszu poleceń jako separator
# własnych podpoleceń, więc nie da się przekazać skryptu wprost.
# Po wykonaniu okno czeka na sygnał zakończenia (max 120 s), żeby nie zniknęło przed zrzutem.
runner="$out_dir/.$title.sh"
{
  printf 'cd %q\n' "$root"
  printf '%q ' "$@"; printf '\n'
  printf 'for i in $(seq 1 240); do [ -f %q ] && break; sleep 0.5; done\n' "$done_flag"
  printf 'rm -f %q\n' "$runner"
} > "$runner"

wt.exe -w new --title "$title" --suppressApplicationTitle \
  wsl.exe -d "${WSL_DISTRO_NAME:-Ubuntu}" -- bash "$runner" >/dev/null 2>&1 &

sleep "$delay"
status=0
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$(wslpath -w "$root/scripts/wt_capture.ps1")" \
  -Title "$title" -Out "$(wslpath -w "$png")" | tr -d '\r' || status=$?
touch "$done_flag"
sleep 1; rm -f "$done_flag"
[ "$status" -eq 0 ] && [ -f "$png" ] && echo "$png"
exit "$status"
