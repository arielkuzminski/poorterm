"""Testy blokady narzędzia do testowego wysyłania: wolno pisać tylko na #pancernik3."""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(__file__))

from irc_capture import ReadOnlyViolation  # noqa: E402
from irc_send_test import TEST_CHANNEL, ensure_test_allowed, own_msgids  # noqa: E402


class EnsureTestAllowedTest(unittest.TestCase):
    def test_test_channel_is_pancernik3(self):
        self.assertEqual(TEST_CHANNEL, "#pancernik3")

    def test_allows_everything_the_read_only_guard_allows(self):
        for line in ["CAP LS 302", "USER poorterm 0 * :x", "PONG :s", "JOIN #pancernik3",
                     "PRIVMSG Poorchat :LOGIN Wotan91 secret", "QUIT :bye"]:
            ensure_test_allowed(line)

    def test_allows_message_and_tags_on_test_channel(self):
        for line in [
            "PRIVMSG #pancernik3 :test",
            "@label=abc PRIVMSG #pancernik3 :test",
            "@label=abc;+reply=1f-2a PRIVMSG #pancernik3 :odpowiedź",
            "@label=abc BATCH +b1 multiline #pancernik3",
            "@batch=b1 PRIVMSG #pancernik3 :linia",
            "@batch=b1;multiline-concat PRIVMSG #pancernik3 :ciąg",
            "BATCH -b1",
            "@label=x;+reply=1f TAGMSG #pancernik3",
        ]:
            ensure_test_allowed(line)

    def test_rejects_message_to_other_channels(self):
        for line in ["PRIVMSG #pancernik :x", "@label=a PRIVMSG #pancernik :x",
                     "PRIVMSG #biedaczattv :x", "PRIVMSG #pancernik3,#pancernik :x",
                     "PRIVMSG #PANCERNIK :x", "NOTICE #pancernik :x", "TAGMSG #pancernik",
                     "@batch=b1 PRIVMSG #pancernik :x", "BATCH +b2 multiline #pancernik"]:
            with self.assertRaises(ReadOnlyViolation, msg=line):
                ensure_test_allowed(line)

    def test_rejects_private_messages_and_other_commands(self):
        for line in ["PRIVMSG somebody :hej", "PRIVMSG Poorchat :REGISTER x", "PART #pancernik",
                     "MODE #pancernik3 +m", "KICK #pancernik3 nick", "SETTINGS :{}", "BLOCK nick"]:
            with self.assertRaises(ReadOnlyViolation, msg=line):
                ensure_test_allowed(line)

    def test_rejects_smuggled_second_line(self):
        with self.assertRaises(ReadOnlyViolation):
            ensure_test_allowed("PRIVMSG #pancernik3 :x\r\nPRIVMSG #pancernik :y")

    def test_rejects_malformed_tag_prefix(self):
        with self.assertRaises(ReadOnlyViolation):
            ensure_test_allowed("@label=a")


class OwnMsgidsTest(unittest.TestCase):
    LOG = [
        "2026-12-05T20:01:04.574+00:00 >> @label=u3 PRIVMSG #pancernik3 :x",
        "2026-12-05T20:01:04.574+00:00 << @msgid=m1;label=u3 :Wotan91!W@W PRIVMSG #pancernik3 :x",
        "2026-12-05T20:01:05.000+00:00 << @msgid=other :Rain!R@R PRIVMSG #pancernik3 :cudza",
        "2026-12-05T20:01:06.000+00:00 << @msgid=b1;label=u4 :Wotan91!W@W BATCH +ref multiline #pancernik3",
        "2026-12-05T20:01:06.000+00:00 << @batch=ref :Wotan91!W@W PRIVMSG #pancernik3 :linia",
        "2026-12-05T20:01:07.000+00:00 << @msgid=p1;label=u5 :Wotan91!W@W PRIVMSG #pancernik :inny kanał",
        "2026-12-05T20:01:08.000+00:00 << @msgid=g1 :Guest!G@G PRIVMSG Poorchat :LOGIN x ***",
        "2026-12-05T20:01:09.000+00:00 ** step: cos",
    ]

    def test_returns_labelled_echoes_on_test_channel_in_order(self):
        self.assertEqual(own_msgids(self.LOG), ["m1", "b1"])


if __name__ == "__main__":
    unittest.main()
