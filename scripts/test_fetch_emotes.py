"""Testy czystych funkcji skryptu fetch_emotes (bez sieci)."""

import hashlib
import struct
import sys
import unittest
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import fetch_emotes as fe  # noqa: E402


# --- Budowanie minimalnych plików graficznych do testów -------------------


def png_chunk(kind: bytes, data: bytes) -> bytes:
    crc = zlib.crc32(kind + data) & 0xFFFFFFFF
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", crc)


def make_png(width=112, height=112, actl_frames=None) -> bytes:
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    out = fe.PNG_SIGNATURE + png_chunk(b"IHDR", ihdr)
    if actl_frames is not None:
        out += png_chunk(b"acTL", struct.pack(">II", actl_frames, 0))
    out += png_chunk(b"IDAT", zlib.compress(b"\x00" * 8))
    out += png_chunk(b"IEND", b"")
    return out


def make_gif(width=112, height=112, frames=1) -> bytes:
    # Nagłówek + logical screen descriptor z globalną paletą 2 kolorów.
    out = b"GIF89a" + struct.pack("<HHBBB", width, height, 0x80, 0, 0)
    out += b"\x00\x00\x00\xff\xff\xff"
    if frames > 1:
        # Rozszerzenie aplikacji NETSCAPE2.0 (pętla) — ma podbloki, trzeba je przeskoczyć.
        out += b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00"
    for _ in range(frames):
        out += b"\x21\xf9\x04\x00\x0a\x00\x00\x00"  # graphic control extension
        out += b"\x2c" + struct.pack("<HHHHB", 0, 0, width, height, 0)
        out += b"\x02\x02\x4c\x01\x00"  # LZW min code size + 1 podblok + terminator
    out += b"\x3b"
    return out


def riff_chunk(kind: bytes, data: bytes) -> bytes:
    pad = b"\x00" if len(data) % 2 else b""
    return kind + struct.pack("<I", len(data)) + data + pad


def make_webp(chunks: bytes) -> bytes:
    return b"RIFF" + struct.pack("<I", 4 + len(chunks)) + b"WEBP" + chunks


def vp8_lossy(width, height) -> bytes:
    data = b"\x9d\x01\x00" + b"\x9d\x01\x2a" + struct.pack("<HH", width, height) + b"\x00" * 10
    return riff_chunk(b"VP8 ", data)


def vp8_lossless(width, height) -> bytes:
    bits = (width - 1) | ((height - 1) << 14)
    return riff_chunk(b"VP8L", b"\x2f" + struct.pack("<I", bits) + b"\x00" * 4)


def vp8x(width, height, animated=False) -> bytes:
    flags = 0x02 if animated else 0
    data = bytes([flags, 0, 0, 0]) + (width - 1).to_bytes(3, "little") + (height - 1).to_bytes(3, "little")
    return riff_chunk(b"VP8X", data)


def make_animated_webp(width=112, height=112, frames=2) -> bytes:
    chunks = vp8x(width, height, animated=True)
    chunks += riff_chunk(b"ANIM", b"\x00\x00\x00\x00\x00\x00")
    for _ in range(frames):
        header = b"\x00" * 6 + (width - 1).to_bytes(3, "little") + (height - 1).to_bytes(3, "little")
        header += b"\x64\x00\x00\x00"  # czas trwania + flagi
        chunks += riff_chunk(b"ANMF", header + vp8_lossless(width, height))
    return make_webp(chunks)


def make_avif(brand=b"avif", width=112, height=112) -> bytes:
    ftyp = b"ftyp" + brand + b"\x00\x00\x00\x00" + b"mif1" + brand
    ftyp = struct.pack(">I", 4 + len(ftyp)) + ftyp
    ispe = b"ispe" + b"\x00\x00\x00\x00" + struct.pack(">II", width, height)
    ispe = struct.pack(">I", 4 + len(ispe)) + ispe
    return ftyp + b"\x00\x00\x00\x08free" + ispe


