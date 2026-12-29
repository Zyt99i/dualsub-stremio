"""Kodi subtitle addon for self-hosted DualSub (2- and 3-language merged SRTs)."""

import json
import os
import re
import sys
import urllib.parse
import urllib.request

import xbmc
import xbmcaddon
import xbmcgui
import xbmcplugin
import xbmcvfs

ADDON = xbmcaddon.Addon()
ADDON_ID = ADDON.getAddonInfo("id")
HANDLE = int(sys.argv[1]) if len(sys.argv) > 1 else -1
TEMP_DIR = xbmcvfs.translatePath(f"special://temp/{ADDON_ID}/")
IMDB_RE = re.compile(r"(tt\d{5,10})", re.I)
COMBO_RE = re.compile(r"^[a-z0-9,+_-]{3,48}$")
SAFE_NAME_RE = re.compile(r"[^A-Za-z0-9._+-]")


def log(msg: str, level: int = xbmc.LOGINFO) -> None:
    xbmc.log(f"[{ADDON_ID}] {msg}", level)


def get_params() -> dict[str, str]:
    raw = sys.argv[2].lstrip("?") if len(sys.argv) > 2 else ""
    return {k: v[0] for k, v in urllib.parse.parse_qs(raw).items() if v}


def get_server_base() -> str:
    base = (ADDON.getSetting("server_url") or "http://127.0.0.1:8891").strip().rstrip("/")
    parsed = urllib.parse.urlparse(base)
    if parsed.scheme not in ("http", "https") or not parsed.netloc:
        return "http://127.0.0.1:8891"
    return base


def extract_imdb_id() -> str:
    for label in (
        "VideoPlayer.IMDBNumber",
        "ListItem.IMDBNumber",
        "VideoPlayer.UniqueID(imdb)",
        "ListItem.UniqueID(imdb)",
    ):
        val = xbmc.getInfoLabel(label) or ""
        m = IMDB_RE.search(val)
        if m:
            return m.group(1).lower()
    # Fallback: check filename/path for embedded tt1234567
    for label in ("Player.Filenameandpath", "Player.Filename"):
        val = xbmc.getInfoLabel(label) or ""
        m = IMDB_RE.search(val)
        if m:
            return m.group(1).lower()
    return ""


def detect_media_context() -> tuple[str, str, str]:
    """Returns (media_type, clean_id, filename_hint)."""
    imdb = extract_imdb_id()
    season_s = (xbmc.getInfoLabel("VideoPlayer.Season") or "").strip()
    episode_s = (xbmc.getInfoLabel("VideoPlayer.Episode") or "").strip()
    filename = (xbmc.getInfoLabel("Player.Filename") or "").strip()

    if season_s.isdigit() and episode_s.isdigit() and int(season_s) > 0 and int(episode_s) > 0:
        return "series", f"{imdb}:{int(season_s)}:{int(episode_s)}" if imdb else "", filename
    return "movie", imdb, filename


def build_search_url(base: str, mtype: str, clean_id: str, filename: str) -> str:
    combos = (ADDON.getSetting("custom_combos") or "").strip().lower()
    prefix = f"{base}/c/{combos}" if combos and COMBO_RE.match(combos) else base
    if filename:
        extra = f"filename={urllib.parse.quote(filename, safe='._-')}"
        return f"{prefix}/subtitles/{mtype}/{clean_id}/{extra}.json"
    return f"{prefix}/subtitles/{mtype}/{clean_id}.json"


def normalize_download_url(raw_url: str, base: str, styled: bool) -> str:
    parsed = urllib.parse.urlparse(raw_url)
    base_parsed = urllib.parse.urlparse(base)
    # Rebase onto configured server_url so LAN/Docker hosts always resolve from Kodi
    rebased = urllib.parse.urlunparse(
        (
            base_parsed.scheme,
            base_parsed.netloc,
            parsed.path,
            "",
            f"styled={'1' if styled else '0'}",
            "",
        )
    )
    return rebased


