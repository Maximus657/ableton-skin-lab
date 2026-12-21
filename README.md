<div align="center">

<br>

<img src="docs/icon.png" width="108" height="108" alt="Ableton Skin Lab icon">

# Ableton Skin Lab

**Custom artwork & cover-matched colour themes for Ableton Live.**<br>
*Per-panel backgrounds, live Bayer-dithered studio UI, community Workshop, and built-in local AI API / MCP.*

<br>

[![Download AbletonSkinLab.exe](https://img.shields.io/badge/%E2%AC%87%20Download%20AbletonSkinLab.exe-f4f3ef?style=for-the-badge&logoColor=09090c)](https://github.com/Maximus657/ableton-skin-lab/releases/latest/download/AbletonSkinLab.exe)

<br>

[![Release](https://img.shields.io/github/v/release/Maximus657/ableton-skin-lab?style=flat-square&label=release&labelColor=0b0b0f&color=b47cff)](https://github.com/Maximus657/ableton-skin-lab/releases/latest)
![Windows](https://img.shields.io/badge/Windows-10%20%C2%B7%2011-0b0b0f?style=flat-square&labelColor=0b0b0f&color=242430)
![Ableton Live](https://img.shields.io/badge/Ableton%20Live-12%20%C2%B7%2013-0b0b0f?style=flat-square&labelColor=0b0b0f&color=242430)
![AI API + MCP](https://img.shields.io/badge/Local%20AI%20API-REST%20%2B%20MCP-b8ff59?style=flat-square&labelColor=0b0b0f)
[![MIT](https://img.shields.io/badge/license-MIT-0b0b0f?style=flat-square&labelColor=0b0b0f&color=242430)](LICENSE)

<br>

**English** · [Русский](README.ru.md) · [Website](https://maximus657.github.io/ableton-skin-lab/)

<br>

</div>

<p align="center">
  <img src="docs/screenshots/v144-editor-en.jpg" alt="Ableton Skin Lab v1.4.4 Editor">
</p>

<p align="center">
  <sub><code>v1.4.4</code> — your active skin on top, a searchable “My skins / Workshop” shelf underneath.</sub>
</p>

---

### `01` — Live Editor & Artwork Overlays

Drop pictures straight onto Ableton Live's **Browser**, **Arrangement**, **Tracks & Mixer**, **Devices**, **Help panel**, or the **Whole window**. Live stays 100% interactive — artwork renders only where Live draws empty panel backgrounds, keeping clips, grids, automation, knobs, and text razor-sharp on top.

- **Per-panel placement** — fill a panel, fit whole with blurred edges, or place stickers anywhere with mouse drag, corner handles, wheel zoom, blur, brightness, opacity, rotate & mirror.
- **Line art & dark art** — *Lines only, no paper* lifts ink drawings off white paper; *Melt the black background* melts dark artwork straight into Live's panels.
- **Cover-matched colour themes** — extracts a cohesive interface palette (`Buttons`, `Clips`, `Hue`, `Tint`, `Darkness`, `Saturation`) directly from your covers, with a dark text rim so labels stay legible over bright art.
- **Dynamic Prism Void UI** — the editor itself wears your artwork: a smooth, cover-reactive **Bayer 4×4 pixel-dithered liquid-light wave** flows behind the preview and frosted inspector, with zero-lag window resizing and near-zero background CPU.

| | |
|:-:|:-:|
| ![Purple manga skin in Ableton Live](docs/screenshots/purple.webp) | ![Pink anime skin in Ableton Live](docs/screenshots/pink.webp) |

<p align="center">
  <sub>Real Ableton Live sessions styled with Ableton Skin Lab — clips, meters, text, and controls stay completely untouched.</sub>
</p>

---

### `02` — Built-in Community Workshop

Browse, preview, and install community skins in one click — or publish your own preset directly from the editor.

<p align="center">
  <img src="docs/screenshots/v143-workshop-en.jpg" alt="Ableton Skin Lab Community Workshop">
</p>

- **Uncropped full-window previews** — every card shows the entire Ableton layout (Browser through Mixer) with likes and install counters; open one for its description and tags.
- **Easy to narrow down** — sort by newest, most installed, or most liked, filter by colour and tag, and jump to your saved, installed, or published skins.
- **Verified `.skinlab` packages** — SHA-256 verified downloads, portable local export/import, and author owner-tokens so you can edit or delete your published skins anytime.

---

### `03` — Local AI API & Built-in MCP Server

Let your AI agent (**Claude Code**, **Cursor**, **Codex**, **Antigravity**, or custom scripts) design, refine, visually inspect, and even publish Ableton Live skins directly — no UI clicking required.

<p align="center">
  <img src="docs/screenshots/v14-ai-en.jpg" alt="Ableton Skin Lab Local AI API and MCP Server">
</p>

- **Local-only & secure by default** — off until enabled, strictly bound to `127.0.0.1:47831`, protected with a CSPRNG `asl_...` Bearer token + constant-time verification + DNS-rebinding & Origin guards.
- **REST + Streamable HTTP MCP (`/mcp`)** — 16 tools covering panel geometry (`/v1/info`), skins, picture layers (`path` / `url` / `base64`), colour tuning, live rendered PNG inspection (`/v1/preview.png`), `.skinlab` export/import, and full Workshop browse/share/install/edit/delete.
- **1-click setup** — copy a ready-to-paste AI prompt or MCP JSON block straight from **Access for AI agents (AI API)** in the settings. Applying `.ask` themes to Live always stays under your confirmation.

---

### `04` — Silent Auto-Updates & Lightweight Tray Engine

- **Automatic updates (on by default)** — both the background tray engine and the editor check GitHub Releases every 4 hours, verify file size + PE header + **SHA-256**, atomically swap `AbletonSkinLab.exe`, and cleanly restart without flashing Live's Settings window. Turn it off anytime in the settings (the gear) or the tray menu.
- **Ultra-low idle overhead** — pauses Windows Graphics Capture and UI Automation polling automatically whenever Ableton Live is minimized, covered, or toggled off.
- **Full Screen (`F11`) & multi-language Live** — works cleanly across English and localized Ableton Live installations.

---

### `05` — Getting Started

1. Download [**AbletonSkinLab.exe**](https://github.com/Maximus657/ableton-skin-lab/releases/latest/download/AbletonSkinLab.exe) — single portable executable, no installer needed.
2. If Windows SmartScreen asks *(unsigned indie binary)*, click **More info → Run anyway**.
3. Launch Ableton Live, drop your images into Ableton Skin Lab, tune placement & colours, and press **Apply to Live**.

> Pictures appear in Ableton Live immediately. New interface colours wait for **Apply to Live** (Live briefly opens Settings to switch its theme). Close the editor anytime — the tray engine keeps your skin active and starts with Windows if **Start with Windows** is on in the settings.

---

### `06` — Under the Hood, CLI & Build

Ableton Skin Lab never injects DLLs into Ableton Live and never modifies Live's binaries:

| Layer | How it works |
|---|---|
| **Colours** | Writes your palette into two Live themes (`Skin Lab A.ask` / `Skin Lab B.ask`) in Live's `Resources\Themes` folder and selects them via Windows UI Automation. |
| **Pictures** | Floats a click-through DirectComposition / D3D11 overlay above Live, captures Live via Windows Graphics Capture, and keys artwork strictly into empty panel backgrounds on the GPU. |
| **Panels** | Tracks Live's Browser, Arrangement, Tracks, Devices, and Help panel rects via UI Automation so pictures stay anchored when resizing panels. |

<details>
<summary><b>Command line flags</b></summary>

| Command | Action |
|---|---|
| `AbletonSkinLab.exe` | Launch the editor (and start the background engine if not running) |
| `AbletonSkinLab.exe --background` | Background tray engine only (renders artwork over Live) |
| `AbletonSkinLab.exe --update` | Check GitHub Releases and install the newest version if available |
| `AbletonSkinLab.exe --new-skin "Name" cover.png` | Create a skin from a picture and switch to it |

</details>

<details>
<summary><b>Building from source</b></summary>

Requires [Rust](https://rustup.rs) (stable, MSVC toolchain) and the Windows 10/11 SDK.

```bash
cd app
cargo test
cargo build --release
```

Output binary: `app/target/release/AbletonSkinLab.exe`.

</details>

<details>
<summary><b>Good to know & uninstall</b></summary>

- Tested on Windows 11 with Ableton Live 12 & 13 Beta. On older Windows 10 builds, Windows Graphics Capture may show a thin yellow border around Live while the overlay is active.
- Config, copied artwork, Workshop cache, and logs live in `%APPDATA%\SkinLab`.
- Screen recordings of the full monitor show your skin; single-window captures of Live do not.
- **Uninstall:** switch **Skin in Live** off (restores Live's original theme), turn **Start with Windows** off in the settings, click **Exit** in the tray menu, then delete `AbletonSkinLab.exe` and `%APPDATA%\SkinLab`.

</details>

---

<div align="center">

Made by musician **blueberry** · [YouTube @blueberry.4677](https://www.youtube.com/@blueberry.4677) · [MIT License](LICENSE)

<sub>Artwork shown in screenshots belongs to its respective artists and is not bundled with the app.<br>Not affiliated with or endorsed by Ableton AG. Ableton and Live are trademarks of Ableton AG.</sub>

</div>
