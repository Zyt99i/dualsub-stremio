#!/usr/bin/env python3
"""Merge 2 or 3 language SRT files (default: FIN+AR and ENG+AR) into smooth, anti-flicker Dual/Triple SRTs."""

import bisect
import json
import os
import re
import sys
from pathlib import Path

TIME_RE = re.compile(
    r"(\d{1,2}):(\d{2}):(\d{2})[,.](\d{1,3})\s*-->\s*(\d{1,2}):(\d{2}):(\d{2})[,.](\d{1,3})"
)
VIDEO_EXTS = {".mkv", ".mp4", ".avi", ".m4v", ".mov", ".ts", ".webm"}
TAG_RE = re.compile(r"\{\\[^}]*\}|<[^>]+>")
BIDI_CTRL_RE = re.compile(r"[\u200e\u200f\u202a-\u202e\u2066-\u2069]")
AD_RE = re.compile(
    r"opensubtitles|osdb\.link|subtitles by|ray\.so|"
    r"kyll.{1,4}stynyt tekstitysten etsimiseen|"
    r"paina play\.\s*tekstitykset ilmestyv|ray luo ne",
    re.I,
)

# Reading-time & anti-flicker tuning (milliseconds)
MIN_READ_MS = 1900        # Minimum comfortable dwell time when silence allows
READ_BASE_MS = 750        # Reaction / eye-shift overhead for dual-language reading
READ_MS_PER_CHAR = 55     # ~18 chars/sec reading pace
MAX_EXTRA_HOLD_MS = 1500  # Never linger more than +1.5s past original end
MAX_CUE_MS = 6500
SAME_LANG_GAP_MS = 60     # Keep tiny breath between distinct same-language cues
SNAP_MS = 550             # Align near-simultaneous FI/AR transitions to kill flicker
MIN_CUE_AFTER_SNAP_MS = 700
ABSORB_SLIVER_MS = 650    # Absorb residual short transition slivers
TOP_COLOR = "#FFE57F"     # Soft warm yellow for top language (e.g. Finnish / English)
MID_COLOR = "#A7D8FF"     # Soft sky blue for middle language in 3-language mode
LTR_FONT_SIZE = 13        # Scales ~19% smaller on mpv/libass (default 16); <small> scales 20% on ExoPlayer
RTL_FONT_SIZE = 14        # Slightly larger so Arabic/RTL script matches Latin visual height
LTR_COMPACT_MAX = 64      # Join single-speaker 2-line wraps into 1 compact line up to this length
RTL_COMPACT_MAX = 58

LANG_META: dict[str, tuple[str, tuple[str, ...], bool, list[str]]] = {
    "fi": ("FIN", ("fi", "fin"), False, ["utf-8-sig", "utf-8", "cp1252", "latin-1"]),
    "ar": ("AR", ("ar", "ara"), True, ["utf-8-sig", "utf-8", "cp1256", "iso-8859-6"]),
    "en": ("ENG", ("en", "eng"), False, ["utf-8-sig", "utf-8", "cp1252", "latin-1"]),
    "sv": ("SWE", ("sv", "swe"), False, ["utf-8-sig", "utf-8", "cp1252", "latin-1"]),
    "de": ("GER", ("de", "deu", "ger"), False, ["utf-8-sig", "utf-8", "cp1252", "latin-1"]),
    "fr": ("FRE", ("fr", "fra", "fre"), False, ["utf-8-sig", "utf-8", "cp1252", "latin-1"]),
    "es": ("SPA", ("es", "spa"), False, ["utf-8-sig", "utf-8", "cp1252", "latin-1"]),
    "it": ("ITA", ("it", "ita"), False, ["utf-8-sig", "utf-8", "cp1252", "latin-1"]),
    "tr": ("TUR", ("tr", "tur"), False, ["utf-8-sig", "utf-8", "cp1254", "latin-1"]),
    "ru": ("RUS", ("ru", "rus"), False, ["utf-8-sig", "utf-8", "cp1251", "utf-8"]),
    "pt": ("POR", ("pt", "por", "pb", "pt-br"), False, ["utf-8-sig", "utf-8", "cp1252", "latin-1"]),
    "nl": ("DUT", ("nl", "nld", "dut"), False, ["utf-8-sig", "utf-8", "cp1252", "latin-1"]),
    "pl": ("POL", ("pl", "pol"), False, ["utf-8-sig", "utf-8", "cp1250", "latin-1"]),
    "no": ("NOR", ("no", "nor", "nb"), False, ["utf-8-sig", "utf-8", "cp1252", "latin-1"]),
    "da": ("DAN", ("da", "dan"), False, ["utf-8-sig", "utf-8", "cp1252", "latin-1"]),
    "ko": ("KOR", ("ko", "kor"), False, ["utf-8-sig", "utf-8"]),
    "ja": ("JPN", ("ja", "jpn"), False, ["utf-8-sig", "utf-8"]),
    "zh": ("ZHO", ("zh", "zho", "chi", "zh-cn", "zh-tw"), False, ["utf-8-sig", "utf-8"]),
    "hi": ("HIN", ("hi", "hin"), False, ["utf-8-sig", "utf-8"]),
    "fa": ("PER", ("fa", "fas", "per"), True, ["utf-8-sig", "utf-8", "cp1256"]),
    "he": ("HEB", ("he", "heb", "iw"), True, ["utf-8-sig", "utf-8", "cp1255"]),
    "ur": ("URD", ("ur", "urd"), True, ["utf-8-sig", "utf-8", "cp1256"]),
    "uk": ("UKR", ("uk", "ukr"), False, ["utf-8-sig", "utf-8", "cp1251"]),
    "el": ("GRE", ("el", "ell", "gre"), False, ["utf-8-sig", "utf-8", "cp1253"]),
    "cs": ("CZE", ("cs", "ces", "cze"), False, ["utf-8-sig", "utf-8", "cp1250"]),
    "ro": ("RUM", ("ro", "ron", "rum"), False, ["utf-8-sig", "utf-8", "cp1250"]),
    "hu": ("HUN", ("hu", "hun"), False, ["utf-8-sig", "utf-8", "cp1250"]),
    "id": ("IND", ("id", "ind"), False, ["utf-8-sig", "utf-8", "cp1252"]),
}
ALIAS_TO_CODE: dict[str, str] = {
    alias: code for code, (_, aliases, _, _) in LANG_META.items() for alias in aliases
}
DEFAULT_COMBOS: list[list[str]] = [["fi", "ar"], ["en", "ar"]]