# --- Parsowanie listy emotek ---------------------------------------------


SAMPLE_LIST = """\
# Komentarz nagłówkowy
# Format: <nazwa> <adres 4x>.

# section: pancernik
ActionBen https://static.poorchat.net/emoticons/O4KO682GzP/4x
  Bebech   https://static.poorchat.net/emoticons/Q2B4JZ5KJY/4x

# section: poorchat
# zwykły komentarz w środku sekcji
haHAA https://static.poorchat.net/emoticons/mnJ5nkJYVQ/4x
"""


class ParseEmoteListTest(unittest.TestCase):
    def test_parses_names_urls_and_sections(self):
        entries = fe.parse_emote_list(SAMPLE_LIST)
        self.assertEqual(
            [(e.name, e.url, e.section) for e in entries],
            [
                ("ActionBen", "https://static.poorchat.net/emoticons/O4KO682GzP/4x", "pancernik"),
                ("Bebech", "https://static.poorchat.net/emoticons/Q2B4JZ5KJY/4x", "pancernik"),
                ("haHAA", "https://static.poorchat.net/emoticons/mnJ5nkJYVQ/4x", "poorchat"),
            ],
        )

    def test_entry_before_any_section_has_no_section(self):
        entries = fe.parse_emote_list("Kappa https://static.poorchat.net/emoticons/abc/4x\n")
        self.assertIsNone(entries[0].section)

    def test_scale_is_taken_from_url(self):
        entries = fe.parse_emote_list("Kappa https://static.poorchat.net/emoticons/abc/4x\n")
        self.assertEqual(entries[0].scale, "4x")

    def test_rejects_line_without_url(self):
        with self.assertRaisesRegex(ValueError, "linia 2"):
            fe.parse_emote_list("# ok\nKappa\n")

    def test_rejects_duplicate_name(self):
        text = (
            "Kappa https://static.poorchat.net/emoticons/a/4x\n"
            "Kappa https://static.poorchat.net/emoticons/b/4x\n"
        )
        with self.assertRaisesRegex(ValueError, "Kappa"):
            fe.parse_emote_list(text)

    def test_allows_same_name_in_different_sections(self):
        # Emotki są przypisane do kanału: ta sama nazwa na innym kanale to inny obrazek
        text = (
            "# section: poorchat\n"
            "Cheems https://static.poorchat.net/emoticons/a/4x\n"
            "# section: biedaczattv\n"
            "Cheems https://static.poorchat.net/emoticons/b/4x\n"
        )
        entries = fe.parse_emote_list(text)
        self.assertEqual([(e.section, e.name) for e in entries],
                         [("poorchat", "Cheems"), ("biedaczattv", "Cheems")])

    def test_rejects_duplicate_name_within_section(self):
        text = (
            "# section: poorchat\n"
            "Kappa https://static.poorchat.net/emoticons/a/4x\n"
            "# section: other\n"
            "# section: poorchat\n"
            "Kappa https://static.poorchat.net/emoticons/b/4x\n"
        )
        with self.assertRaisesRegex(ValueError, "Kappa"):
            fe.parse_emote_list(text)

    def test_rejects_host_outside_allowlist(self):
        with self.assertRaisesRegex(ValueError, "evil.example"):
            fe.parse_emote_list("Kappa https://evil.example/emoticons/a/4x\n")

    def test_rejects_plain_http(self):
        with self.assertRaisesRegex(ValueError, "https"):
            fe.parse_emote_list("Kappa http://static.poorchat.net/emoticons/a/4x\n")


class CaseCollisionTest(unittest.TestCase):
    def test_reports_names_differing_only_by_case(self):
        entries = fe.parse_emote_list(
            "HAhaa https://static.poorchat.net/emoticons/a/4x\n"
            "haHAA https://static.poorchat.net/emoticons/b/4x\n"
            "Kappa https://static.poorchat.net/emoticons/c/4x\n"
        )
        self.assertEqual(fe.find_case_collisions(entries), [["HAhaa", "haHAA"]])


