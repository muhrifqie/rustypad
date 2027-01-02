<div align="center">

<img src="docs/gambar/logo.svg" width="88" alt="">

# RustyPad

A light text editor for Windows that replaces Notepad. Written in Rust and drawn by the GPU.

[![Rilis](https://img.shields.io/github/v/release/muhrifqie/rustypad?label=release&color=0067c0)](https://github.com/muhrifqie/rustypad/releases/latest)
[![MIT](https://img.shields.io/badge/license-MIT-0067c0)](LICENSE)
![Windows 10/11](https://img.shields.io/badge/Windows-10%20%7C%2011-0067c0)

**[Download the installer](https://github.com/muhrifqie/rustypad/releases/latest)** · [Highlights](#highlights) · [Shortcuts](#shortcuts) · [Bahasa Indonesia](README.md)

![RustyPad demo: Markdown preview, covered passwords, table mode, search and light mode](docs/gambar/demo.gif)

</div>

The interface is in Indonesian.

## Install

1. Download `RustyPad-Setup-<version>.exe` from the [latest release](https://github.com/muhrifqie/rustypad/releases/latest).
2. Open it. It needs no administrator rights and downloads nothing else.

The installer is not code-signed, so Windows SmartScreen may warn about it. Choose **More info**, then **Run anyway**, or [build it yourself](#build).

Since 0.4.0, new versions are announced in the status bar and installed with one click. For this the app asks GitHub at start and every 12 hours; it can be turned off in Pengaturan > Bantuan.

## Highlights

- **Notes survive.** Unsaved tabs are still there after closing the app or restarting the PC. There is version history too.
- **End-to-end encrypted sync.** Sign up with an email and password to have the same notes, snippets and settings on every PC. The server only holds encrypted text.
- **Table mode.** Text separated by `|`, tab, `;`, `,` or `:` shows as a table with copyable columns.
- **Sums in the text.** Write `coffee 2 x 15.000` and press F9 to get `= 30.000` behind it. Numbers are Indonesian: dots for thousands, a comma for decimals.
- **Checklists, printing and random passwords.**
- **Email codes.** Ctrl+Alt+O makes up to 10 throwaway addresses at once through [WaroengMail](https://waroengmail.com) and watches them together for 15 minutes; each code shows up next to its address. Right-click an address in a text to check its codes. A verification link in the mail gets its own button, and the full mail opens in the browser. Anyone who knows an address can read its inbox, so don't use them for accounts that matter.
- **AI commands.** Select text, press Ctrl+I and say what you want: "sort by price", "make it a table". The result is shown before it replaces anything. Works with GLM (your own key) or with Claude and Codex if installed. Recognised passwords are swapped for markers before sending. You can also ask questions about the text, or use local tools: the AI only picks the steps and the text never leaves the PC. See the [guide](docs/ai.md) (in Indonesian).
- **Local API.** Scripts on the same PC can read and change tabs, take the next account from a list, or run the text tools over HTTP. Off by default and protected by a token. See the [guide](docs/api.md) (in Indonesian).
- **Covered passwords.** Ctrl+Alt+X hides passwords on screen, for example while sharing it. They can still be copied.
- **Live Markdown preview** beside the text.
- **Folder panel**: pin, rename, duplicate, create, search and sort files, or send them to the Recycle Bin. Open tabs, unsaved text and version history follow a renamed file, and a taken name is never overwritten.
- **Find, replace and filter** with regex, in one file or a whole folder.
- Multiple cursors, column selection, split view, comparing two tabs, syntax colours for 18 languages, and Mica, acrylic or glass backgrounds.

| | |
|---|---|
| ![Table mode](docs/gambar/tabel.png) | ![Covered passwords](docs/gambar/sensor.png) |
| ![Markdown preview](docs/gambar/utama.png) | ![Sync](docs/gambar/sinkron.png) |
| ![Search](docs/gambar/cari.png) | ![Light mode](docs/gambar/terang.png) |

## Shortcuts

Press F1 in the app for a visual guide.

<details>
<summary>List of shortcuts</summary>

| Keys | Action |
|---|---|
| Ctrl+N / Ctrl+T | New tab |
| Ctrl+O | Open (or drag a file onto the window) |
| Ctrl+S / Ctrl+Shift+S | Save / Save as |
| Ctrl+Alt+U | Account and sync |
| Ctrl+P | Jump to a tab or file |
| Ctrl+B | Folder panel |
| F2 over a file in the panel | Rename the file |
| Ctrl+W | Close tab |
| Ctrl+Tab / Ctrl+Shift+Tab | Switch tabs |
| Ctrl+Shift+W | Reopen closed tab |
| Ctrl+Alt+P | Pin or unpin tab |
| Ctrl+F / Ctrl+H | Find / Replace |
| F3 / Shift+F3 | Next / previous match |
| Alt+Z | Word wrap |
| F9 | Calculate |
| Ctrl+Enter | Tick a list item |
| Ctrl+Alt+G | Random password |
| Ctrl+Alt+K | Print |
| Ctrl+Shift+V / Ctrl+Alt+V | Clipboard history / Snippets |
| F5 | Insert date and time |
| Ctrl+Shift+M / Ctrl+Alt+M | Markdown preview / Minimap |
| Ctrl+Alt+X / Ctrl+Alt+L | Cover passwords / Lock tab |
| F11 / Ctrl+Alt+T | Focus mode / Always on top |
| Ctrl+I | AI command |
| Ctrl+Alt+O | Email codes |
| Ctrl+Alt+I | Text statistics |
| Ctrl++ / Ctrl+- / Ctrl+0 | Text size |
| Ctrl+Shift+P | All commands |
| Ctrl+Shift+T | Table mode |
| Ctrl+Alt+F | Filter lines |
| Ctrl+Shift+F | Find in folder |
| Ctrl+\ | Split view |
| Alt+Shift+arrows | Column selection |
| Ctrl+1 / 2 / 3 | Mark as used / dead / active |
| Ctrl+Alt+B | Share as a link |
| F1 | Shortcut guide |

</details>

## Account and sync

The account is optional. Without one, everything else works and notes stay on the PC.

- Synced: tabs that are not files yet, snippets and settings. Files on disk are not synced.
- The key is made from the password on the PC (PBKDF2-SHA256, 600,000 rounds) and content is encrypted with AES-256-GCM. The server stores the email, device names and ciphertext.
- A recovery code is shown once at sign-up. **If both the password and the code are lost, nobody can open the notes on the server.**
- Limits: 1 MB per note, 500 items and 30 MB per account. The service is free and comes without an uptime promise.

The server is in [`share/`](share).

## Build

You need Windows, stable [Rust](https://rustup.rs) and Visual Studio Build Tools (C++).

```powershell
cargo run -p rustypad
cargo test --workspace
powershell -ExecutionPolicy Bypass -File tools/release.ps1
```

The last command builds the installer in `target/dist`.

## Credits and license

[MIT](LICENSE). RustyPad started from [inalterm](https://github.com/gelenmedya/inalterm) by Özer Güzel (gelenmedya) and takes its look from [RustyFiles](https://github.com/gelenmedya/rustyfiles). Fonts and other libraries are listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). To report a vulnerability, see [SECURITY.md](SECURITY.md).
