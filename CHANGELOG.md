# Changelog

All notable changes to Skiff are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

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

[Unreleased]: https://github.com/devgalib/skiff/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/devgalib/skiff/releases/tag/v0.1.0