# --- Wykrywanie typu ---------------------------------------------------------


class DetectTypeTest(unittest.TestCase):
    def test_png(self):
        self.assertEqual(fe.detect_type(make_png()), ("image/png", "png"))

    def test_gif(self):
        self.assertEqual(fe.detect_type(make_gif()), ("image/gif", "gif"))

    def test_webp(self):
        self.assertEqual(fe.detect_type(make_webp(vp8_lossy(10, 10))), ("image/webp", "webp"))

    def test_avif(self):
        self.assertEqual(fe.detect_type(make_avif()), ("image/avif", "avif"))

    def test_animated_avif_sequence(self):
        self.assertEqual(fe.detect_type(make_avif(brand=b"avis")), ("image/avif", "avif"))

    def test_jpeg(self):
        self.assertEqual(fe.detect_type(b"\xff\xd8\xff\xe0" + b"\x00" * 20), ("image/jpeg", "jpg"))

    def test_unknown_returns_none(self):
        self.assertIsNone(fe.detect_type(b"<html>not an image</html>"))

    def test_riff_without_webp_is_unknown(self):
        self.assertIsNone(fe.detect_type(b"RIFF\x10\x00\x00\x00WAVEfmt "))


# --- Animacja ----------------------------------------------------------------


class FrameCountTest(unittest.TestCase):
    def test_static_gif_has_one_frame(self):
        self.assertEqual(fe.count_frames(make_gif(frames=1)), 1)

    def test_animated_gif_counts_image_blocks(self):
        self.assertEqual(fe.count_frames(make_gif(frames=3)), 3)

    def test_static_png_has_one_frame(self):
        self.assertEqual(fe.count_frames(make_png()), 1)

    def test_apng_frames_come_from_actl(self):
        self.assertEqual(fe.count_frames(make_png(actl_frames=5)), 5)

    def test_static_webp_has_one_frame(self):
        self.assertEqual(fe.count_frames(make_webp(vp8_lossless(10, 10))), 1)

    def test_animated_webp_counts_anmf(self):
        self.assertEqual(fe.count_frames(make_animated_webp(frames=4)), 4)

    def test_avif_sequence_has_unknown_frame_count(self):
        self.assertIsNone(fe.count_frames(make_avif(brand=b"avis")))


class IsAnimatedTest(unittest.TestCase):
    def test_static_formats(self):
        for data in (make_png(), make_gif(), make_webp(vp8_lossy(8, 8)), make_avif()):
            with self.subTest(data=data[:4]):
                self.assertFalse(fe.is_animated(data))

    def test_animated_formats(self):
        for data in (
            make_png(actl_frames=2),
            make_gif(frames=2),
            make_animated_webp(frames=2),
            make_avif(brand=b"avis"),
        ):
            with self.subTest(data=data[:4]):
                self.assertTrue(fe.is_animated(data))

    def test_webp_with_anim_chunk_is_animated_even_with_single_frame(self):
        self.assertTrue(fe.is_animated(make_animated_webp(frames=1)))


# --- Wymiary -----------------------------------------------------------------


class DimensionsTest(unittest.TestCase):
    def test_png_ihdr(self):
        self.assertEqual(fe.image_size(make_png(112, 84)), (112, 84))

    def test_gif_logical_screen(self):
        self.assertEqual(fe.image_size(make_gif(200, 112)), (200, 112))

    def test_webp_vp8_lossy(self):
        self.assertEqual(fe.image_size(make_webp(vp8_lossy(112, 96))), (112, 96))

    def test_webp_vp8l_lossless(self):
        self.assertEqual(fe.image_size(make_webp(vp8_lossless(300, 112))), (300, 112))

    def test_webp_vp8x_canvas(self):
        self.assertEqual(fe.image_size(make_animated_webp(224, 112)), (224, 112))

    def test_avif_ispe(self):
        self.assertEqual(fe.image_size(make_avif(width=128, height=64)), (128, 64))

    def test_unknown_returns_none(self):
        self.assertIsNone(fe.image_size(b"garbage"))


