#!/usr/bin/env python3
"""Testy wysyłania na kanale testowym #pancernik3 (research 02, 07, 09).

Zgoda użytkownika z 2026-12-05: pisać wolno wyłącznie na #pancernik3. Blokada jest w kodzie:
każda linia wychodząca przechodzi przez ensure_test_allowed(), który przepuszcza to, co podsłuch,
plus PRIVMSG/TAGMSG/BATCH (także ze znacznikami klienta) tylko z celem TEST_CHANNEL.

Użycie:
    python3 scripts/irc_send_test.py scenario      # scenariusz testów wysyłania
    python3 scripts/irc_send_test.py bad-login     # odpowiedź serwera na nieistniejące konto
    python3 scripts/irc_send_test.py cleanup <log...>  # usuwa nasze wiadomości testowe z logów sesji
Log: cache/sendtest-YYYYMMDD-HHMM.log (hasło zastąpione ***).
"""
import os
import random
import string
import sys
import time
from datetime import datetime
from pathlib import Path

sys.path.insert(0, os.path.dirname(__file__))
from irc_capture import SERVICE, Capture, ReadOnlyViolation, chunk_caps, ensure_allowed, is_login_reply  # noqa: E402
from irctags import parse_line  # noqa: E402

TEST_CHANNEL = "#pancernik3"
_TAGGABLE = {"PRIVMSG", "TAGMSG", "BATCH"}


def ensure_test_allowed(line: str) -> None:
    if "\r" in line or "\n" in line:
        raise ReadOnlyViolation("linia zawiera znak końca wiersza")
    rest = line
    if line.startswith("@"):
        if " " not in line:
            raise ReadOnlyViolation("same znaczniki bez komendy")
        rest = line.split(" ", 1)[1]
    else:
        try:
            ensure_allowed(line)
            return
        except ReadOnlyViolation:
            pass
    parts = rest.split(" ")
    command = parts[0].upper()
    params = parts[1:]
    if command not in _TAGGABLE:
        raise ReadOnlyViolation(f"zabroniona komenda w teście: {command}")
    if command == "BATCH" and params and params[0].startswith("-"):
        return
    target = params[2] if command == "BATCH" and len(params) >= 3 else (params[0] if params else "")
    if target != TEST_CHANNEL:
        raise ReadOnlyViolation(f"cel spoza kanału testowego: {target!r}")


class TestSession(Capture):
    def send(self, line: str) -> None:
        ensure_test_allowed(line)
        from irc_capture import redact
        self.sock.sendall(line.encode("utf-8") + b"\r\n")
        self.write_log(">>", redact(line))

    def collect(self, seconds: float) -> list:
        return list(self.lines(time.monotonic() + seconds))

    def step(self, name: str) -> None:
        self.write_log("**", f"step: {name}")
        print(f"-- {name}")

    def say(self, text: str, reply: str | None = None, wait: float = 3.0) -> str | None:
        """Wysyła wiadomość z etykietą i zwraca msgid z echa serwera."""
        label = new_label()
        tags = f"label={label}" + (f";+reply={reply}" if reply else "")
        self.send(f"@{tags} PRIVMSG {TEST_CHANNEL} :{text}")
        for msg in self.collect(wait):
            if msg.tags.get("label") == label and msg.command == "PRIVMSG":
                return msg.tags.get("msgid")
        return None


def own_msgids(log_lines) -> list[str]:
    """msgid naszych wiadomości na kanale testowym: echa z etykietą (label) z logu sesji testowej."""
    found = []
    for raw in log_lines:
        parts = raw.rstrip("\n").split(" ", 2)
        if len(parts) < 3 or parts[1] != "<<":
            continue
        msg = parse_line(parts[2])
        if "label" not in msg.tags or "msgid" not in msg.tags:
            continue
        target = msg.params[2] if msg.command == "BATCH" and len(msg.params) >= 3 else (msg.params[0] if msg.params else "")
        if msg.command in ("PRIVMSG", "BATCH") and target == TEST_CHANNEL:
            found.append(msg.tags["msgid"])
    return found


def cleanup(user: str, password: str, log_paths: list[str]) -> int:
    ids = []
    for path in log_paths:
        with open(path, encoding="utf-8") as f:
            ids += [i for i in own_msgids(f) if i not in ids]
    print(f"Do usunięcia: {len(ids)} wiadomości")
    s, ok = open_session("cleanup", user, password, TEST_CHANNEL)
    if not ok:
        return 1
    cleared = set()
    for msgid in ids:
        s.send(f"@label={new_label()} PRIVMSG {TEST_CHANNEL} :.removemessage {msgid}")
        for msg in s.collect(1.0):
            if msg.command == "CLEARMESSAGE" and len(msg.params) >= 2:
                cleared.add(msg.params[1])
    for msg in s.collect(3):
        if msg.command == "CLEARMESSAGE" and len(msg.params) >= 2:
            cleared.add(msg.params[1])
    missing = [i for i in ids if i not in cleared]
    s.send("QUIT :poorterm cleanup done")
    s.collect(1)
    print(f"Usunięte (CLEARMESSAGE): {len(ids) - len(missing)}/{len(ids)}")
    for i in missing:
        print("   bez potwierdzenia:", i)
    return 0 if not missing else 3


def new_label() -> str:
    return "".join(random.choices(string.ascii_lowercase + string.digits, k=8))