def read_text_auto(path: Path, encodings: list[str]) -> str:
    raw = path.read_bytes()
    for enc in encodings:
        try:
            return raw.decode(enc)
        except UnicodeDecodeError:
            continue
    return raw.decode("utf-8", errors="replace")


def to_ms(h: str, m: str, s: str, ms: str) -> int:
    ms_padded = ms.ljust(3, "0")[:3]
    return ((int(h) * 3600 + int(m) * 60 + int(s)) * 1000) + int(ms_padded)


def fmt_ms(total_ms: int) -> str:
    total_ms = max(0, int(total_ms))
    ms = total_ms % 1000
    total_s = total_ms // 1000
    s = total_s % 60
    total_m = total_s // 60
    m = total_m % 60
    h = total_m // 60
    return f"{h:02d}:{m:02d}:{s:02d},{ms:03d}"


def clean_line(line: str) -> str:
    line = TAG_RE.sub("", line)
    line = BIDI_CTRL_RE.sub("", line)
    return line.strip()


def parse_srt(path: Path, encodings: list[str]) -> list[list]:
    text = read_text_auto(path, encodings).replace("\r\n", "\n").replace("\r", "\n")
    blocks = re.split(r"\n{2,}", text.strip())
    cues: list[list] = []
    for block in blocks:
        if AD_RE.search(block):
            continue
        lines = [ln.strip() for ln in block.split("\n") if ln.strip() != ""]
        if not lines:
            continue
        time_idx = None
        m = None
        for idx, ln in enumerate(lines[:2]):
            m = TIME_RE.search(ln)
            if m:
                time_idx = idx
                break
        if time_idx is None or m is None:
            continue
        start = to_ms(*m.groups()[:4])
        end = to_ms(*m.groups()[4:])
        if end <= start:
            continue
        body_lines = [clean_line(ln) for ln in lines[time_idx + 1 :]]
        body = "\n".join(ln for ln in body_lines if ln)
        if body:
            cues.append([start, end, body])

    cues.sort(key=lambda c: (c[0], c[1]))
    # Resolve overlapping cues within the same language
    resolved: list[list] = []
    for s, e, body in cues:
        if resolved and s < resolved[-1][1]:
            if e <= resolved[-1][1]:
                if body not in resolved[-1][2]:
                    resolved[-1][2] += "\n" + body
                continue
            resolved[-1][1] = s
        if e > s:
            resolved.append([s, e, body])
    return resolved


