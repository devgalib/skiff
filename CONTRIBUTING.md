# Contributing to Skiff

Thanks for helping! Everyone is welcome to report bugs, suggest features, improve the docs and send code. You don't need permission to start.

## Ways to help

- **Report a bug** with the [bug report form](https://github.com/devgalib/skiff/issues/new/choose). Include your OS and Skiff version.
- **Suggest a feature** with the feature request form, or start a thread in [Discussions](https://github.com/devgalib/skiff/discussions).
- **Fix something.** Issues labelled [`good first issue`](https://github.com/devgalib/skiff/labels/good%20first%20issue) and [`help wanted`](https://github.com/devgalib/skiff/labels/help%20wanted) are good starting points. Comment on the issue so others know you're on it.
- **Test on your hardware.** Reports from different Wi-Fi setups, distributions and Windows versions are very useful.

Security problems go through [SECURITY.md](SECURITY.md), not public issues.

## How changes get in

Nobody pushes directly to `main` except the maintainer. Everyone else works through pull requests:

1. **Fork** the repository on GitHub and clone your fork.
2. **Create a branch:** `git switch -c fix-transfer-resume`.
3. **Make your change**, with tests where it makes sense.
4. **Run the checks** below.
5. **Push** to your fork and **open a pull request** against `main`. Fill in the template.
6. CI runs automatically. The maintainer reviews, may ask for changes, and merges it.

Keep pull requests focused: one fix or feature per PR is much easier to review. For a big change, open an issue first to agree on the approach.

## Development setup

You need [Rust](https://rustup.rs) (stable, 1.89 or newer).

**Windows:** install the MSVC toolchain (the rustup default) and [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the "Desktop development with C++" workload.

**Fedora:**

```bash
sudo dnf install gcc pkgconf-pkg-config libxkbcommon-devel wayland-devel libX11-devel \
  libXcursor-devel libXrandr-devel libXi-devel mesa-libGL-devel mesa-libEGL-devel
```

**Ubuntu / Debian:**

```bash
sudo apt install build-essential pkg-config libxkbcommon-dev libwayland-dev libx11-dev \
  libxcursor-dev libxrandr-dev libxi-dev libgl1-mesa-dev libegl1-mesa-dev
```

Then:

```bash
cargo run -p skiff                 # the desktop app
cargo run -p skiff-cli -- --help   # the command-line tool
```

To test a transfer on one machine, use the CLI as the second device, with its own settings file and port:

```bash
cargo run -p skiff-cli -- --config /tmp/skiff-b.json --port 47901 receive --dir /tmp/incoming
cargo run -p skiff-cli -- --config /tmp/skiff-a.json send 127.0.0.1:47901 ./some-folder
```

## Checks before you push

CI runs these on Linux, Windows and Fedora, and a pull request must pass them:

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Code style

- Formatting is `rustfmt` with the settings in `rustfmt.toml` (120 columns).
- Every source file starts with the SPDX header:
  ```rust
  // SPDX-License-Identifier: GPL-3.0-or-later
  // Copyright (C) 2026 devgalib and Skiff contributors
  ```
- Keep the engine (`skiff-core`) free of UI code. The GUI and CLI only use its public API.
- Prefer clear names and short functions over comments. Comment the *why*, not the *what*.
- Commit messages: a short summary line in the imperative ("Fix resume after reconnect"), then details if needed.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for how the code is organized and how a transfer works.

## Keep your email private

Git records an email address in every commit. To avoid publishing your personal address, use the private no-reply address GitHub gives you (shown at <https://github.com/settings/emails>):

```bash
git config user.email "<id>+<username>@users.noreply.github.com"
```

and turn on **Keep my email addresses private** and **Block command line pushes that expose my email** on that settings page.

## License of contributions

Skiff is licensed under the [GNU GPL v3.0 or later](LICENSE) with the additional terms in [NOTICE](NOTICE). By sending a pull request you agree that your contribution is licensed under the same terms (inbound = outbound), and that you have the right to submit it. You keep the copyright on your contribution, and you're credited in the git history.

## Code of conduct

Please be kind and respectful. All participation is covered by the [Code of Conduct](CODE_OF_CONDUCT.md).
