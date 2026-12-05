#!/usr/bin/env python3
"""Pasywny podsłuch IRC Poorchata do researchu (01, 02, 06, 07, 09).

Łączy się po TLS, żąda CAP, loguje się kontem z POORTERM_USER / POORTERM_PASSWORD,
wchodzi na kanał i zapisuje surowe linie do cache/capture-*.log.

Tylko odczyt: każda linia wychodząca przechodzi przez ensure_allowed(), który
odrzuca wszystko poza rejestracją, logowaniem (LOGIN, AUTHORIZATION), JOIN, PONG i QUIT.
Hasło i token nigdy nie trafiają do logu (redact()).

Użycie:
    python3 scripts/irc_capture.py [--channel '#pancernik'] [--duration 3600] [--caps all|lista]
"""
import argparse
import os
import re
import socket
import ssl
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

sys.path.insert(0, os.path.dirname(__file__))
from irctags import parse_line  # noqa: E402

HOST = "irc.poorchat.net"
PORT = 6697
SERVICE = "Poorchat"
_LOGIN_RE = re.compile(rf"^(PRIVMSG {SERVICE} :LOGIN \S+) .*$")
# Bez kotwicy: serwer z CAP echo-message odsyła linię LOGIN z prefiksem i znacznikami.
_LOGIN_ANYWHERE_RE = re.compile(rf"(PRIVMSG {SERVICE} :LOGIN \S+) .*$")
# AUTHORIZATION <token> — logowanie tokenem REST (research 09, ADR-0005).
_AUTH_ANYWHERE_RE = re.compile(r"(\bAUTHORIZATION) :?\S+")
_ALLOWED_COMMANDS = {"CAP", "USER", "PONG", "JOIN", "QUIT", "AUTHORIZATION"}


class ReadOnlyViolation(Exception):
    """Próba wysłania linii, która mogłaby coś zmienić na kanale."""


def ensure_allowed(line: str) -> None:
    if "\r" in line or "\n" in line:
        raise ReadOnlyViolation("linia zawiera znak końca wiersza")
    if line.startswith("@"):
        raise ReadOnlyViolation("znaczniki klienta są zabronione")
    command = line.split(" ", 1)[0].upper()
    if command in _ALLOWED_COMMANDS:
        return
    if command == "PRIVMSG" and _LOGIN_RE.match(line):
        return
    raise ReadOnlyViolation(f"zabroniona komenda wychodząca: {command}")


def is_login_reply(msg) -> bool:
    """Odpowiedź serwisu na LOGIN: `NOTICE <nick> LOGIN :<treść>` (research 09)."""
    return msg.command == "NOTICE" and "LOGIN" in msg.params[1:]


def redact(line: str) -> str:
    return _AUTH_ANYWHERE_RE.sub(r"\1 ***", _LOGIN_ANYWHERE_RE.sub(r"\1 ***", line))


class Capture:
    def __init__(self, log_path: Path):
        self.log = open(log_path, "a", encoding="utf-8", buffering=1)
        os.chmod(log_path, 0o600)
        self.sock = None
        self.buffer = b""

    def write_log(self, direction: str, line: str) -> None:
        stamp = datetime.now(timezone.utc).isoformat(timespec="milliseconds")
        self.log.write(f"{stamp} {direction} {line}\n")

    def connect(self) -> None:
        raw = socket.create_connection((HOST, PORT), timeout=30)
        self.sock = ssl.create_default_context().wrap_socket(raw, server_hostname=HOST)
        self.sock.settimeout(5)
        self.write_log("**", f"connected {HOST}:{PORT} {self.sock.version()}")

    def send(self, line: str) -> None:
        ensure_allowed(line)
        self.sock.sendall(line.encode("utf-8") + b"\r\n")
        self.write_log(">>", redact(line))

    def lines(self, deadline: float):
        """Zwraca kolejne linie od serwera do upływu terminu; odpowiada na PING."""
        while time.monotonic() < deadline:
            try:
                chunk = self.sock.recv(65536)
            except socket.timeout:
                continue
            if not chunk:
                self.write_log("**", "connection closed by server")
                return
            self.buffer += chunk
            while b"\r\n" in self.buffer:
                raw, self.buffer = self.buffer.split(b"\r\n", 1)
                line = raw.decode("utf-8", errors="replace")
                self.write_log("<<", redact(line))
                msg = parse_line(line)
                if msg.command == "PING":
                    self.send("PONG :" + (msg.params[-1] if msg.params else ""))
                yield msg


def chunk_caps(caps: list[str], limit: int = 400) -> list[str]:
    chunks, current = [], ""
    for cap in caps:
        if current and len(current) + 1 + len(cap) > limit:
            chunks.append(current)
            current = cap
        else:
            current = f"{current} {cap}".strip()
    if current:
        chunks.append(current)
    return chunks


def run(args) -> int:
    user = os.environ.get("POORTERM_USER")
    password = os.environ.get("POORTERM_PASSWORD")
    if not user or not password:
        print("Brak POORTERM_USER / POORTERM_PASSWORD w środowisku.", file=sys.stderr)
        return 2

    out_dir = Path(__file__).resolve().parent.parent / "cache"
    out_dir.mkdir(exist_ok=True)
    log_path = out_dir / f"capture-{datetime.now():%Y%m%d-%H%M}.log"
    cap = Capture(log_path)
    print(f"Log: {log_path}")
    cap.connect()
    end = time.monotonic() + args.duration

    cap.send("CAP LS 302")
    cap.send("USER poorterm 0 * :poorterm research")

    # 1. Zbieramy pełną listę CAP (odpowiedź może być wielowierszowa, z '*').
    offered = []
    for msg in cap.lines(time.monotonic() + 30):
        if msg.command == "CAP" and len(msg.params) >= 3 and msg.params[1] == "LS":
            offered += [c.split("=", 1)[0] for c in msg.params[-1].split()]
            if msg.params[2] != "*":
                break
    wanted = offered if args.caps == "all" else [c for c in args.caps.split(",") if c in offered]
    for chunk in chunk_caps(wanted):
        cap.send(f"CAP REQ :{chunk}")
    pending = len(chunk_caps(wanted))
    for msg in cap.lines(time.monotonic() + 30):
        if msg.command == "CAP" and len(msg.params) >= 2 and msg.params[1] in ("ACK", "NAK"):
            pending -= 1
            if pending <= 0:
                break
    cap.send("CAP END")

    # 2. Czekamy na powitanie (001), logujemy się i wchodzimy na kanał.
    for msg in cap.lines(time.monotonic() + 30):
        if msg.command == "001":
            break
    cap.send(f"PRIVMSG {SERVICE} :LOGIN {user} {password}")
    for msg in cap.lines(time.monotonic() + 30):
        if is_login_reply(msg):
            break
    cap.send(f"JOIN {args.channel}")

    # 3. Słuchamy do końca czasu.
    count = 0
    for _ in cap.lines(end):
        count += 1
    try:
        cap.send("QUIT :research capture done")
    except OSError:
        pass
    cap.write_log("**", f"done, {count} lines after join")
    print(f"Gotowe: {count} linii po wejściu na kanał. Log: {log_path}")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--channel", default="#pancernik")
    parser.add_argument("--duration", type=int, default=3600, help="czas podsłuchu w sekundach")
    parser.add_argument("--caps", default="all", help="'all' albo lista CAP po przecinku")
    return run(parser.parse_args())


if __name__ == "__main__":
    sys.exit(main())