def pad_reading_time(cues: list[list]) -> list[list]:
    """Extend short cues cleanly into available silence without overlapping the next cue."""
    out = [list(c) for c in cues]
    for i, (s, e, body) in enumerate(out):
        plain_len = len(re.sub(r"\s+", " ", body))
        target = min(MAX_CUE_MS, max(MIN_READ_MS, READ_BASE_MS + plain_len * READ_MS_PER_CHAR))
        desired_end = min(e + MAX_EXTRA_HOLD_MS, max(e, s + target))
        if i + 1 < len(out):
            limit = out[i + 1][0] - SAME_LANG_GAP_MS
            desired_end = min(desired_end, limit) if limit > e else e
        out[i][1] = max(e, desired_end)
    return out


def align_boundaries(fi: list[list], ar: list[list]) -> tuple[list[list], list[list]]:
    """Snap near-simultaneous FI/AR transitions together so subtitles update cleanly in unison."""
    fi = [list(c) for c in fi]
    ar = [list(c) for c in ar]
    for slave, master in ((ar, fi), (fi, ar)):
        master_pts = sorted({t for s, e, _ in master for t in (s, e)})
        if not master_pts:
            continue
        for i, cue in enumerate(slave):
            s, e, _ = cue
            # Snap start to nearest companion boundary (trimming previous cue's padded tail if needed)
            idx = bisect.bisect_left(master_pts, s)
            cands = []
            if idx < len(master_pts):
                cands.append(master_pts[idx])
            if idx > 0:
                cands.append(master_pts[idx - 1])
            if cands:
                best = min(cands, key=lambda t: abs(t - s))
                if abs(best - s) <= SNAP_MS and best < e - MIN_CUE_AFTER_SNAP_MS:
                    prev_ok = (i == 0) or (best >= slave[i - 1][0] + MIN_CUE_AFTER_SNAP_MS)
                    if prev_ok:
                        if i > 0 and slave[i - 1][1] > best:
                            slave[i - 1][1] = best
                        cue[0] = best

            # Snap end to nearest companion boundary
            s, e, _ = cue
            idx = bisect.bisect_left(master_pts, e)
            cands = []
            if idx < len(master_pts):
                cands.append(master_pts[idx])
            if idx > 0:
                cands.append(master_pts[idx - 1])
            if cands:
                best = min(cands, key=lambda t: abs(t - e))
                if abs(best - e) <= SNAP_MS and best > s + MIN_CUE_AFTER_SNAP_MS:
                    next_ok = (i + 1 == len(slave)) or (best <= slave[i + 1][0])
                    if next_ok:
                        cue[1] = best
    return fi, ar


def compact_lines(text: str, max_len: int) -> str:
    """Join single-speaker multi-line wraps into one clean line to halve vertical height."""
    lines = [ln.strip() for ln in text.split("\n") if ln.strip()]
    if len(lines) <= 1:
        return "\n".join(lines)
    # Keep separate lines when it's a two-speaker dash exchange (e.g. "- Yes.\n- No.")
    if any(ln.startswith(("-", "–", "—")) for ln in lines[1:]):
        return "\n".join(lines)
    joined = re.sub(r"\s+", " ", " ".join(lines)).strip()
    return joined if len(joined) <= max_len else "\n".join(lines)


def format_track(text: str, lang: str, idx: int, total: int) -> str:
    _, _, is_rtl, _ = LANG_META[lang]
    text = compact_lines(text, RTL_COMPACT_MAX if is_rtl else LTR_COMPACT_MAX)
    open_bidi = "\u202B" if is_rtl else "\u202A"
    size = RTL_FONT_SIZE if is_rtl else LTR_FONT_SIZE
    is_bottom = (idx + 1) == total
    if idx == 0:
        color_attr = f' color="{TOP_COLOR}"'
    elif not is_bottom:
        color_attr = f' color="{MID_COLOR}"'
    else:
        color_attr = ""
    return "\n".join(
        f'<font{color_attr} size="{size}"><small>{open_bidi}{ln}\u202C</small></font>'
        for ln in text.split("\n")
    )


