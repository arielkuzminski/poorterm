#!/usr/bin/env python3
"""Research 09 / ADR-0005: logowanie tokenem REST zamiast LOGIN z hasłem.

Token i hasło nigdy nie są wypisywane ani logowane. Token trafia do ~/.local/state/poorterm/token (600).

Użycie (hasło z POORTERM_USER / POORTERM_PASSWORD):
    python3 scripts/auth_token.py login           # POST /api/auth/login → zapis tokenu (402 → kod z e-maila)
    python3 scripts/auth_token.py verify <kod>    # POST /api/v2/auth/email/verify po 402
    python3 scripts/auth_token.py check           # /api/users/@me i starsza strona historii z tokenem
    python3 scripts/auth_token.py irc [--bad]     # AUTHORIZATION <token> w IRC (log w cache/, token jako ***)
"""
import base64
import json
import os
import sys
import time
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

sys.path.insert(0, os.path.dirname(__file__))

API = "https://poorchat.net/api"
STATE_DIR = Path.home() / ".local" / "state" / "poorterm"
TOKEN_PATH = STATE_DIR / "token"
PENDING_EMAIL_PATH = STATE_DIR / "pending-email"
USER_AGENT = "poorterm-research"


def save_secret(path: Path, value: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    os.chmod(path.parent, 0o700)
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as f:
        f.write(value)
    os.chmod(path, 0o600)


def _iso(ts) -> str | None:
    if not isinstance(ts, (int, float)):
        return None
    return datetime.fromtimestamp(ts, timezone.utc).isoformat()


def describe_token(token: str) -> dict:
    """Opis tokenu bez jego treści: rodzaj, długość, dla JWT tylko daty iat/exp."""
    parts = token.split(".")
    if len(parts) == 3:
        try:
            pad = "=" * (-len(parts[1]) % 4)
            payload = json.loads(base64.urlsafe_b64decode(parts[1] + pad))
            return {"kind": "jwt", "length": len(token), "iat": _iso(payload.get("iat")),
                    "exp": _iso(payload.get("exp")), "claims": sorted(payload.keys())}
        except (ValueError, json.JSONDecodeError):
            pass
    return {"kind": "opaque", "length": len(token), "charset": "alnum" if token.isalnum() else "mixed"}


def request(method: str, url: str, body: dict | None = None, token: str | None = None) -> tuple[int, dict | list | None, dict]:
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("User-Agent", USER_AGENT)
    req.add_header("Accept", "application/json")
    if data is not None:
        req.add_header("Content-Type", "application/json")
    if token:
        req.add_header("Authorization", token)
    try:
        with urllib.request.urlopen(req, timeout=20) as resp:
            status, raw, headers = resp.status, resp.read(), dict(resp.headers)
    except urllib.error.HTTPError as e:
        status, raw, headers = e.code, e.read(), dict(e.headers)
    try:
        return status, json.loads(raw) if raw else None, headers
    except json.JSONDecodeError:
        return status, None, headers


def _keys(obj) -> list:
    return sorted(obj.keys()) if isinstance(obj, dict) else []


def cmd_login() -> int:
    user, password = os.environ.get("POORTERM_USER"), os.environ.get("POORTERM_PASSWORD")
    if not user or not password:
        print("Brak POORTERM_USER / POORTERM_PASSWORD.", file=sys.stderr)
        return 2
    status, data, _ = request("POST", f"{API}/auth/login", {"name": user, "password": password})
    print(f"POST /auth/login → {status}, klucze odpowiedzi: {_keys(data)}")
    if status == 200 and isinstance(data, dict) and data.get("token"):
        save_secret(TOKEN_PATH, data["token"])
        print(f"Token zapisany w {TOKEN_PATH} (600): {describe_token(data['token'])}")
        return 0
    if status == 402 and isinstance(data, dict):
        if data.get("email"):
            save_secret(PENDING_EMAIL_PATH, data["email"])
        print("Serwer wymaga 6-cyfrowego kodu z e-maila: python3 scripts/auth_token.py verify <kod>")
        return 3
    if isinstance(data, dict) and "errors" in data:
        print(f"Błędy (tylko nazwy pól): {_keys(data['errors'])}")
    return 1


def cmd_verify(code: str) -> int:
    if not PENDING_EMAIL_PATH.exists():
        print("Brak oczekującej weryfikacji (najpierw login).", file=sys.stderr)
        return 2
    email = PENDING_EMAIL_PATH.read_text().strip()
    status, data, _ = request("POST", f"{API}/v2/auth/email/verify", {"email": email, "code": code.replace(" ", "")})
    print(f"POST /v2/auth/email/verify → {status}, klucze: {_keys(data)}")
    if status == 200 and isinstance(data, dict) and data.get("token"):
        save_secret(TOKEN_PATH, data["token"])
        PENDING_EMAIL_PATH.unlink()
        print(f"Token zapisany w {TOKEN_PATH} (600): {describe_token(data['token'])}")
        return 0
    return 1


def read_token() -> str:
    return TOKEN_PATH.read_text().strip()


def cmd_check() -> int:
    token = read_token()
    print(f"Token: {describe_token(token)}")
    status, data, _ = request("GET", f"{API}/users/@me", token=token)
    print(f"GET /users/@me → {status}, klucze: {_keys(data)}")
    status, latest, _ = request("GET", f"{API}/channels/24/messages")
    print(f"GET /channels/24/messages (bez tokenu) → {status}, {len(latest) if isinstance(latest, list) else '-'} wiadomości")
    if isinstance(latest, list) and latest:
        oldest = latest[0]["id"]
        for tok, label in [(None, "bez tokenu"), (token, "z tokenem")]:
            st, page, _ = request("GET", f"{API}/channels/24/messages?uuid={oldest}&direction=up", token=tok)
            span = ""
            if isinstance(page, list) and page:
                span = f", od {page[0].get('created_at')} do {page[-1].get('created_at')}"
            print(f"GET …?uuid=<najstarsza>&direction=up ({label}) → {st}, "
                  f"{len(page) if isinstance(page, list) else '-'} wiadomości{span}")
    return 0


def cmd_irc(bad: bool) -> int:
    from irc_capture import Capture, chunk_caps, redact
    token = "x" * 40 if bad else read_token()
    out = Path(__file__).resolve().parent.parent / "cache" / f"authirc-{'bad-' if bad else ''}{datetime.now():%Y%m%d-%H%M%S}.log"
    s = Capture(out)
    print(f"Log: {out}")
    s.connect()
    s.send("CAP LS 302")
    s.send("USER poorterm 0 * :poorterm auth test")
    offered = []
    for msg in s.lines(time.monotonic() + 30):
        if msg.command == "CAP" and len(msg.params) >= 3 and msg.params[1] == "LS":
            offered += [c.split("=", 1)[0] for c in msg.params[-1].split()]
            if msg.params[2] != "*":
                break
    for chunk in chunk_caps([c for c in offered if c != "poorchat.net/shadowban"]):
        s.send(f"CAP REQ :{chunk}")
    list(s.lines(time.monotonic() + 2))
    s.send("CAP END")
    for msg in s.lines(time.monotonic() + 30):
        if msg.command == "001":
            break
    s.send(f"AUTHORIZATION {token}")
    for msg in s.lines(time.monotonic() + 8):
        if msg.command not in ("PING", "422"):
            print("  << " + redact(f"{msg.prefix or ''} {msg.command} {' '.join(msg.params)}")[:160])
    s.send("JOIN #pancernik3")
    for msg in s.lines(time.monotonic() + 3):
        if msg.command in ("JOIN", "SUBSCRIPTION", "NOTICE", "403", "404", "474"):
            print(f"  << {msg.command} {' '.join(msg.params)[:120]}")
    s.send("QUIT :auth test done")
    list(s.lines(time.monotonic() + 1))
    return 0


def main() -> int:
    args = sys.argv[1:]
    if not args:
        print(__doc__)
        return 2
    if args[0] == "login":
        return cmd_login()
    if args[0] == "verify" and len(args) > 1:
        return cmd_verify(" ".join(args[1:]))
    if args[0] == "check":
        return cmd_check()
    if args[0] == "irc":
        return cmd_irc("--bad" in args)
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main())
