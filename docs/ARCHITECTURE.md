# Architecture

Skiff is a Cargo workspace with three crates: an engine library and two front-ends that use it.

```
skiff/
├─ Cargo.toml                  workspace, shared dependency versions, release profile (LTO, stripped)
├─ crates/
│  ├─ skiff-core/              engine library (no UI)
│  │  └─ src/
│  │     ├─ engine.rs          runtime, TCP listener, public API used by the UIs
│  │     ├─ discovery.rs       UDP beacons, peer list, manual peers
│  │     ├─ protocol.rs        wire format: JSON control frames, 24-byte chunk headers
│  │     ├─ manifest.rs        folder walking, path sanitizing
│  │     ├─ budget.rs          global memory budget (semaphore over 64 KiB units)
│  │     ├─ config.rs          settings (JSON in the user config dir)
│  │     ├─ fsio.rs            positioned read/write for Windows and Linux
│  │     ├─ fmt.rs             human-readable sizes, speeds, durations
│  │     └─ transfer/
│  │        ├─ mod.rs          transfer state shown in the UI (progress, speed, ETA)
│  │        ├─ sender.rs       work queue → disk readers → N stream workers, repair rounds
│  │        └─ receiver.rs     accept flow, chunk verify + positioned writes, finalize, clean-up
│  ├─ skiff-app/               desktop GUI, binary `skiff` (egui/eframe)
│  │  ├─ build.rs              embeds the icon and version info into skiff.exe
│  │  └─ src/
│  │     ├─ app.rs             shell: sidebar, dialogs, toasts, drag and drop
│  │     ├─ theme.rs, widgets.rs   custom look (cards, gradient progress, toggles…)
│  │     ├─ icon.rs            procedurally drawn app icon
│  │     └─ views/             devices.rs, transfers.rs, settings.rs, incoming.rs
│  └─ skiff-cli/               terminal sender/receiver, binary `skiff-cli`
├─ packaging/
│  ├─ linux/                   .desktop, icon, AppStream metainfo, RPM spec, firewalld service
│  └─ windows/skiff.iss        Inno Setup installer (adds firewall rules)
├─ scripts/                    build-linux.sh, package-linux.sh, install-linux.sh, build-windows.ps1
├─ docs/                       this file, RELEASING.md, screenshots
└─ .github/                    CI and release workflows, issue and PR templates
```

## A transfer, step by step

```
 Sender                                             Receiver
 ──────                                             ────────
 UDP 47800  ◄──────── beacons / probe / reply ─────►  UDP 47800
 TCP control ── Offer(manifest, streams, chunk) ──►  accept dialog
             ◄─────────── Accept(token) ──────────
 TCP data ×N ═ [hdr 24B][chunk] [hdr][chunk] … ══►  verify xxh3 → pwrite to .skiffpart
             ── SenderDone ───────────────────────►  all present?
             ◄─ Missing[...] (resend) / Complete ─   rename .skiffpart → final name
```

- **Discovery:** every device broadcasts a small beacon on UDP 47800 every 2 seconds, to 255.255.255.255 and to each interface's directed broadcast address. A peer disappears after 8 seconds of silence. "Connect by IP" adds a peer manually for networks that block broadcast.
- **Control connection:** one TCP connection (port 47801) carries length-prefixed JSON messages: the offer with the full manifest, accept/decline, pause/resume, cancel and the repair protocol.
- **Data connections:** N extra TCP connections, each opened with the per-transfer random token. Each chunk is sent as a 24-byte header (file index, length, offset, xxh3 hash) followed by the payload.
- **Sender pipeline:** a work queue hands out `(file, offset, len)` chunks. Reader tasks read them with positioned IO, each holding memory-budget permits. A bounded channel feeds N stream workers, one TCP connection each. A worker whose connection breaks reconnects and retries its chunk, up to 4 attempts with backoff.
- **Receiver:** each data connection reads a chunk header, takes a budget permit, reads and verifies the payload, and hands it to a blocking write task. Writes overlap with network reads, and the budget gives back-pressure when the disk is slower than the network.
- **Repair:** after `SenderDone`, the receiver lists any missing chunks. The sender resends just those, for up to 4 rounds.
- **Clean-up:** if a transfer fails or is cancelled, the receiver waits for in-flight writes, then deletes partial `.skiffpart` files and folders it left empty. Completed files are kept.
- **Memory budget:** a semaphore over 64 KiB units, split half for sending and half for receiving so one direction can't starve the other. Changing the setting resizes it live.

## Settings

Settings are a JSON file in the user's config folder:

- Windows: `%APPDATA%\Skiff\config\settings.json`
- Linux: `~/.config/skiff/settings.json`

`SKIFF_CONFIG=/path/to/settings.json` points the app at a different file. The CLI takes `--config`.
