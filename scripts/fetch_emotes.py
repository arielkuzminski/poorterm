#!/usr/bin/env python3
"""Pobiera obrazki emotek Poorchat do assets/emotes/ i zapisuje manifest.json.

Wejście: plik tekstowy z liniami `<nazwa> <adres>`; linie `# section: <nazwa>` ustawiają
sekcję dla kolejnych emotek, pozostałe linie `#` i puste są pomijane.

Wyjście: `assets/emotes/<nazwa>.<ext>` + `assets/emotes/manifest.json`
(kontrakt: docs/research/03-emotes.md, „Specyfikacja skryptu pobierającego”).

Tylko biblioteka standardowa. Bez logowania i bez danych sesji.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import os
import re
import struct
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass, replace
from datetime import datetime, timezone
from pathlib import Path

USER_AGENT = "poorterm-fetch/0.1"
DEFAULT_ALLOWED_HOSTS = frozenset({"static.poorchat.net"})
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_INPUT = REPO_ROOT / "inbox" / "emotes.txt"
DEFAULT_OUTPUT = REPO_ROOT / "assets" / "emotes"

SECTION_RE = re.compile(r"^#\s*section:\s*(\S+)\s*$")
SCALE_RE = re.compile(r"^\d+x$")
# Znaki zostawiane bez kodowania w nazwie pliku; reszta idzie jako %XX (bajty UTF-8).
SAFE_FILENAME_CHARS = frozenset("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-.")
WINDOWS_RESERVED = frozenset(
    {"CON", "PRN", "AUX", "NUL"} | {f"COM{i}" for i in range(1, 10)} | {f"LPT{i}" for i in range(1, 10)}
)


# --- Lista emotek -------------------------------------------------------------


@dataclass(frozen=True)
class EmoteEntry:
    name: str
    url: str
    section: str | None
    line: int
    # Nazwa pliku bez rozszerzenia; ustawiana, gdy nazwa koliduje z inną (różni się tylko wielkością liter).
    file_stem: str | None = None

    @property
    def scale(self) -> str | None:
        """Skala z ostatniego segmentu ścieżki adresu, np. `4x`."""
        last = urllib.parse.urlsplit(self.url).path.rstrip("/").rsplit("/", 1)[-1]
        return last if SCALE_RE.match(last) else None


def parse_emote_list(text: str, allowed_hosts=DEFAULT_ALLOWED_HOSTS) -> list[EmoteEntry]:
    entries: list[EmoteEntry] = []
    # Klucz to (sekcja, nazwa): emotki są przypisane do kanału, więc ta sama nazwa
    # w innej sekcji to inny obrazek (np. Cheems globalny i na #biedaczattv).
    seen: dict[tuple[str | None, str], int] = {}
    section = None
    for lineno, raw in enumerate(text.splitlines(), start=1):
        line = raw.strip()
        if not line:
            continue
        if line.startswith("#"):
            match = SECTION_RE.match(line)
            if match:
                section = match.group(1)
            continue
        parts = line.split()
        if len(parts) != 2:
            raise ValueError(f"linia {lineno}: oczekiwano `<nazwa> <adres>`, jest: {line!r}")
        name, url = parts
        parsed = urllib.parse.urlsplit(url)
        if parsed.scheme != "https":
            raise ValueError(f"linia {lineno}: adres musi używać https: {url}")
        if parsed.hostname not in allowed_hosts:
            raise ValueError(f"linia {lineno}: host {parsed.hostname} spoza listy dozwolonych")
        key = (section, name)
        if key in seen:
            raise ValueError(f"linia {lineno}: powtórzona nazwa {name} w sekcji {section} "
                             f"(pierwsze wystąpienie: linia {seen[key]})")
        seen[key] = lineno
        entries.append(EmoteEntry(name=name, url=url, section=section, line=lineno))
    return entries


def assign_unique_stems(entries: list[EmoteEntry]) -> list[EmoteEntry]:
    """Emotki, których nazwy w tej samej sekcji różnią się tylko wielkością liter, dostają nazwę pliku z hashem.

    Na NTFS i APFS `HAhaa.png` i `haHAA.png` to ten sam plik. Wszystkie członki kolizji dostają sufiks,
    więc wynik nie zależy od kolejności na liście.
    """
    groups: dict[tuple[str | None, str], list[int]] = {}
    for index, entry in enumerate(entries):
        groups.setdefault((entry.section, entry.name.lower()), []).append(index)
    result = list(entries)
    for indexes in groups.values():
        if len(indexes) < 2:
            continue
        for index in indexes:
            entry = entries[index]
            digest = hashlib.sha256(entry.name.encode("utf-8")).hexdigest()[:8]
            result[index] = replace(entry, file_stem=f"{entry.name}_{digest}")
    return result


def find_case_collisions(entries: list[EmoteEntry]) -> list[list[str]]:
    """Nazwy różniące się tylko wielkością liter (kolizja plików na NTFS/APFS)."""
    groups: dict[str, list[str]] = {}
    for entry in entries:
        groups.setdefault(entry.name.lower(), []).append(entry.name)
    return [names for names in groups.values() if len(names) > 1]


# --- Rozpoznawanie formatu ------------------------------------------------------


def _avif_brands(data: bytes) -> set[bytes]:
    if len(data) < 16 or data[4:8] != b"ftyp":
        return set()
    size = struct.unpack(">I", data[0:4])[0]
    box = data[8 : min(size, len(data))]
    brands = {box[0:4]}
    brands.update(box[i : i + 4] for i in range(8, len(box) - 3, 4))
    return brands


def detect_type(data: bytes) -> tuple[str, str] | None:
    """Zwraca (content_type, rozszerzenie) na podstawie magicznych bajtów albo None."""
    if data.startswith(PNG_SIGNATURE):
        return ("image/png", "png")
    if data[:6] in (b"GIF87a", b"GIF89a"):
        return ("image/gif", "gif")
    if data[:4] == b"RIFF" and data[8:12] == b"WEBP":
        return ("image/webp", "webp")
    if _avif_brands(data) & {b"avif", b"avis"}:
        return ("image/avif", "avif")
    if data[:3] == b"\xff\xd8\xff":
        return ("image/jpeg", "jpg")
    return None


# --- Odczyt struktur poszczególnych formatów -------------------------------------


def _png_chunks(data: bytes):
    pos = len(PNG_SIGNATURE)
    while pos + 8 <= len(data):
        length, kind = struct.unpack(">I4s", data[pos : pos + 8])
        yield kind, data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if kind == b"IEND":
            return


def _webp_chunks(data: bytes, start: int = 12, end: int | None = None):
    end = len(data) if end is None else end
    pos = start
    while pos + 8 <= end:
        kind, size = struct.unpack("<4sI", data[pos : pos + 8])
        yield kind, data[pos + 8 : pos + 8 + size]
        pos += 8 + size + (size & 1)


def _gif_frame_count(data: bytes) -> int:
    """Liczy bloki obrazu (0x2C), przechodząc po strukturze pliku GIF."""
    pos = 13
    if data[10] & 0x80:
        pos += 3 * (2 << (data[10] & 0x07))
    frames = 0

    def skip_sub_blocks(p: int) -> int:
        while p < len(data):
            size = data[p]
            p += 1
            if size == 0:
                return p
            p += size
        return p

    while pos < len(data):
        marker = data[pos]
        if marker == 0x3B:  # trailer
            break
        if marker == 0x21:  # rozszerzenie: etykieta + podbloki
            pos = skip_sub_blocks(pos + 2)
        elif marker == 0x2C:  # image descriptor
            frames += 1
            packed = data[pos + 9] if pos + 9 < len(data) else 0
            pos += 10
            if packed & 0x80:
                pos += 3 * (2 << (packed & 0x07))
            pos = skip_sub_blocks(pos + 1)  # +1: LZW minimum code size
        else:
            break  # uszkodzony plik: zwracamy to, co policzone
    return frames


def count_frames(data: bytes) -> int | None:
    """Liczba klatek; None, gdy formatu nie da się policzyć (np. sekwencja AVIF)."""
    kind = detect_type(data)
    if kind is None:
        return None
    ext = kind[1]
    if ext == "gif":
        return _gif_frame_count(data)
    if ext == "png":
        for chunk, body in _png_chunks(data):
            if chunk == b"acTL":
                return struct.unpack(">I", body[0:4])[0]
            if chunk == b"IDAT":
                break
        return 1
    if ext == "webp":
        anmf = sum(1 for chunk, _ in _webp_chunks(data) if chunk == b"ANMF")
        return anmf or 1
    if ext == "avif":
        return None if b"avis" in _avif_brands(data) else 1
    return 1


def is_animated(data: bytes) -> bool:
    kind = detect_type(data)
    if kind is None:
        return False
    if kind[1] == "webp" and any(chunk in (b"ANIM", b"ANMF") for chunk, _ in _webp_chunks(data)):
        return True
    if kind[1] == "avif":
        return b"avis" in _avif_brands(data)
    frames = count_frames(data)
    return frames is not None and frames > 1


def image_size(data: bytes) -> tuple[int, int] | None:
    kind = detect_type(data)
    if kind is None:
        return None
    ext = kind[1]
    try:
        if ext == "png":
            return struct.unpack(">II", data[16:24])
        if ext == "gif":
            return struct.unpack("<HH", data[6:10])
        if ext == "webp":
            for chunk, body in _webp_chunks(data):
                if chunk == b"VP8X":
                    return (int.from_bytes(body[4:7], "little") + 1, int.from_bytes(body[7:10], "little") + 1)
                if chunk == b"VP8 ":
                    w, h = struct.unpack("<HH", body[6:10])
                    return (w & 0x3FFF, h & 0x3FFF)
                if chunk == b"VP8L":
                    bits = struct.unpack("<I", body[1:5])[0]
                    return ((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1)
            return None
        if ext == "avif":
            pos = data.find(b"ispe")
            if pos < 0:
                return None
            return struct.unpack(">II", data[pos + 8 : pos + 16])
    except struct.error:
        return None
    return None


# --- Nazwy plików -----------------------------------------------------------------


def safe_filename(name: str, ext: str) -> str:
    """Nazwa pliku z nazwy emotki; znaki spoza [A-Za-z0-9_.-] kodowane jako %XX (UTF-8)."""
    stem = "".join(
        ch if ch in SAFE_FILENAME_CHARS else "".join(f"%{b:02X}" for b in ch.encode("utf-8")) for ch in name
    )
    # Kropka na początku (plik ukryty) i nazwy zarezerwowane Windows: kodujemy pierwszy znak.
    if stem.startswith(".") or stem.upper() in WINDOWS_RESERVED:
        stem = f"%{ord(stem[0]):02X}{stem[1:]}"
    return f"{stem}.{ext}"


def section_dirname(section: str | None) -> str:
    """Katalog sekcji w assets/emotes/; wpisy bez sekcji trafiają do `_`."""
    return safe_filename(section, "x")[:-2] if section else "_"


def unquote_filename(stem: str) -> str:
    return urllib.parse.unquote(stem, encoding="utf-8")


# --- Decyzja o pominięciu ---------------------------------------------------------


def is_unchanged(prev_entry: dict | None, local_sha256: str | None, remote_sha256: str) -> bool:
    """Plik jest niezmieniony, gdy manifest, plik na dysku i pobrana treść mają ten sam sha256."""
    return (
        prev_entry is not None
        and local_sha256 is not None
        and prev_entry.get("sha256") == local_sha256 == remote_sha256
    )


def conditional_headers(prev_entry: dict | None, local_sha256: str | None) -> dict[str, str]:
    """Nagłówki zapytania warunkowego — tylko gdy lokalny plik zgadza się z manifestem."""
    if prev_entry is None or local_sha256 is None or prev_entry.get("sha256") != local_sha256:
        return {}
    headers = {}
    if prev_entry.get("etag"):
        headers["If-None-Match"] = prev_entry["etag"]
    if prev_entry.get("last_modified"):
        headers["If-Modified-Since"] = prev_entry["last_modified"]
    return headers


def build_manifest_entry(entry: EmoteEntry, data: bytes, etag: str | None, last_modified: str | None) -> dict:
    kind = detect_type(data)
    if kind is None:
        raise ValueError(f"{entry.name}: nierozpoznany format pliku (pierwsze bajty: {data[:12]!r})")
    content_type, ext = kind
    size = image_size(data) or (None, None)
    return {
        "name": entry.name,
        "file": f"{section_dirname(entry.section)}/{safe_filename(entry.file_stem or entry.name, ext)}",
        "url": entry.url,
        "section": entry.section,
        "scale": entry.scale,
        "content_type": content_type,
        "animated": is_animated(data),
        "frames": count_frames(data),
        "width": size[0],
        "height": size[1],
        "bytes": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
        "etag": etag,
        "last_modified": last_modified,
    }


# --- Sieć i pliki (bez testów jednostkowych) -----------------------------------------


def _file_sha256(path: Path) -> str | None:
    try:
        return hashlib.sha256(path.read_bytes()).hexdigest()
    except FileNotFoundError:
        return None


def _atomic_write(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=path.parent, prefix=".tmp-")
    try:
        with os.fdopen(fd, "wb") as fh:
            fh.write(data)
        os.replace(tmp, path)
    except BaseException:
        if os.path.exists(tmp):
            os.unlink(tmp)
        raise


class Throttle:
    """Wspólna dla wątków minimalna przerwa między startami kolejnych zapytań."""

    def __init__(self, delay: float):
        self.delay = delay
        self.lock = threading.Lock()
        self.next_at = 0.0

    def wait(self) -> None:
        with self.lock:
            now = time.monotonic()
            start = max(now, self.next_at)
            self.next_at = start + self.delay
        time.sleep(max(0.0, start - now))


@dataclass
class Result:
    entry: EmoteEntry
    status: str  # downloaded | updated | skipped | error
    manifest_entry: dict | None = None
    detail: str = ""


def fetch_one(entry: EmoteEntry, prev: dict | None, out_dir: Path, throttle: Throttle, timeout: float,
              retries: int = 2) -> Result:
    local_path = out_dir / prev["file"] if prev else None
    local_sha = _file_sha256(local_path) if local_path else None
    headers = {"User-Agent": USER_AGENT, "Accept": "image/avif,image/webp,image/png,image/gif,*/*"}
    headers.update(conditional_headers(prev, local_sha))

    last_error = ""
    for attempt in range(retries + 1):
        throttle.wait()
        try:
            request = urllib.request.Request(entry.url, headers=headers)
            with urllib.request.urlopen(request, timeout=timeout) as response:
                data = response.read()
                etag = response.headers.get("ETag")
                last_modified = response.headers.get("Last-Modified")
                server_type = response.headers.get_content_type()
            break
        except urllib.error.HTTPError as exc:
            if exc.code == 304:
                # Serwer potwierdził, że plik się nie zmienił; lokalna kopia zgodna z manifestem.
                return Result(entry, "skipped", _refresh_entry(prev, entry), "304")
            last_error = f"HTTP {exc.code}"
            if exc.code < 500 and exc.code != 429:
                return Result(entry, "error", prev, last_error)
        except (urllib.error.URLError, TimeoutError, OSError) as exc:
            last_error = f"{type(exc).__name__}: {getattr(exc, 'reason', exc)}"
        time.sleep(1.0 * (attempt + 1))
    else:
        return Result(entry, "error", prev, last_error)

    try:
        new_entry = build_manifest_entry(entry, data, etag, last_modified)
    except ValueError as exc:
        return Result(entry, "error", prev, f"{exc} (Content-Type serwera: {server_type})")

    if server_type != new_entry["content_type"]:
        print(f"  uwaga: {entry.name}: serwer podaje {server_type}, bajty wskazują {new_entry['content_type']}",
              file=sys.stderr)

    if prev and prev["file"] == new_entry["file"] and is_unchanged(prev, local_sha, new_entry["sha256"]):
        return Result(entry, "skipped", new_entry, "sha256")

    _atomic_write(out_dir / new_entry["file"], data)
    if prev and prev["file"] != new_entry["file"] and local_path and local_path.exists():
        local_path.unlink()  # zmiana formatu (np. png -> gif): usuwamy stary plik
    return Result(entry, "updated" if prev else "downloaded", new_entry)


def _refresh_entry(prev: dict, entry: EmoteEntry) -> dict:
    """Wpis z poprzedniego manifestu z aktualną nazwą sekcji i adresem z listy."""
    return dict(prev, name=entry.name, url=entry.url, section=entry.section, scale=entry.scale)


def load_manifest(path: Path) -> dict:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        return {}


def run(input_path: Path, out_dir: Path, workers: int, delay: float, timeout: float) -> int:
    entries = assign_unique_stems(parse_emote_list(input_path.read_text(encoding="utf-8")))
    out_dir.mkdir(parents=True, exist_ok=True)
    manifest_path = out_dir / "manifest.json"
    previous = {e["url"]: e for e in load_manifest(manifest_path).get("emotes", [])}

    for names in find_case_collisions(entries):
        print(f"uwaga: nazwy różnią się tylko wielkością liter: {', '.join(names)} "
              "(kolizja plików na systemach bez rozróżniania wielkości liter)", file=sys.stderr)

    print(f"Emotek na liście: {len(entries)}; pobieranie ({workers} naraz, przerwa {delay}s)...")
    throttle = Throttle(delay)
    results: list[Result] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
        futures = [pool.submit(fetch_one, e, previous.get(e.url), out_dir, throttle, timeout) for e in entries]
        for future in concurrent.futures.as_completed(futures):
            result = future.result()
            results.append(result)
            if result.status == "error":
                print(f"  BŁĄD {result.entry.name}: {result.detail}", file=sys.stderr)

    by_entry = {r.entry: r for r in results}
    manifest = {
        "fetched_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "source": os.path.relpath(input_path, REPO_ROOT) if input_path.is_relative_to(REPO_ROOT) else str(input_path),
        "emotes": [by_entry[e].manifest_entry for e in entries if by_entry[e].manifest_entry],
    }
    _atomic_write(manifest_path, (json.dumps(manifest, ensure_ascii=False, indent=2) + "\n").encode("utf-8"))

    counts = {s: sum(1 for r in results if r.status == s) for s in ("downloaded", "updated", "skipped", "error")}
    print(
        f"\nRaport: pobrane nowe {counts['downloaded']}, zaktualizowane {counts['updated']}, "
        f"pominięte (bez zmian) {counts['skipped']}, błędy {counts['error']}"
    )
    skipped_304 = sum(1 for r in results if r.status == "skipped" and r.detail == "304")
    if counts["skipped"]:
        print(f"  pominięte: {skipped_304} przez 304 Not Modified, {counts['skipped'] - skipped_304} przez zgodny sha256")
    errors = sorted((r for r in results if r.status == "error"), key=lambda r: r.entry.line)
    for r in errors:
        print(f"  błąd: {r.entry.name} {r.entry.url} — {r.detail}")
    print(f"Manifest: {manifest_path}")
    return 1 if errors else 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Pobiera emotki Poorchat do assets/emotes/.")
    parser.add_argument("input", nargs="?", type=Path, default=DEFAULT_INPUT,
                        help="plik z listą `<nazwa> <adres>` (domyślnie inbox/emotes.txt)")
    parser.add_argument("--out", type=Path, default=DEFAULT_OUTPUT, help="katalog wyjściowy")
    parser.add_argument("--workers", type=int, default=4, help="liczba równoległych pobrań (domyślnie 4)")
    parser.add_argument("--delay", type=float, default=0.2, help="minimalna przerwa między zapytaniami [s]")
    parser.add_argument("--timeout", type=float, default=20.0, help="timeout pojedynczego zapytania [s]")
    args = parser.parse_args(argv)
    try:
        return run(args.input.resolve(), args.out.resolve(), max(1, min(args.workers, 8)), args.delay, args.timeout)
    except ValueError as exc:
        print(f"błąd danych wejściowych: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
