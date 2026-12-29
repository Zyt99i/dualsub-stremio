# DualSub Stremio

A fast, self-hosted, **fully customizable 2- and 3-language anti-flicker subtitle addon** for **Stremio**, **Nuvio**, **Kodi**, **Jellyfin**, **Plex**, and local media libraries — written in Rust with a pure-OLED web configurator.

Runs 100% locally with **zero API keys required** (using free OpenSubtitles v3 feeds out of the box), with optional support for OpenSubtitles.com, SubDL, and SubSource API keys for deeper coverage.

## Features

- **2- or 3-Language Subtitles (28 languages):** Combine any 2 or 3 languages in any top → middle → bottom order (`en+ar`, `fi+ar`, `en+es`, `fi+en+ar`, `ja+en`, `de+fr+en`, etc.) and serve up to 4 combinations side-by-side.
- **Anti-Flicker & Affine FPS Sync Engine:**
  - Automatically aligns secondary tracks to the primary track using an affine timestamp model (`t' = a·t + b`) to fix intro/cut offsets (±120s) and frame-rate drift (`25 fps` PAL ↔ `23.976 fps` Blu-Ray).
  - Reading-time dwell padding, mutual boundary snapping, and short transition sliver absorption prevent blinking or jumping lines.
  - Automatic RTL/LTR Unicode bidi isolation (`ar`, `fa`, `he`, `ur`) and codepage decoding (`UTF-8`, `Windows-1256`, `Windows-1252`, `Windows-1251`, `Windows-1250`, etc.).
- **Fully Customizable Pure-OLED Web UI (`/configure`):**
  - Choose 2- or 3-language combinations, quick presets, result count per combo, and automatic fallback combo when a primary language is missing.
  - Customize track colors (top, middle, bottom), LTR/RTL font sizes, styled HTML vs plain Unicode mode (independently for Stremio vs local libraries), affine sync, ad-banner stripping, compact single-speaker wrapping, snap window, minimum dwell time, and sliver absorption — with live preview.
  - One-click **Install in Stremio** button and stateless per-URL manifests (`/c/en+ar,fi+ar/manifest.json`, `/c/fi+en+ar/manifest.json`).
- **Optional Local Media Library Auto-Merger:**
  - Point `DUALSUB_LIBRARY_DIRS` at your movies/TV folders (Jellyfin, Plex, Emby, HolyArrs, Radarr/Sonarr/Bazarr) to automatically generate `.Dual ...und.srt` / `.Triple ...und.srt` files whenever new subtitles land.
  - Also includes a standalone Python CLI (`scripts/dualsub_merge.py`) for Bazarr post-processing or manual merges that reads the same `prefs.json`.
- **Safe Local-First Defaults:**
  - Binds to `127.0.0.1:8891` by default, restricts access to loopback / RFC1918 LAN / Tailscale IPs (unless `DUALSUB_ALLOW_REMOTE=1`), enforces strict `Host` + `Origin` CSRF checks on `POST` routes, skips symlinks, and uses zero external telemetry.

## Quick Start

### Option 1: Docker Compose

```bash
git clone https://github.com/Zyt99i/dualsub-stremio.git
cd dualsub-stremio
cp config.example .env
# Edit .env if you want to expose on your LAN IP or add optional API keys
docker compose up -d --build
```

Open **`http://127.0.0.1:8891/configure`** to pick your languages, tune colors/timing, and install the manifest into Stremio or Nuvio.

### Option 2: Run Natively with Cargo

Requires Rust 1.85+ (Edition 2024):

```bash
git clone https://github.com/Zyt99i/dualsub-stremio.git
cd dualsub-stremio
cp config.example .env
cargo run --release
```

## Installing in Stremio / Nuvio

1. Open **`http://<your-host>:8891/configure`**.
2. Pick your 2- or 3-language combinations (or click a preset) and optionally click **Save Defaults**.
3. Either:
   - Click **Install in Stremio** (uses the stateless `/c/<combos>/manifest.json` URL), or
   - Copy `http://<your-host>:8891/manifest.json` (tracks whatever you save as defaults in `/configure`) and paste it into Stremio → Addons → **+ Add Addon**.

> **Note for TVs / phones on your LAN:** Set `DUALSUB_BIND_ADDRS=127.0.0.1:8891,<YOUR_LAN_IP>:8891` (and `DUALSUB_PUBLIC_BASE=http://<YOUR_LAN_IP>:8891` if behind a proxy) so devices on your home network can fetch the merged `.srt` files.

## Installing in Kodi (Matrix / Nexus / Omega)

A ready-to-install Kodi subtitle addon (`service.subtitles.dualsub`) is included in [`kodi/service.subtitles.dualsub`](kodi/service.subtitles.dualsub) and attached as a `.zip` on each GitHub Release.

1. Download **`service.subtitles.dualsub-0.4.1.zip`** from the [Releases](https://github.com/Zyt99i/dualsub-stremio/releases) page (or zip the `kodi/service.subtitles.dualsub/` folder).
2. In Kodi: **Add-ons → Install from zip file** → select `service.subtitles.dualsub-0.4.1.zip`.
3. Open **Add-ons → My add-ons → Subtitles → DualSub (Self-Hosted) → Configure**:
   - Set **Server URL** to your DualSub server (e.g. `http://192.168.1.10:8891`).
   - Optionally set **Custom language combos** (e.g. `fi+ar,en+ar` or `fi+en+ar`), or leave blank to use your `/configure` defaults.
   - Leave **Colored HTML subtitle styling** enabled for crisp colored top/middle/bottom lines in Kodi (`?styled=1`).

## Custom Stateless URLs

You can install multiple customized instances directly via URL without changing server defaults:

- `http://<host>:8891/c/en+ar/manifest.json` — Dual English + Arabic
- `http://<host>:8891/c/fi+ar,en+ar/manifest.json` — Both Dual Finnish + Arabic and Dual English + Arabic
- `http://<host>:8891/c/fi+en+ar/manifest.json` — Triple Finnish + English + Arabic
- `http://<host>:8891/c/ja+en/manifest.json` — Dual Japanese + English

## Local Library Auto-Merge & CLI Script

### Built-in Watcher (Jellyfin / Plex / HolyArrs)
Set `DUALSUB_LIBRARY_DIRS=/path/to/movies,/path/to/tv` in `.env` (and mount those volumes in `docker-compose.yml` if using Docker). DualSub checks every 30 seconds (or immediately on `POST /api/webhook` or **Scan Library Now**) and writes merged `.srt` files next to each video using your saved language combos and styling.

### Standalone Python CLI (`scripts/dualsub_merge.py`)
Works standalone or as a Bazarr post-processing hook:

```bash
python3 scripts/dualsub_merge.py --langs fi+ar,en+ar,fi+en+ar "/path/to/Movie (2026).mkv"
```

## Supported Languages (28)

`ar`, `cs`, `da`, `de`, `el`, `en`, `es`, `fa`, `fi`, `fr`, `he`, `hi`, `hu`, `id`, `it`, `ja`, `ko`, `nl`, `no`, `pl`, `pt`, `ro`, `ru`, `sv`, `tr`, `uk`, `ur`, `zh`.

## License

[MIT](LICENSE)
