"""Testy gwarancji „tylko odczyt” i ukrywania hasła w podsłuchu IRC."""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(__file__))

from irc_capture import ReadOnlyViolation, chunk_caps, ensure_allowed, is_login_reply, redact  # noqa: E402
from irctags import parse_line  # noqa: E402


class IsLoginReplyTest(unittest.TestCase):
    def test_recognizes_success_notice_with_login_as_middle_param(self):
        line = ":beagle.poorchat.net NOTICE Wotan91 LOGIN :You have been correctly logged in"
        self.assertTrue(is_login_reply(parse_line(line)))

    def test_ignores_other_notices(self):
        self.assertFalse(is_login_reply(parse_line(":s NOTICE Wotan91 :hello")))


class ChunkCapsTest(unittest.TestCase):
    def test_splits_caps_into_requests_under_limit(self):
        chunks = chunk_caps(["a" * 6, "b" * 6, "c" * 6], limit=13)
        self.assertEqual(chunks, ["aaaaaa bbbbbb", "cccccc"])

    def test_empty_list_gives_no_requests(self):
        self.assertEqual(chunk_caps([]), [])


class EnsureAllowedTest(unittest.TestCase):
    def test_allows_registration_and_keepalive(self):
        for line in [
            "CAP LS 302",
            "CAP REQ :message-tags poorchat.net/poll",
            "CAP END",
            "USER poorterm 0 * :poorterm",
            "PONG :akita.poorchat.net",
            "JOIN #pancernik",
            "QUIT :bye",
            "PRIVMSG Poorchat :LOGIN Wotan91 secret",
            "AUTHORIZATION abc.def-ghi",
        ]:
            ensure_allowed(line)  # nie rzuca wyjątku

    def test_rejects_message_to_channel(self):
        with self.assertRaises(ReadOnlyViolation):
            ensure_allowed("PRIVMSG #pancernik :x")

    def test_rejects_non_login_message_to_service(self):
        with self.assertRaises(ReadOnlyViolation):
            ensure_allowed("PRIVMSG Poorchat :REGISTER x")

    def test_rejects_tagmsg_notice_and_part(self):
        for line in ["@+reply=1 TAGMSG #pancernik", "NOTICE #pancernik :x", "PART #pancernik"]:
            with self.assertRaises(ReadOnlyViolation, msg=line):
                ensure_allowed(line)

    def test_rejects_smuggled_second_line(self):
        with self.assertRaises(ReadOnlyViolation):
            ensure_allowed("JOIN #pancernik\r\nPRIVMSG #pancernik :x")


class RedactTest(unittest.TestCase):
    def test_hides_login_password(self):
        self.assertEqual(redact("PRIVMSG Poorchat :LOGIN Wotan91 s3cr3t pass"),
                         "PRIVMSG Poorchat :LOGIN Wotan91 ***")

    def test_hides_password_in_server_echo(self):
        # echo-message odsyła naszą linię LOGIN z prefiksem i znacznikami
        line = "@msgid=e1 :Guest!Guest@Guest.poorchat.net PRIVMSG Poorchat :LOGIN Wotan91 s3cr3t"
        self.assertEqual(redact(line),
                         "@msgid=e1 :Guest!Guest@Guest.poorchat.net PRIVMSG Poorchat :LOGIN Wotan91 ***")

    def test_hides_authorization_token(self):
        self.assertEqual(redact("AUTHORIZATION abc.def-ghi"), "AUTHORIZATION ***")

    def test_hides_authorization_token_in_server_echo(self):
        self.assertEqual(redact("@msgid=e1 :Guest!G@G AUTHORIZATION :abc.def"), "@msgid=e1 :Guest!G@G AUTHORIZATION ***")

    def test_leaves_other_lines_untouched(self):
        self.assertEqual(redact("JOIN #pancernik"), "JOIN #pancernik")


if __name__ == "__main__":
    unittest.main()
