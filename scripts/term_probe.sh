#!/usr/bin/env bash
# Sonda terminala do researchu 08 — uruchamiać BEZPOŚREDNIO w Windows Terminal (nie przez Claude).
# Sprawdza: wsparcie Sixel (DA1), rozmiar komórki i okna w pikselach, Sixel w linii tekstu
# oraz zachowanie obrazków przy przewijaniu. Wynik wklej do czatu, zrzuty do inbox/screens/.
set -u

if [ ! -t 0 ] || [ ! -t 1 ]; then
  echo "To nie jest interaktywny terminal. Uruchom w Windows Terminal." >&2
  exit 1
fi

ESC=$'\e'
AUTO=${PROBE_AUTO:-0}   # PROBE_AUTO=1: bez pytań o Enter (zrzuty robi scripts/wt_snapshot.sh)
ONLY=${PROBE_ONLY:-}    # PROBE_ONLY=1|2|3|4: tylko wybrany test

pause() { [ "$AUTO" = 1 ] && return 0; read -r -p "$1" _ < /dev/tty; }
want() { [ -z "$ONLY" ] || [ "$ONLY" = "$1" ]; }
OLD_STTY=$(stty -g)
trap 'stty "$OLD_STTY"' EXIT

# Wysyła zapytanie i czyta odpowiedź do znaku kończącego.
query() {
  local seq=$1 terminator=$2 reply=""
  stty -echo -icanon min 0 time 10
  printf '%s' "$seq" > /dev/tty
  IFS= read -r -s -d "$terminator" -t 2 reply < /dev/tty || true
  stty "$OLD_STTY"
  printf '%q' "${reply}${terminator}"
}

# Prostokąt Sixel w jednym kolorze (RGB w procentach), dowolna wysokość (pas Sixel = 6 px).
sixel_rect() {
  local r=$1 g=$2 b=$3 w=$4 h=$5 full rem i out last
  full=$(( h / 6 )); rem=$(( h % 6 ))
  out="${ESC}Pq\"1;1;${w};${h}#1;2;${r};${g};${b}#1"
  for (( i = 0; i < full; i++ )); do
    out+="!${w}~"
    (( i < full - 1 || rem > 0 )) && out+="-"
  done
  if (( rem > 0 )); then
    last=$(printf "\\$(printf '%03o' $(( 63 + (1 << rem) - 1 )))")
    out+="!${w}${last}"
  fi
  printf '%s%s\\' "$out" "$ESC"
}

# Emotka: obrazek na `rows` wierszy i `cols` kolumn, potem kursor za obrazek (CUF).
# Windows Terminal zostawia kursor na początku obrazka w jego ostatnim wierszu.
emote() {
  local r=$1 g=$2 b=$3 rows=${4:-1} cols
  cols=$(( (rows * CELL_H + CELL_W - 1) / CELL_W ))
  sixel_rect "$r" "$g" "$b" $(( cols * CELL_W )) $(( rows * CELL_H ))
  printf '%s[%dC' "$ESC" "$cols"
}

echo "=== poorterm term_probe v2 $(date -Iseconds)"
echo "TERM=$TERM WT_SESSION=${WT_SESSION:+tak} COLORTERM=${COLORTERM:-} cols=$(tput cols) lines=$(tput lines)"

da1=$(query "${ESC}[c" c)
echo "DA1:          $da1"
case "$da1" in *";4;"*|*";4c"*) echo "Sixel w DA1:  TAK" ;; *) echo "Sixel w DA1:  NIE (atrybut 4 nieobecny)" ;; esac
cell=$(query "${ESC}[16t" t)
echo "Komórka px:   $cell"
echo "Okno px:      $(query "${ESC}[14t" t)"
CELL_H=$(sed -E 's/.*\[6;([0-9]+);([0-9]+)t.*/\1/' <<<"$cell"); CELL_W=$(sed -E 's/.*\[6;([0-9]+);([0-9]+)t.*/\2/' <<<"$cell")
[[ $CELL_H =~ ^[0-9]+$ && $CELL_W =~ ^[0-9]+$ ]] || { CELL_H=20; CELL_W=10; echo "(nie odczytano komórki, przyjmuję 10x20)"; }
echo "Przyjęta komórka: ${CELL_W}x${CELL_H} px"
echo

want 1 && {
echo "=== Test 1: emotki w linii tekstu"
printf 'A: tekst '; emote 100 20 20; printf ' w środku '; emote 20 80 100; emote 100 80 0; printf ' dwie obok siebie, koniec\n'
printf 'B: dwa wiersze '; emote 20 80 100 2; printf ' tekst za emotką 2-wierszową\n'
printf 'C: ta linia nie powinna nachodzić na emotkę z B\n'
echo "Oczekiwane: kolorowe kwadraty między słowami, nic nie zamazane. Zrób zrzut."
echo
pause "Enter = Test 2 (czyszczenie spacjami)..."
}

want 2 && {
echo "=== Test 2: czyszczenie obrazka"
printf 'zniknie za 1 s: '; emote 100 0 100; printf '\n'
sleep 1
printf '%s[1A%s[16C    \n' "$ESC" "$ESC"
echo "Czy różowy kwadrat zniknął po nadpisaniu spacjami? (TAK/NIE)"
echo
pause "Enter = Test 3 (przewijanie, 80 linii)..."
}

want 3 && {
echo "=== Test 3: przewijanie"
for i in $(seq 1 80); do
  if (( i % 3 == 0 )); then
    printf 'linia %02d ' "$i"; emote 100 60 0; printf ' emotka '; emote 20 100 40; printf ' druga\n'
  else
    printf 'linia %02d zwykły tekst czatu, bez obrazków\n' "$i"
  fi
done
echo "Przewiń w górę i w dół (kółko myszy / Shift+PgUp)."
echo "Czy kwadraty przesuwają się razem z tekstem? Czy zostają ślady? Zrób zrzut po przewinięciu."
echo
pause "Enter = Test 4 (wydajność)..."
}

want 4 && {
echo "=== Test 4: wydajność, 40 linii po 5 emotek"
start=$(date +%s%N)
for i in $(seq 1 40); do
  printf '%02d ' "$i"
  for j in 1 2 3 4 5; do emote $(( (i * 7 + j * 20) % 100 )) 50 $(( j * 20 )); printf ' '; done
  printf '\n'
done
end=$(date +%s%N)
echo "200 emotek: $(( (end - start) / 1000000 )) ms (czas wysłania; czy rysowanie było płynne?)"
}
echo "=== koniec — skopiuj wszystko od linii 'poorterm term_probe v2' do czatu"