def open_session(prefix: str, user: str, password: str, channel: str | None) -> tuple[TestSession, bool]:
    out_dir = Path(__file__).resolve().parent.parent / "cache"
    out_dir.mkdir(exist_ok=True)
    log_path = out_dir / f"{prefix}-{datetime.now():%Y%m%d-%H%M%S}.log"
    s = TestSession(log_path)
    print(f"Log: {log_path}")
    s.connect()
    s.send("CAP LS 302")
    s.send("USER poorterm 0 * :poorterm test")
    offered = []
    for msg in s.lines(time.monotonic() + 30):
        if msg.command == "CAP" and len(msg.params) >= 3 and msg.params[1] == "LS":
            offered += [c.split("=", 1)[0] for c in msg.params[-1].split()]
            if msg.params[2] != "*":
                break
    wanted = [c for c in offered if c != "poorchat.net/shadowban"]
    for chunk in chunk_caps(wanted):
        s.send(f"CAP REQ :{chunk}")
    s.collect(2)
    s.send("CAP END")
    for msg in s.lines(time.monotonic() + 30):
        if msg.command == "001":
            break
    s.send(f"PRIVMSG {SERVICE} :LOGIN {user} {password}")
    logged_in = False
    for msg in s.lines(time.monotonic() + 10):
        if is_login_reply(msg):
            logged_in = "correctly" in msg.params[-1]
            print(f"LOGIN: {msg.params[-1]}")
            break
    if channel:
        s.send(f"JOIN {channel}")
        s.collect(2)
    return s, logged_in


def scenario(user: str, password: str, poll_msgid: str | None) -> int:
    s, ok = open_session("sendtest", user, password, TEST_CHANNEL)
    if not ok:
        print("Logowanie nieudane, przerywam.")
        return 1
    s.step("1 zwykła wiadomość z etykietą (echo + label)")
    m1 = s.say("poorterm test 1: zwykła wiadomość, zażółć gęślą jaźń peepoHappy")
    print("   msgid", m1)
    s.step("2 odpowiedź (+reply)")
    m2 = s.say("poorterm test 2: odpowiedź na test 1", reply=m1)
    print("   msgid", m2)
    s.step("3 odpowiedź na odpowiedź")
    m3 = s.say("poorterm test 3: odpowiedź na odpowiedź", reply=m2)
    print("   msgid", m3)

    s.step("4 multiline BATCH od klienta")
    ref, label = new_label(), new_label()
    s.send(f"@label={label} BATCH +{ref} multiline {TEST_CHANNEL}")
    s.send(f"@batch={ref} PRIVMSG {TEST_CHANNEL} :poorterm test 4: linia pierwsza")
    s.send(f"@batch={ref} PRIVMSG {TEST_CHANNEL} :linia druga, a dalej ")
    s.send(f"@batch={ref};multiline-concat PRIVMSG {TEST_CHANNEL} :sklejona z poprzednią")
    s.send(f"BATCH -{ref}")
    s.collect(3)

    s.step("5 długa linia bez BATCH (~600 bajtów)")
    s.say("poorterm test 5: " + "długi tekst " * 48)

    s.step("6 ocena własnej wiadomości (.votemessage)")
    if m1:
        s.say(f".votemessage 1 {m1}")

    if poll_msgid:
        s.step("7 zmiana głosu w ankiecie (.pollvote)")
        s.say(f".pollvote 2 {poll_msgid}")

    s.step("8 usunięcie własnej wiadomości (.removemessage) i odpowiedź na usuniętą")
    if m1:
        s.say(f".removemessage {m1}")
        s.say("poorterm test 8: odpowiedź na usuniętą wiadomość", reply=m1)

    s.step("9 seria 6 wiadomości co 0,3 s (limit wysyłania)")
    for i in range(6):
        s.send(f"@label={new_label()} PRIVMSG {TEST_CHANNEL} :poorterm test 9.{i + 1}")
        time.sleep(0.3)
    s.collect(5)

    s.send("QUIT :poorterm send test done")
    s.collect(1)
    print("Gotowe.")
    return 0


def bad_login() -> int:
    user = "poortermtest" + "".join(random.choices(string.digits, k=6))
    password = "".join(random.choices(string.ascii_letters, k=16))
    s, ok = open_session("badlogin", user, password, None)
    s.step("czekam 10 s na reakcję serwera")
    s.collect(10)
    s.send("QUIT :bad login test done")
    s.collect(1)
    print("Zalogowano?!" if ok else "Odrzucono (oczekiwane).")
    return 0


def main() -> int:
    mode = sys.argv[1] if len(sys.argv) > 1 else ""
    if mode == "bad-login":
        return bad_login()
    if mode == "cleanup":
        user, password = os.environ.get("POORTERM_USER"), os.environ.get("POORTERM_PASSWORD")
        if not user or not password:
            print("Brak POORTERM_USER / POORTERM_PASSWORD.", file=sys.stderr)
            return 2
        return cleanup(user, password, sys.argv[2:])
    if mode == "scenario":
        user, password = os.environ.get("POORTERM_USER"), os.environ.get("POORTERM_PASSWORD")
        if not user or not password:
            print("Brak POORTERM_USER / POORTERM_PASSWORD.", file=sys.stderr)
            return 2
        return scenario(user, password, sys.argv[2] if len(sys.argv) > 2 else None)
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main())
