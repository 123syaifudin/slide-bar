<div align="center">

<img src="Aset%20Gambar/Glossy%20Blue%20UI%20App%20Icon.png" width="120" alt="DeckCraft logo" />

# DeckCraft

**One tidy bar on your Windows screen with your everyday tools.**

[Bahasa Indonesia](README.md) · **English**

### [⬇️ Download for Windows 10 / 11](https://github.com/123syaifudin/slide-bar/releases/latest)

<sub>Free · no ads · no tracking</sub>

<img src="Aset%20Gambar/Tampilan%20Utama.png" alt="DeckCraft" width="100%" />

</div>

> DeckCraft is the new name of **Slide Bar**. The repository keeps the name `slide-bar` so existing users still receive updates.

## What it does

| | |
|---|---|
| **Bar & Dock** | Clock, calendar, pinned apps, folders and files, plus an optional Mac-style Dock with window previews |
| **LiteCap** | Snip the screen, copy text out of any image or video, record the screen with sound |
| **AI assistant** | Summarise, fix, translate, or ask, with a model on your PC (Ollama, LM Studio) or your own API key |
| **Automation** | Tidy Downloads, open a workspace at a set time, save battery, and more |
| **PDF & images** | Merge, split, compress, sign, and convert PDFs; resize and convert images; bulk rename |
| **Network sharing** | Chat and send files between PCs on the same network, encrypted, with no server |
| **Phone link** | Scan a QR code to move photos and files between phone and PC, no app needed; control music, volume, and slides |
| **TeCloud** | Use your own Telegram group as a photo and file gallery |
| **To-do, focus, clipboard, calculator** | Reminders from plain text such as "call Tom tomorrow at 9" |
| **PC cleanup** | Temporary files, old downloads, duplicates, startup apps, heavy apps |
| **Shop** | Free signed tools that run in a sandbox |

Change the language in **Settings → Bahasa / Language**. New installs follow the Windows language. Shop tools follow it too, except two games that teach English to Indonesian speakers.

## Privacy

- PDFs, images, and phone transfers are processed on your PC and are never uploaded.
- Telegram and Google sync are optional and use your own bot or account.
- Shop tools can only reach internet addresses they declare, and only after you allow it.
- Updates are checked against an Ed25519 signature before they install.

## Build from source

```bash
# Needs Rust (stable). Node is not required.
git clone https://github.com/123syaifudin/slide-bar.git
cd slide-bar/PC/src-tauri
cargo run
cargo test
```

To preview the interface in a browser with sample data, run `python -m http.server 8765` in the project root and open `http://localhost:8765/PC/src/index.html`.

**Add a language:** copy `PC/src/lang/en.js`, translate the right-hand side, and register it in `SB.LANGS` in `PC/src/common.js`.

## Feedback

[Open an issue](https://github.com/123syaifudin/slide-bar/issues/new) with your version number. Settings → About → **Copy report** collects what is needed, without your content.

<div align="center"><sub>© 2026 <a href="https://www.misterx.web.id">XYZ Institut</a></sub></div>
