"""Testy pomocników logowania tokenem: zapis z prawami 600 i odczyt dat ważności bez ujawniania tokenu."""
import base64
import json
import os
import stat
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, os.path.dirname(__file__))

from auth_token import describe_token, save_secret  # noqa: E402


def make_jwt(payload: dict) -> str:
    enc = lambda d: base64.urlsafe_b64encode(json.dumps(d).encode()).rstrip(b"=").decode()  # noqa: E731
    return f"{enc({'alg': 'HS256'})}.{enc(payload)}.c2lnbmF0dXJl"


class SaveSecretTest(unittest.TestCase):
    def test_writes_file_600_in_dir_700(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "state" / "poorterm" / "token"
            save_secret(path, "abc")
            self.assertEqual(path.read_text(), "abc")
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600)
            self.assertEqual(stat.S_IMODE(path.parent.stat().st_mode), 0o700)

    def test_overwrite_keeps_600(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "token"
            save_secret(path, "a")
            save_secret(path, "b")
            self.assertEqual(path.read_text(), "b")
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600)


class DescribeTokenTest(unittest.TestCase):
    def test_jwt_shows_only_time_claims_and_length(self):
        token = make_jwt({"sub": "81730", "iat": 1764964800, "exp": 1767556800, "name": "x"})
        info = describe_token(token)
        self.assertEqual(info["kind"], "jwt")
        self.assertEqual(info["length"], len(token))
        self.assertEqual(info["iat"], "2025-12-05T20:00:00+00:00")
        self.assertEqual(info["exp"], "2026-01-04T20:00:00+00:00")
        self.assertNotIn(token, json.dumps(info))
        self.assertNotIn("81730", json.dumps(info))

    def test_opaque_token(self):
        info = describe_token("Zx81kLmn0pQ")
        self.assertEqual(info, {"kind": "opaque", "length": 11, "charset": "alnum"})


if __name__ == "__main__":
    unittest.main()
