# Changelog

All notable changes to Skiff are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.2.0]

### Added

- **Transfers keep running in the background.** Closing the window while files are moving asks whether to keep Skiff running. Kept running, Skiff stays in the notification area (system tray) and finishes the transfers there.
- The notification-area icon shows live progress; its tooltip and menu show the file, percentage, size done, speed and time left. On Windows the taskbar button shows a progress bar too.
- Notifications when a transfer finishes or fails, or when someone wants to send you files. Clicking one opens Skiff.
- Opening Skiff again (Start menu, desktop icon, tray icon) brings back the running window with every transfer where it was, instead of starting a second copy.
- Settings → Receiving → **Keep running when the window is closed**, to stay ready to receive in the background.

## [0.1.1]

### Fixed

- Linux: clicking **Add files**, **Add folder**, the send area or **Change** for the download folder closed the app. The file chooser now opens through the desktop portal as intended.
- Linux: dropping files or folders onto the window did nothing on Wayland desktops such as Fedora. Skiff now runs through XWayland there so drag and drop works; set `SKIFF_WAYLAND=1` to use native Wayland instead (without drag and drop).

### Changed

- An unexpected error in a background task no longer closes the whole app, and a crash now leaves a `crash.log` next to the settings file.

## [0.1.0]

First public release.

### Added

- Automatic discovery of devices on the same network, plus "Connect by IP".
- Send single files, a selection, whole folders (including empty sub-folders), or any mix.
- Parallel connections (1–32 per transfer) and a global memory budget you choose.
- Several transfers at once, each with pause, resume and cancel.
- Receiver approval for every transfer, with optional auto-accept for trusted devices.
- xxHash3 checksum on every chunk and automatic resend of missing chunks.
- Clean-up of partial files when a transfer is cancelled or interrupted.
- Desktop app for Windows 10/11 and Linux, plus the `skiff-cli` command-line tool.
- Packages: Windows installer and portable zip (x64, ARM64); Linux `.deb`, `.rpm`, AppImage and `.tar.gz` (x86_64, aarch64).

[Unreleased]: https://github.com/devgalib/skiff/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/devgalib/skiff/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/devgalib/skiff/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/devgalib/skiff/releases/tag/v0.1.0
