"""Parser linii IRC z znacznikami IRCv3 oraz dekodowanie rozszerzeń Poorchata.

Narzędzie badawcze (research 01, 02). Bez zależności spoza biblioteki standardowej.
"""
import base64
import binascii
import json
from dataclasses import dataclass, field

_ESCAPES = {":": ";", "s": " ", "\\": "\\", "r": "\r", "n": "\n"}


def unescape_tag_value(value: str) -> str:
    """Odwraca escapowanie wartości znacznika wg specyfikacji IRCv3 message-tags."""
    out = []
    chars = iter(value)
    for ch in chars:
        if ch != "\\":
            out.append(ch)
            continue
        nxt = next(chars, None)
        if nxt is None:
            break  # samotny ukośnik na końcu jest pomijany
        out.append(_ESCAPES.get(nxt, nxt))
    return "".join(out)


@dataclass
class Message:
    tags: dict = field(default_factory=dict)
    prefix: str | None = None
    command: str = ""
    params: list = field(default_factory=list)


def parse_line(line: str) -> Message:
    line = line.rstrip("\r\n")
    msg = Message()
    if line.startswith("@"):
        raw_tags, _, line = line[1:].partition(" ")
        for item in raw_tags.split(";"):
            key, _, value = item.partition("=")
            msg.tags[key] = unescape_tag_value(value)
        line = line.lstrip(" ")
    if line.startswith(":"):
        msg.prefix, _, line = line[1:].partition(" ")
        line = line.lstrip(" ")
    head, sep, trailing = line.partition(" :")
    parts = head.split()
    msg.command = parts[0] if parts else ""
    msg.params = parts[1:]
    if sep:
        msg.params.append(trailing)
    return msg


def decode_reply_message(raw: str) -> dict:
    """Dekoduje znacznik `replymessage`: treść w base64, subskrypcja jako zagnieżdżony JSON."""
    data = json.loads(raw)
    message = data.get("message")
    if isinstance(message, str):
        try:
            data["message"] = base64.b64decode(message, validate=True).decode("utf-8")
        except (binascii.Error, UnicodeDecodeError):
            pass
    subscription = data.get("user_channel_subscription")
    if isinstance(subscription, str):
        try:
            data["user_channel_subscription"] = json.loads(subscription)
        except json.JSONDecodeError:
            pass
    return data