# --- Nazwa pliku -------------------------------------------------------------


class SafeFilenameTest(unittest.TestCase):
    def test_plain_name_is_unchanged(self):
        self.assertEqual(fe.safe_filename("ActionBen", "png"), "ActionBen.png")

    def test_keeps_underscore_and_dash(self):
        self.assertEqual(fe.safe_filename("a_b-c", "gif"), "a_b-c.gif")

    def test_encodes_forbidden_characters(self):
        self.assertEqual(fe.safe_filename("<3", "png"), "%3C3.png")
        self.assertEqual(fe.safe_filename("a/b:c", "png"), "a%2Fb%3Ac.png")

    def test_encodes_percent_itself(self):
        self.assertEqual(fe.safe_filename("100%", "png"), "100%25.png")

    def test_encodes_non_ascii_as_utf8(self):
        self.assertEqual(fe.safe_filename("żółw", "png"), "%C5%BC%C3%B3%C5%82w.png")

    def test_encodes_leading_dot(self):
        self.assertEqual(fe.safe_filename(".hidden", "png"), "%2Ehidden.png")

    def test_encodes_windows_reserved_name(self):
        self.assertEqual(fe.safe_filename("con", "png"), "%63on.png")
        self.assertEqual(fe.safe_filename("COM1", "png"), "%43OM1.png")

    def test_encoding_is_reversible(self):
        for name in ("<3", "100%", "żółw", ".x", "NUL", "Kappa"):
            with self.subTest(name=name):
                stem = fe.safe_filename(name, "png")[: -len(".png")]
                self.assertEqual(fe.unquote_filename(stem), name)


# --- Pomijanie niezmienionych ------------------------------------------------


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


class ManifestFilePathTest(unittest.TestCase):
    def test_file_is_stored_in_section_directory(self):
        entry = fe.EmoteEntry(name="Cheems", url="https://static.poorchat.net/emoticons/b/4x",
                              section="biedaczattv", line=1)
        self.assertEqual(fe.build_manifest_entry(entry, make_png(), None, None)["file"],
                         "biedaczattv/Cheems.png")

    def test_entry_without_section_goes_to_underscore_directory(self):
        entry = fe.EmoteEntry(name="Kappa", url="https://static.poorchat.net/emoticons/a/4x",
                              section=None, line=1)
        self.assertEqual(fe.build_manifest_entry(entry, make_png(), None, None)["file"], "_/Kappa.png")


class SkipLogicTest(unittest.TestCase):
    def setUp(self):
        self.data = make_png()
        self.prev = {
            "name": "Kappa",
            "file": "Kappa.png",
            "sha256": sha(self.data),
            "etag": '"abc-123"',
            "last_modified": "Tue, 21 Dec 2021 08:46:54 GMT",
        }

    def test_unchanged_when_manifest_local_and_remote_hashes_match(self):
        self.assertTrue(fe.is_unchanged(self.prev, sha(self.data), sha(self.data)))

    def test_changed_when_remote_differs(self):
        self.assertFalse(fe.is_unchanged(self.prev, sha(self.data), sha(b"new")))

    def test_changed_when_local_file_missing(self):
        self.assertFalse(fe.is_unchanged(self.prev, None, sha(self.data)))

    def test_changed_when_local_file_corrupted(self):
        self.assertFalse(fe.is_unchanged(self.prev, sha(b"corrupt"), sha(self.data)))

    def test_changed_when_no_previous_entry(self):
        self.assertFalse(fe.is_unchanged(None, sha(self.data), sha(self.data)))

    def test_conditional_headers_when_local_file_intact(self):
        self.assertEqual(
            fe.conditional_headers(self.prev, sha(self.data)),
            {"If-None-Match": '"abc-123"', "If-Modified-Since": "Tue, 21 Dec 2021 08:46:54 GMT"},
        )

    def test_no_conditional_headers_when_local_file_differs_from_manifest(self):
        self.assertEqual(fe.conditional_headers(self.prev, sha(b"corrupt")), {})

    def test_no_conditional_headers_without_previous_entry(self):
        self.assertEqual(fe.conditional_headers(None, None), {})

    def test_no_conditional_headers_when_server_gave_no_validators(self):
        prev = dict(self.prev, etag=None, last_modified=None)
        self.assertEqual(fe.conditional_headers(prev, sha(self.data)), {})


