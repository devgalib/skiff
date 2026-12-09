<div align="center">

# Skiff

**Fast, flexible file and folder sharing between computers on the same Wi-Fi or LAN.**

No cloud, no accounts, no size limits. A native Rust app for **Windows 10/11** and **Linux**.

[![CI](https://github.com/devgalib/skiff/actions/workflows/ci.yml/badge.svg)](https://github.com/devgalib/skiff/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/devgalib/skiff?include_prereleases&sort=semver)](https://github.com/devgalib/skiff/releases)
[![License: GPL v3+](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)

<img src="docs/screenshots/transfers.png" alt="Skiff receiving a folder with 1,803 files" width="820">

</div>

## Features

- **Finds devices automatically** on the same network. On networks that block discovery, **connect by IP**.
- **Send anything:** single files, a hand-picked selection, whole folders (with sub-folders and empty folders), or a mix. Drag and drop works too.
- **Handles huge files:** data is streamed from disk in chunks, so a 100 GB file works the same as a 1 MB one.
- **Parallel connections:** each transfer is split across 1–32 TCP streams for maximum speed.
- **You choose the memory budget:** from 64 MB up to 75% of your RAM, shared by all transfers.
- **Several transfers at once:** keep sending while other transfers run. Pause, resume or cancel each one.
- **Keeps going in the background:** close the window mid-transfer and Skiff asks whether to keep running. It then finishes in the notification area (system tray), with live progress on its icon and taskbar button, and a notification when done. Opening Skiff again brings back the same window.
- **Ask first:** the receiver approves every transfer. Trusted devices can auto-accept.
- **Verified:** every chunk is checksummed. Lost chunks are resent automatically, and interrupted transfers clean up after themselves.
- **Light and private:** one small native binary, no web view, no telemetry, no internet connection.

## Download

Get the latest version from the [**Releases page**](https://github.com/devgalib/skiff/releases/latest).

| System | File |
|---|---|
| Windows 10/11 (most PCs) | `Skiff-<version>-windows-x64-setup.exe` |
| Windows 11 on ARM | `Skiff-<version>-windows-arm64-setup.exe` |
| Fedora, RHEL, openSUSE | `skiff-<version>-1.x86_64.rpm` (or `.aarch64.rpm`) |
| Ubuntu, Debian, Mint, Pop!_OS | `skiff_<version>_amd64.deb` (or `_arm64.deb`) |
| Any Linux | `Skiff-<version>-x86_64.AppImage` |
| No installer | `…-portable.zip` (Windows) or `…-linux-<arch>.tar.gz` |

### Install

**Windows:** run the setup file. It adds Start menu and desktop shortcuts and allows Skiff through Windows Firewall on private networks. Until the releases are code-signed, SmartScreen may say "Windows protected your PC". Click **More info → Run anyway**.

**Fedora:**

```bash
sudo dnf install ./skiff-*.rpm
```

**Ubuntu / Debian:**

```bash
sudo apt install ./skiff_*.deb
```

**AppImage:**

```bash
chmod +x Skiff-*.AppImage && ./Skiff-*.AppImage
```

Each release includes `SHA256SUMS.txt` and signed build provenance. See [SECURITY.md](SECURITY.md#verifying-downloads) for how to verify a download.

## Using Skiff

1. Open Skiff on both computers, connected to the same Wi-Fi. Each appears under **Nearby devices** on the other within a couple of seconds.
2. Select a device, then drop files or folders onto the window, or use **Add files** / **Add folder**.
3. Click **Send**. The other computer shows an accept dialog. Received files go to `Downloads/Skiff` by default.
4. Follow progress, speed and time left under **Transfers**. You can start more transfers at any time.

### Performance settings

<img src="docs/screenshots/settings.png" alt="Skiff settings" width="640">

| Setting | What it does | Guidance |
|---|---|---|
| Memory for transfers | Cap on buffers across all transfers (half for sending, half for receiving) | 512 MB is plenty for Wi-Fi. Raise it for 2.5/10 GbE or very fast SSDs |
| Parallel connections | TCP streams per transfer | 4–8 for Wi-Fi. More streams help on congested or high-latency links |
| Chunk size | Bytes per unit of work | 4–8 MB for big files. 1–2 MB on slow or unstable networks |

Presets: **Light** (128 MB, 2 streams), **Balanced** (512 MB, 4 streams), **Max speed** (2 GB, 8 streams, 8 MB chunks).

### Command line

`skiff-cli` is installed alongside the app, for servers, scripts and headless machines:

```bash
skiff-cli scan                                   # list devices on the network
skiff-cli receive --dir ~/Incoming               # wait for transfers, ask y/n
skiff-cli receive --yes --once                   # accept one transfer, then exit
skiff-cli send "Office-PC" ~/Videos/big.mkv      # send to a device by name
skiff-cli send 192.168.1.20 ./photos ./notes.txt --streams 8 --memory 1024
```

| Environment variable | Effect |
|---|---|
| `SKIFF_CONFIG` | Use a different `settings.json`, for example to run a second profile. The CLI also takes `--config`. |
| `SKIFF_LOG` | Log filter, such as `info` or `skiff_core=debug`. |

## Troubleshooting

**Devices don't see each other**

- Both must be on the same network. Guest and office networks often block devices from seeing each other; use **Connect by IP** with the address shown at the bottom-left of Skiff on the other device.
- **Windows:** set your Wi-Fi to **Private** (Settings → Network & internet → Wi-Fi → your network → Network profile type). With the portable zip, click **Allow** when Windows Firewall asks.
- **Fedora Workstation** allows the needed ports by default. On Fedora Server, KDE or a stricter firewall zone, run:

  ```bash
  sudo firewall-cmd --permanent --add-service=skiff && sudo firewall-cmd --reload
  ```

- **Other Linux firewalls:** allow UDP port 47800 (discovery) and TCP port 47801 (transfers).

**Linux: drag and drop or sharpness.** Drag and drop needs X11, so on Wayland desktops (Fedora, Ubuntu) Skiff runs through XWayland. If text looks soft with fractional scaling, start it with `SKIFF_WAYLAND=1 skiff` for native Wayland; then use **Add files** / **Add folder** instead of dropping.

**Linux: no Skiff icon in the top bar.** The notification-area icon uses the StatusNotifierItem standard (KDE, Xfce, Cinnamon, MATE, Budgie). Plain GNOME needs the *AppIndicator and KStatusNotifierItem Support* extension (preinstalled on Ubuntu; `gnome-shell-extension-appindicator` on Fedora). Without it Skiff minimizes instead of hiding when it keeps running, and opening Skiff again brings it back.

**Skiff closed unexpectedly:** it writes `crash.log` next to its settings: `~/.config/skiff/` on Linux, `%APPDATA%\Skiff\config\` on Windows. Please attach it to a [bug report](https://github.com/devgalib/skiff/issues/new/choose).

**Transfers are slow:** use 5 GHz Wi-Fi or Ethernet if you can. Try the **Max speed** preset, or more parallel connections.

## Build from source

You need [Rust](https://rustup.rs) 1.89 or newer. See [CONTRIBUTING.md](CONTRIBUTING.md#development-setup) for the system packages each OS needs.

```bash
cargo build --release          # binaries in target/release: skiff and skiff-cli
```

Packaging scripts:

- **Fedora:** `scripts/build-linux.sh --deps --rpm` installs the build dependencies, builds, and creates an RPM in `dist/`. Use `scripts/install-linux.sh` instead to install for your user only.
- **Any Linux:** `scripts/package-linux.sh` creates `.deb`, `.rpm`, AppImage and `.tar.gz` packages from a release build.
- **Windows:** `.\scripts\build-windows.ps1 -Installer` creates the portable zip and, with [Inno Setup 6](https://jrsoftware.org/isinfo.php), the installer.

How the code is organized and how a transfer works: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Security

Transfers are **not encrypted**. Skiff is designed for networks you trust, like your home or office LAN; don't use it on public Wi-Fi. Every transfer needs the receiver's approval (or an explicit "trust this device"), data connections must present a per-transfer random token, and incoming paths are sanitized so nothing can be written outside the download folder.

Found a vulnerability? Please report it privately; see [SECURITY.md](SECURITY.md).

## Contributing

Contributions are very welcome: bug reports, ideas, docs and code. Fork the repository, make your change on a branch and open a pull request. [CONTRIBUTING.md](CONTRIBUTING.md) explains the setup and the checks. Please follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## License

Copyright (C) 2026 devgalib and Skiff contributors.

Skiff is free software under the [GNU General Public License v3.0 or later](LICENSE), with the additional terms in [NOTICE](NOTICE):

- You may use, study, change and share Skiff. Copies and modified versions must stay under the same license and include their source code.
- You must keep the copyright notice and the "Based on Skiff by devgalib" attribution, and you may not present Skiff as your own work.
- The name **Skiff**, the logo and the app ID may not be used for modified versions. See [TRADEMARKS.md](TRADEMARKS.md).
