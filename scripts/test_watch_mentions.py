import unittest

from watch_mentions import KIND_MENTION, KIND_REPLY, classify, is_mention


def msg(author, text, parent_author=None, kind=None):
    item = {"id": "m1", "message": text, "user": {"name": author}, "created_at": "2026-12-09T10:00:00Z"}
    if parent_author is not None:
        item["parent"] = {"id": "p1", "message": "x", "user": {"name": parent_author}}
    if kind:
        item["type"] = kind
    return item


class MentionTests(unittest.TestCase):
    def test_nick_as_separate_word(self):
        self.assertTrue(is_mention("hej Wotan91, co słychać", "Wotan91"))
        self.assertTrue(is_mention("@Wotan91 patrz", "Wotan91"))
        self.assertTrue(is_mention("wotan91?", "Wotan91"))

    def test_not_inside_other_word(self):
        self.assertFalse(is_mention("Wotan910 wygrał", "Wotan91"))
        self.assertFalse(is_mention("xWotan91", "Wotan91"))

    def test_polish_letters_are_word_chars(self):
        self.assertFalse(is_mention("żWotan91", "Wotan91"))


class ClassifyTests(unittest.TestCase):
    def test_mention_detected(self):
        self.assertEqual(classify(msg("kasia", "@Wotan91 siema"), "Wotan91"), KIND_MENTION)

    def test_reply_to_me_wins_over_mention(self):
        item = msg("kasia", "@Wotan91 tak", parent_author="Wotan91")
        self.assertEqual(classify(item, "Wotan91"), KIND_REPLY)

    def test_reply_to_someone_else_is_not_reported(self):
        self.assertIsNone(classify(msg("kasia", "tak", parent_author="ktos"), "Wotan91"))

    def test_my_own_messages_are_skipped(self):
        self.assertIsNone(classify(msg("wotan91", "@Wotan91 test"), "Wotan91"))

    def test_notice_is_skipped(self):
        self.assertIsNone(classify(msg("bot", "@Wotan91", kind="NOTICE"), "Wotan91"))

    def test_nick_comparison_ignores_case(self):
        self.assertEqual(classify(msg("kasia", "hej", parent_author="WOTAN91"), "wotan91"), KIND_REPLY)


if __name__ == "__main__":
    unittest.main()