def snap_slave_to_master(slave: list[list], master: list[list]) -> list[list]:
    slave = [list(c) for c in slave]
    master_pts = sorted({t for s, e, _ in master for t in (s, e)})
    if not master_pts:
        return slave
    for i, cue in enumerate(slave):
        s, e, _ = cue
        idx = bisect.bisect_left(master_pts, s)
        cands = []
        if idx < len(master_pts):
            cands.append(master_pts[idx])
        if idx > 0:
            cands.append(master_pts[idx - 1])
        if cands:
            best = min(cands, key=lambda t: abs(t - s))
            if abs(best - s) <= SNAP_MS and best < e - MIN_CUE_AFTER_SNAP_MS:
                prev_ok = (i == 0) or (best >= slave[i - 1][0] + MIN_CUE_AFTER_SNAP_MS)
                if prev_ok:
                    if i > 0 and slave[i - 1][1] > best:
                        slave[i - 1][1] = best
                    cue[0] = best

        s, e, _ = cue
        idx = bisect.bisect_left(master_pts, e)
        cands = []
        if idx < len(master_pts):
            cands.append(master_pts[idx])
        if idx > 0:
            cands.append(master_pts[idx - 1])
        if cands:
            best = min(cands, key=lambda t: abs(t - e))
            if abs(best - e) <= SNAP_MS and best > s + MIN_CUE_AFTER_SNAP_MS:
                next_ok = (i + 1 == len(slave)) or (best <= slave[i + 1][0])
                if next_ok:
                    cue[1] = best
    return slave


def merge_multi(tracks: list[tuple[str, list[list]]]) -> list[tuple[int, int, str]]:
    """Merge 2 or 3 language cue lists into anti-flicker combined SRT cues."""
    n = len(tracks)
    if n < 2 or n > 3:
        return []
    langs = [lang for lang, _ in tracks]
    padded = [pad_reading_time(raw) for _, raw in tracks]
    for i in range(1, n):
        padded[i] = snap_slave_to_master(padded[i], padded[0])
    padded[0] = snap_slave_to_master(padded[0], padded[1])

    points = sorted({t for track in padded for s, e, _ in track for t in (s, e)})
    if len(points) < 2:
        return []

    segs: list[list] = []
    for i in range(len(points) - 1):
        t0, t1 = points[i], points[i + 1]
        if t1 - t0 < 80:
            continue
        mid = (t0 + t1) / 2.0
        texts = ["\n".join(txt for s, e, txt in track if s <= mid < e) for track in padded]
        if all(not t for t in texts):
            continue
        segs.append([t0, t1, texts])

    def is_subset_drop(short: list[str], neighbor: list[str]) -> bool:
        saw_drop = False
        saw_keep = False
        for s_txt, nb_txt in zip(short, neighbor):
            if not s_txt and nb_txt:
                saw_drop = True
            elif s_txt == nb_txt:
                if s_txt:
                    saw_keep = True
            else:
                return False
        return saw_drop and saw_keep

    def is_staggered_swap(short: list[str], prev_t: list[str], next_t: list[str]) -> bool:
        return (
            all(s == p or s == nx for s, p, nx in zip(short, prev_t, next_t))
            and short != prev_t
            and short != next_t
        )

    changed = True
    while changed:
        changed = False
        out: list[list] = []
        i = 0
        while i < len(segs):
            seg = segs[i]
            dur = seg[1] - seg[0]
            if dur < ABSORB_SLIVER_MS:
                prev = out[-1] if out and seg[0] - out[-1][1] <= 120 else None
                nxt = segs[i + 1] if i + 1 < len(segs) and segs[i + 1][0] - seg[1] <= 120 else None
                if prev and is_subset_drop(seg[2], prev[2]):
                    prev[1] = seg[1]
                    changed = True
                    i += 1
                    continue
                if nxt and is_subset_drop(seg[2], nxt[2]):
                    nxt[0] = seg[0]
                    changed = True
                    i += 1
                    continue
                if prev and nxt and is_staggered_swap(seg[2], prev[2], nxt[2]):
                    if (prev[1] - prev[0]) <= (nxt[1] - nxt[0]):
                        prev[1] = seg[1]
                    else:
                        nxt[0] = seg[0]
                    changed = True
                    i += 1
                    continue
            out.append(seg)
            i += 1

        coal: list[list] = []
        for s, e, texts in out:
            if coal and coal[-1][2] == texts and s - coal[-1][1] <= 150:
                coal[-1][1] = e
            else:
                coal.append([s, e, texts])
        segs = coal

    result: list[tuple[int, int, str]] = []
    for s, e, texts in segs:
        parts = [
            format_track(txt, langs[idx], idx, n)
            for idx, txt in enumerate(texts)
            if txt
        ]
        if parts:
            result.append((s, e, "\n".join(parts)))
    return result


def merge_dual(fi_raw: list[list], ar_raw: list[list]) -> list[tuple[int, int, str]]:
    return merge_multi([("fi", fi_raw), ("ar", ar_raw)])


def write_srt(path: Path, cues: list[tuple[int, int, str]]) -> None:
    if path.is_symlink():
        raise ValueError(f"Refusing to overwrite symlink: {path}")
    lines: list[str] = []
    for idx, (start, end, body) in enumerate(cues, 1):
        lines.append(f"{idx}\n{fmt_ms(start)} --> {fmt_ms(end)}\n{body}\n")
    tmp = path.with_suffix(".srt.tmp")
    tmp.write_text("\n".join(lines), encoding="utf-8")
    os.replace(tmp, path)


