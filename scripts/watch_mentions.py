#!/usr/bin/env python3
"""Czytnik wzmianek i odpowiedzi do mnie na kanale Poorchata. Tylko odczyt (GET), bez logowania.

Użycie:
  python scripts/watch_mentions.py --nick Wotan91 [--channel pancernik] [--interval 120] [--log PLIK]

Bez --interval sprawdza raz i kończy (do harmonogramu zadań). Z --interval działa w pętli.
Nic nie wysyła na kanał. Zapamiętuje, które wiadomości już pokazał (poza repo: $XDG_CACHE_HOME/poorterm).

Wzmianka: nick jako osobne słowo w treści, bez rozróżniania wielkości liter.
Odpowiedź do mnie: wiadomość odpowiada na wiadomość, której autorem jest nick.
To heurystyka, dopóki nie zamknięto research/10-mentions-and-sound.md.
"""

import argparse
import json
import os
import re
import sys
import time
import urllib.parse
import urllib.request
from datetime import datetime
from pathlib import Path

API = "https://poorchat.net/api"
TIMEOUT = 15
MAX_SEEN = 500
KIND_MENTION = "WZMIANKA"
KIND_REPLY = "ODPOWIEDŹ DO CIEBIE"


def state_path() -> Path:
    base = os.environ.get("XDG_CACHE_HOME") or str(Path.home() / ".cache")
    return Path(base) / "poorterm" / "watch_mentions_seen.json"


def http_get_json(url: str):
    req = urllib.request.Request(url, headers={"User-Agent": "poorterm-watch/1"})
    with urllib.request.urlopen(req, timeout=TIMEOUT) as resp:
        return json.loads(resp.read().decode("utf-8"))


def channel_id(name: str) -> int:
    bare = name.lstrip("#")
    if not re.fullmatch(r"[A-Za-z0-9_-]+", bare):
        raise ValueError(f"nazwa kanału: {name}")
    data = http_get_json(f"{API}/channels?" + urllib.parse.urlencode({"name": bare}))
    item = data[0] if isinstance(data, list) and data else data
    if not isinstance(item, dict) or "id" not in item:
        raise RuntimeError("brak kanału")
    return int(item["id"])


def latest_messages(cid: int) -> list:
    data = http_get_json(f"{API}/channels/{cid}/messages")
    return data if isinstance(data, list) else []


def is_mention(text: str, nick: str) -> bool:
    pattern = rf"(?<!\w){re.escape(nick)}(?!\w)"
    return re.search(pattern, text, re.IGNORECASE) is not None


def classify(item: dict, nick: str):
    """Zwraca rodzaj zdarzenia albo None. Moje własne i komunikaty NOTICE są pomijane."""
    if item.get("type") == "NOTICE":
        return None
    author = ((item.get("user") or {}).get("name")) or ""
    if author.casefold() == nick.casefold():
        return None
    parent = item.get("parent") or {}
    parent_author = ((parent.get("user") or {}).get("name")) or ""
    if parent_author and parent_author.casefold() == nick.casefold():
        return KIND_REPLY
    if is_mention(item.get("message") or "", nick):
        return KIND_MENTION
    return None


def format_time(created_at: str) -> str:
    try:
        dt = datetime.fromisoformat(created_at.replace("Z", "+00:00"))
        return dt.astimezone().strftime("%H:%M")
    except (ValueError, AttributeError):
        return "--:--"


def format_line(item: dict, kind: str) -> str:
    author = ((item.get("user") or {}).get("name")) or "?"
    text = item.get("message") or ""
    return f"[{format_time(item.get('created_at', ''))}] {kind}: {author}: {text}"


def load_seen(path: Path):
    """Lista ID w kolejności pokazania; None, gdy plik jeszcze nie istnieje (pierwsze uruchomienie)."""
    if not path.exists():
        return None
    return json.loads(path.read_text(encoding="utf-8"))


def save_seen(path: Path, ids: list) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(ids[-MAX_SEEN:], ensure_ascii=False), encoding="utf-8")


def run_once(args, cid: int) -> int:
    items = sorted(latest_messages(cid), key=lambda it: it.get("created_at", ""))
    path = state_path()
    seen_list = load_seen(path)
    first_run = seen_list is None
    seen = set(seen_list or [])

    hits = []
    for item in items:
        if item.get("id") in seen:
            continue
        kind = classify(item, args.nick)
        if kind:
            hits.append((item, kind))
    if first_run:
        # Pierwszy start: nie zalewamy okna całą historią, tylko ostatnimi trafieniami.
        hits = hits[-args.initial:]

    out_lines = [format_line(item, kind) for item, kind in hits]
    for line in out_lines:
        print(line, flush=True)
    if args.log and out_lines:
        with open(args.log, "a", encoding="utf-8") as f:
            f.write("\n".join(out_lines) + "\n")

    # Zachowujemy kolejność: stare ID z przodu, nowe za nimi (przycinanie usuwa najstarsze).
    new_ids = [it.get("id") for it in items if it.get("id") and it.get("id") not in seen]
    save_seen(path, list(seen_list or []) + new_ids)
    if first_run:
        print(f"(pierwsze uruchomienie: zapisano stan {len(items)} wiadomości)", file=sys.stderr)
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="Wzmianki i odpowiedzi do mnie (tylko odczyt).")
    parser.add_argument("--nick", default=os.environ.get("POORTERM_USER"), help="mój nick na czacie")
    parser.add_argument("--channel", default="pancernik", help="kanał bez # albo z #")
    parser.add_argument("--interval", type=int, default=0, help="sekundy między sprawdzeniami (0 = raz)")
    parser.add_argument("--initial", type=int, default=5, help="ile trafień pokazać przy pierwszym uruchomieniu")
    parser.add_argument("--log", default="", help="plik, do którego dopisywać trafienia")
    args = parser.parse_args()
    if not args.nick:
        print("podaj --nick albo ustaw POORTERM_USER", file=sys.stderr)
        return 2
    # Konsola Windows domyślnie nie czyta UTF-8: wymuszamy go, żeby polskie znaki się wyświetlały.
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")

    if args.interval <= 0:
        try:
            return run_once(args, channel_id(args.channel))
        except Exception as e:  # noqa: BLE001 - skrypt ma nie wywracać harmonogramu
            print(f"błąd: {e}", file=sys.stderr)
            return 1
    # Pętla: ID kanału pobieramy raz (zapytanie tylko o wiadomości co cykl), dopóki się nie uda.
    cid = None
    while True:
        try:
            if cid is None:
                cid = channel_id(args.channel)
            run_once(args, cid)
        except Exception as e:  # noqa: BLE001
            print(f"błąd: {e}", file=sys.stderr, flush=True)
            cid = None if isinstance(e, (ValueError, RuntimeError)) else cid
        time.sleep(args.interval)


if __name__ == "__main__":
    sys.exit(main())
