#!/usr/bin/env bash
# Install a built Skiff for the current user only (no root, no RPM):
# binaries to ~/.local/bin, launcher + icon to ~/.local/share.
#   scripts/install-linux.sh              install
#   scripts/install-linux.sh --firewall   also open the ports in firewalld (asks for sudo)
#   scripts/install-linux.sh --uninstall  remove it again
set -euo pipefail
cd "$(dirname "$0")/.."

bin="$HOME/.local/bin"
apps="$HOME/.local/share/applications"
icons="$HOME/.local/share/icons/hicolor/scalable/apps"
id="io.github.devgalib.Skiff"

if [[ "${1:-}" == "--uninstall" ]]; then
  rm -f "$bin/skiff" "$bin/skiff-cli" "$apps/$id.desktop" "$icons/$id.svg"
  echo "Skiff removed (settings in ~/.config/skiff were kept)."
  exit 0
fi

if [[ ! -x target/release/skiff ]]; then
  echo "Build first: scripts/build-linux.sh" >&2
  exit 1
fi

install -Dm755 target/release/skiff "$bin/skiff"
install -Dm755 target/release/skiff-cli "$bin/skiff-cli"
install -Dm644 "packaging/linux/$id.svg" "$icons/$id.svg"
sed "s|^Exec=skiff|Exec=$bin/skiff|" "packaging/linux/$id.desktop" > "$apps/$id.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$apps" >/dev/null 2>&1 || true
echo "Installed. Launch \"Skiff\" from your app menu, or run: $bin/skiff"

if [[ "${1:-}" == "--firewall" ]]; then
  if command -v firewall-cmd >/dev/null; then
    sudo cp packaging/linux/firewalld/skiff.xml /etc/firewalld/services/skiff.xml
    sudo firewall-cmd --reload
    sudo firewall-cmd --permanent --add-service=skiff
    sudo firewall-cmd --reload
    echo "Firewall: opened UDP 47800 and TCP 47801 (service 'skiff')."
  else
    echo "firewalld not found; nothing to do."
  fi
fi
