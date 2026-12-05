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

# Kwadrat Sixel: kolor RGB w procentach, bok w pikselach (wielokrotność 6).
sixel_square() {
  local r=$1 g=$2 b=$3 size=$4 rows i out
  rows=$(( size / 6 ))
  out="${ESC}Pq\"1;1;${size};${size}#1;2;${r};${g};${b}#1"
  for (( i = 0; i < rows; i++ )); do
    out+="!${size}~"
    (( i < rows - 1 )) && out+="-"
  done
  printf '%s%s\\' "$out" "$ESC"
}

echo "=== poorterm term_probe $(date -Iseconds)"
echo "TERM=$TERM WT_SESSION=${WT_SESSION:+tak} COLORTERM=${COLORTERM:-} cols=$(tput cols) lines=$(tput lines)"

da1=$(query "${ESC}[c" c)
echo "DA1:          $da1"
case "$da1" in *";4;"*|*";4c"*) echo "Sixel w DA1:  TAK" ;; *) echo "Sixel w DA1:  NIE (atrybut 4 nieobecny)" ;; esac
echo "Komórka px:   $(query "${ESC}[16t" t)   (oczekiwane ESC[6;<wys>;<szer>t)"
echo "Okno px:      $(query "${ESC}[14t" t)   (oczekiwane ESC[4;<wys>;<szer>t)"
echo "Okno znaki:   $(query "${ESC}[18t" t)"
echo

echo "=== Test 1: Sixel w linii tekstu (emotka 1 wiersz ~ 18 px, 2 wiersze ~ 36 px)"
printf 'przed '; sixel_square 100 20 20 18; printf ' po (18 px)\n'
printf 'przed '; sixel_square 20 80 100 36; printf ' po (36 px)\n'
echo "Czy tekst „po” jest w tej samej linii, tuż za kwadratem? Zrób zrzut."
echo
read -r -p "Enter = Test 2 (przewijanie, 80 linii z obrazkami)..." _ < /dev/tty

echo "=== Test 2: przewijanie"
for i in $(seq 1 80); do
  if (( i % 5 == 0 )); then
    printf 'linia %02d ' "$i"; sixel_square 100 60 0 18; printf ' emotka\n'
  else
    printf 'linia %02d zwykły tekst czatu, bez obrazków\n' "$i"
  fi
done
echo "Przewiń okno w górę i w dół (kółko myszy / Shift+PgUp)."
echo "Czy kwadraty przesuwają się razem z tekstem? Czy zostają ślady? Zrób zrzut."
echo
read -r -p "Enter = Test 3 (wydajność: 200 obrazków)..." _ < /dev/tty

echo "=== Test 3: wydajność"
start=$(date +%s%N)
for i in $(seq 1 200); do sixel_square $(( i % 100 )) 50 50 18; (( i % 20 == 0 )) && printf '\n'; done
end=$(date +%s%N)
echo "200 obrazków 18 px: $(( (end - start) / 1000000 )) ms"
echo "=== koniec — skopiuj wszystko od linii 'poorterm term_probe' do czatu"