# --- Wpis manifestu ----------------------------------------------------------


class ManifestEntryTest(unittest.TestCase):
    def test_builds_entry_from_bytes(self):
        data = make_gif(112, 112, frames=3)
        entry = fe.EmoteEntry(
            name="Kappa",
            url="https://static.poorchat.net/emoticons/abc/4x",
            section="poorchat",
            line=1,
        )
        result = fe.build_manifest_entry(entry, data, etag='"e"', last_modified="lm")
        self.assertEqual(
            result,
            {
                "name": "Kappa",
                "file": "poorchat/Kappa.gif",
                "url": "https://static.poorchat.net/emoticons/abc/4x",
                "section": "poorchat",
                "scale": "4x",
                "content_type": "image/gif",
                "animated": True,
                "frames": 3,
                "width": 112,
                "height": 112,
                "bytes": len(data),
                "sha256": sha(data),
                "etag": '"e"',
                "last_modified": "lm",
            },
        )

    def test_rejects_unrecognised_content(self):
        entry = fe.EmoteEntry(name="X", url="https://static.poorchat.net/e/x/4x", section=None, line=1)
        with self.assertRaisesRegex(ValueError, "nierozpoznany"):
            fe.build_manifest_entry(entry, b"<html>", etag=None, last_modified=None)


class CaseCollisionTests(unittest.TestCase):
    def test_colliding_names_in_same_section_get_distinct_stems(self):
        entries = [
            fe.EmoteEntry("HAhaa", "https://static.poorchat.net/emoticons/a/4x", "poorchat", 1),
            fe.EmoteEntry("haHAA", "https://static.poorchat.net/emoticons/b/4x", "poorchat", 2),
            fe.EmoteEntry("Kappa", "https://static.poorchat.net/emoticons/c/4x", "poorchat", 3),
        ]
        out = fe.assign_unique_stems(entries)
        stems = [e.file_stem for e in out]
        self.assertIsNotNone(stems[0])
        self.assertIsNotNone(stems[1])
        self.assertNotEqual(stems[0].lower(), stems[1].lower())
        self.assertIsNone(stems[2], "niekolidująca nazwa zostaje bez zmian")

    def test_same_name_in_other_section_is_not_a_collision(self):
        entries = [
            fe.EmoteEntry("Kappa", "https://static.poorchat.net/emoticons/a/4x", "poorchat", 1),
            fe.EmoteEntry("kappa", "https://static.poorchat.net/emoticons/b/4x", "pancernik", 2),
        ]
        out = fe.assign_unique_stems(entries)
        self.assertEqual([e.file_stem for e in out], [None, None])

    def test_manifest_file_uses_unique_stem(self):
        entry = fe.EmoteEntry("HAhaa", "https://static.poorchat.net/emoticons/a/4x", "poorchat", 1, file_stem="HAhaa_1234abcd")
        png = bytes.fromhex("89504e470d0a1a0a") + b"\x00" * 16
        manifest = fe.build_manifest_entry(entry, png + b"\x00" * 200, None, None)
        self.assertEqual(manifest["file"], "poorchat/HAhaa_1234abcd.png")


if __name__ == "__main__":
    unittest.main()
