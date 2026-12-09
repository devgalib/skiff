#!/usr/bin/env bash
# Build Skiff on Fedora (or any Linux).
#   scripts/build-linux.sh           release build into target/release
#   scripts/build-linux.sh --deps    also install build dependencies with dnf (asks for sudo)
#   scripts/build-linux.sh --rpm     also build an installable .rpm into dist/
set -euo pipefail
cd "$(dirname "$0")/.."

want_deps=0; want_rpm=0
for a in "$@"; do
  case "$a" in
    --deps) want_deps=1 ;;
    --rpm) want_rpm=1 ;;
    *) echo "unknown option: $a" >&2; exit 2 ;;
  esac
done

if [[ $want_deps == 1 ]]; then
  # Compiler, the libraries winit/glow link against, and rpmbuild.
  sudo dnf install -y gcc pkgconf-pkg-config rust cargo \
    libxkbcommon-devel wayland-devel libX11-devel libXcursor-devel libXrandr-devel libXi-devel \
    mesa-libGL-devel mesa-libEGL-devel fontconfig-devel rpm-build
fi

if ! command -v cargo >/dev/null; then
  echo "cargo not found. Run with --deps, or install Rust from https://rustup.rs" >&2
  exit 1
fi

cargo build --release
echo "Built: target/release/skiff and target/release/skiff-cli"

if [[ $want_rpm == 1 ]]; then
  ver=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
  top="$PWD/target/rpmbuild"
  rm -rf "$top"
  mkdir -p "$top"/{BUILD,RPMS,SOURCES,SPECS,SRPMS} dist
  rpmbuild -bb --define "_topdir $top" --define "repo $PWD" --define "ver $ver" packaging/linux/skiff.spec
  find "$top/RPMS" -name '*.rpm' -exec cp {} dist/ \;
  echo
  echo "Package ready in dist/. Install it with:"
  echo "  sudo dnf install ./dist/$(ls dist | grep '\.rpm$' | tail -n1)"
fi