def action_search(params: dict[str, str]) -> None:
    base = get_server_base()
    mtype, clean_id, filename = detect_media_context()

    # Allow manual IMDb entry (e.g. "tt0137523" or "tt0944947:1:1") in Kodi's Manual Search box
    manual = (params.get("searchstring") or "").strip()
    if manual:
        m = IMDB_RE.search(manual)
        if m:
            rest = manual[m.start() :].split()[0]
            if ":" in rest:
                mtype, clean_id = "series", rest.lower()
            else:
                mtype, clean_id = "movie", m.group(1).lower()

    if not clean_id:
        xbmcgui.Dialog().notification(
            "DualSub",
            "No IMDb ID found. Use Manual Search with tt1234567.",
            xbmcgui.NOTIFICATION_WARNING,
            4000,
        )
        return

    url = build_search_url(base, mtype, clean_id, filename)
    log(f"Querying {url}")
    try:
        req = urllib.request.Request(url, headers={"User-Agent": f"{ADDON_ID}/0.4.1"})
        with urllib.request.urlopen(req, timeout=12) as resp:
            payload = json.loads(resp.read().decode("utf-8"))
    except Exception as exc:
        log(f"Search failed: {exc}", xbmc.LOGERROR)
        xbmcgui.Dialog().notification("DualSub", f"Server error: {exc}", xbmcgui.NOTIFICATION_ERROR, 4000)
        return

    styled = ADDON.getSetting("styled_html").lower() != "false"
    subtitles = payload.get("subtitles") or []
    for item in subtitles:
        raw_url = item.get("url") or ""
        label = item.get("label") or item.get("id") or "DualSub"
        sub_id = item.get("id") or "dualsub"
        if not raw_url:
            continue
        dl_url = normalize_download_url(raw_url, base, styled)
        li = xbmcgui.ListItem(label="Multi", label2=label)
        li.setArt({"icon": "5"})
        plugin_url = (
            f"plugin://{ADDON_ID}/?"
            + urllib.parse.urlencode({"action": "download", "url": dl_url, "id": sub_id})
        )
        xbmcplugin.addDirectoryItem(handle=HANDLE, url=plugin_url, listitem=li, isFolder=False)


def action_download(params: dict[str, str]) -> None:
    url = params.get("url") or ""
    sub_id = SAFE_NAME_RE.sub("_", params.get("id") or "dualsub")[:80]
    base = get_server_base()
    parsed = urllib.parse.urlparse(url)
    base_parsed = urllib.parse.urlparse(base)
    if parsed.scheme not in ("http", "https") or parsed.netloc != base_parsed.netloc:
        log(f"Blocked unexpected download host: {url}", xbmc.LOGERROR)
        return

    if not xbmcvfs.exists(TEMP_DIR):
        xbmcvfs.mkdirs(TEMP_DIR)

    dest = os.path.join(TEMP_DIR, f"{sub_id}.srt")
    try:
        req = urllib.request.Request(url, headers={"User-Agent": f"{ADDON_ID}/0.4.1"})
        with urllib.request.urlopen(req, timeout=20) as resp:
            data = resp.read(4 * 1024 * 1024)
        with open(dest, "wb") as f:
            f.write(data)
    except Exception as exc:
        log(f"Download failed: {exc}", xbmc.LOGERROR)
        xbmcgui.Dialog().notification("DualSub", f"Download failed: {exc}", xbmcgui.NOTIFICATION_ERROR, 4000)
        return

    li = xbmcgui.ListItem(label=dest)
    xbmcplugin.addDirectoryItem(handle=HANDLE, url=dest, listitem=li, isFolder=False)


def main() -> None:
    params = get_params()
    action = params.get("action") or "search"
    if action in ("search", "manualsearch"):
        action_search(params)
    elif action == "download":
        action_download(params)
    xbmcplugin.endOfDirectory(HANDLE)


if __name__ == "__main__":
    main()
