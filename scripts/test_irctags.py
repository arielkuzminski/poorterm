"""Testy parsera linii IRC i znaczników Poorchata (research 01, 02)."""
import base64
import json
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(__file__))

from irctags import decode_reply_message, parse_line, unescape_tag_value  # noqa: E402


class UnescapeTagValueTest(unittest.TestCase):
    def test_decodes_all_ircv3_escapes(self):
        self.assertEqual(unescape_tag_value(r"a\sb\:c\\d\re\nf"), "a b;c\\d\re\nf")

    def test_drops_backslash_before_unknown_char(self):
        self.assertEqual(unescape_tag_value(r"a\xb"), "axb")

    def test_drops_trailing_lone_backslash(self):
        self.assertEqual(unescape_tag_value("ab\\"), "ab")


class ParseLineTest(unittest.TestCase):
    def test_parses_tags_prefix_command_and_trailing(self):
        msg = parse_line(
            "@msgid=abc;time=2026-12-04T10:00:00.000Z :nick!u@h PRIVMSG #pancernik :hej ChairStare"
        )
        self.assertEqual(msg.tags, {"msgid": "abc", "time": "2026-12-04T10:00:00.000Z"})
        self.assertEqual(msg.prefix, "nick!u@h")
        self.assertEqual(msg.command, "PRIVMSG")
        self.assertEqual(msg.params, ["#pancernik", "hej ChairStare"])

    def test_tag_without_value_is_empty_string(self):
        self.assertEqual(parse_line("@flag :s PING :x").tags, {"flag": ""})

    def test_line_without_tags_or_prefix(self):
        msg = parse_line("PING :akita.poorchat.net")
        self.assertEqual((msg.tags, msg.prefix, msg.command, msg.params),
                         ({}, None, "PING", ["akita.poorchat.net"]))

    def test_middle_params_without_trailing(self):
        self.assertEqual(parse_line(":s 005 Wotan91 NICKLEN=32 CHANTYPES=#&").params,
                         ["Wotan91", "NICKLEN=32", "CHANTYPES=#&"])

    def test_strips_crlf(self):
        self.assertEqual(parse_line("PING :x\r\n").params, ["x"])

    def test_tag_values_are_unescaped(self):
        self.assertEqual(parse_line(r"@a=x\sy :s PRIVMSG #c :t").tags["a"], "x y")


class DecodeReplyMessageTest(unittest.TestCase):
    def test_decodes_base64_message_and_nested_subscription(self):
        raw = json.dumps({
            "id": "m1",
            "user_id": 7,
            "user_name": "nick",
            "user_channel_subscription": json.dumps({"months": 3, "badge": "b"}),
            "message": base64.b64encode("zażółć ChairStare".encode()).decode(),
        })
        reply = decode_reply_message(raw)
        self.assertEqual(reply["message"], "zażółć ChairStare")
        self.assertEqual(reply["user_channel_subscription"], {"months": 3, "badge": "b"})
        self.assertEqual(reply["user_name"], "nick")

    def test_keeps_fields_that_are_not_json_or_base64(self):
        raw = json.dumps({"message": "@@not-base64@@", "user_channel_subscription": "null-ish"})
        reply = decode_reply_message(raw)
        self.assertEqual(reply["message"], "@@not-base64@@")
        self.assertEqual(reply["user_channel_subscription"], "null-ish")


if __name__ == "__main__":
    unittest.main()