def find_video_stem(target: Path) -> tuple[Path, str] | None:
    if target.suffix.lower() in VIDEO_EXTS:
        return target.parent, target.stem
    parent = target.parent
    name = target.name
    for p in parent.iterdir():
        if p.is_file() and not p.is_symlink() and p.suffix.lower() in VIDEO_EXTS and name.startswith(p.stem + "."):
            return parent, p.stem
    return None


def pick_sub(parent: Path, stem: str, langs: tuple[str, ...]) -> Path | None:
    for lang in langs:
        for suffix in (
            f".{lang}.srt",
            f".{lang}.default.srt",
            f".{lang}.hi.srt",
            f".{lang}.sdh.srt",
            f".{lang}.forced.srt",
        ):
            candidate = parent / f"{stem}{suffix}"
            if candidate.is_file() and not candidate.is_symlink():
                return candidate
    return None


def parse_combos_spec(raw: str) -> list[list[str]]:
    combos: list[list[str]] = []
    for chunk in raw.split(","):
        chunk = chunk.strip()
        if not chunk:
            continue
        langs: list[str] = []
        valid = True
        for part in re.split(r"[+\-_]", chunk):
            code = ALIAS_TO_CODE.get(part.strip().lower())
            if not code or code in langs:
                valid = False
                break
            langs.append(code)
        if valid and 2 <= len(langs) <= 3 and langs not in combos:
            combos.append(langs)
    return combos[:4]


def resolve_combos(cli_langs: str | None) -> list[list[str]]:
    if cli_langs:
        parsed = parse_combos_spec(cli_langs)
        if parsed:
            return parsed
    env_spec = os.environ.get("DUALSUB_COMBOS", "").strip()
    if env_spec:
        parsed = parse_combos_spec(env_spec)
        if parsed:
            return parsed
    for prefs_candidate in (
        Path(os.environ.get("DUALSUB_PREFS_PATH", "")),
        Path("data/prefs.json"),
        Path.home() / ".config/dualsub-stremio/prefs.json",
    ):
        if prefs_candidate.is_file() and not prefs_candidate.is_symlink():
            try:
                data = json.loads(prefs_candidate.read_text(encoding="utf-8"))
                raw_combos = data.get("library_combos") or []
                combos = []
                for item in raw_combos:
                    if isinstance(item, list) and 2 <= len(item) <= 3:
                        norm = [ALIAS_TO_CODE.get(str(x).lower()) for x in item]
                        if all(norm) and len(set(norm)) == len(norm):
                            combos.append(norm)
                if combos:
                    return combos[:4]
            except Exception:
                pass
    return DEFAULT_COMBOS


def main() -> int:
    args = sys.argv[1:]
    cli_langs = None
    filtered: list[str] = []
    i = 0
    while i < len(args):
        if args[i] == "--langs" and i + 1 < len(args):
            cli_langs = args[i + 1]
            i += 2
            continue
        filtered.append(args[i])
        i += 1

    if not filtered:
        print("Usage: dualsub_fi_ar.py [--langs fi+ar,en+ar,fi+en+ar] <video_or_subtitle_path>", file=sys.stderr)
        return 1

    target = Path(filtered[0])
    found = find_video_stem(target)
    if not found:
        return 0
    parent, stem = found

    combos = resolve_combos(cli_langs)
    for combo in combos:
        sources: list[tuple[str, Path]] = []
        for lang in combo:
            _, aliases, _, _ = LANG_META[lang]
            sub = pick_sub(parent, stem, aliases)
            if not sub:
                sources = []
                break
            sources.append((lang, sub))
        if not sources:
            continue

        tracks: list[tuple[str, list[list]]] = []
        for lang, path in sources:
            _, _, _, encodings = LANG_META[lang]
            cues = parse_srt(path, encodings)
            if not cues:
                tracks = []
                break
            tracks.append((lang, cues))
        if not tracks:
            continue

        merged = merge_multi(tracks)
        if not merged:
            continue

        prefix = "Triple" if len(combo) == 3 else "Dual"
        tag = "-".join(LANG_META[l][0] for l in combo)
        out_path = parent / f"{stem}.{prefix} {tag}.und.srt"
        write_srt(out_path, merged)
        names = " + ".join(p.name for _, p in sources)
        print(f"Generated {out_path.name} ({len(merged)} cues from {names})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
