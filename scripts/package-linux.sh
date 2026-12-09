#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Package already-built Linux binaries into release artifacts in dist/:
#
#   skiff-<ver>-linux-<arch>.tar.gz    portable archive
#   skiff_<ver>_<amd64|arm64>.deb      Debian, Ubuntu, Mint, Pop!_OS, ...
#   skiff-<ver>-1.<arch>.rpm           Fedora, RHEL, openSUSE, ...
#   Skiff-<ver>-<arch>.AppImage        any distro, no install
#
# Usage: scripts/package-linux.sh [--bin-dir DIR] [--formats tar,deb,rpm,appimage]
#   --bin-dir   folder holding the skiff and skiff-cli binaries (default: target/release)
#   --formats   comma-separated subset to build (default: all four)
# Needs: dpkg-deb (deb), rpmbuild (rpm), appimagetool and rsvg-convert (appimage;
# set APPIMAGETOOL=/path if appimagetool is not on PATH).
# Packages are built for the architecture of the machine running this script.
set -euo pipefail
cd "$(dirname "$0")/.."

bin_dir=target/release
formats=tar,deb,rpm,appimage
while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin-dir) bin_dir=$2; shift 2 ;;
    --formats) formats=$2; shift 2 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done
bin_dir=$(realpath "$bin_dir")
for b in skiff skiff-cli; do
  [[ -x "$bin_dir/$b" ]] || { echo "missing $bin_dir/$b (build with: cargo build --release)" >&2; exit 1; }
done

ver=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
arch=$(uname -m)
case "$arch" in
  x86_64) debarch=amd64 ;;
  aarch64) debarch=arm64 ;;
  *) echo "unsupported architecture: $arch" >&2; exit 1 ;;
esac
id=io.github.devgalib.Skiff
repo_url=https://github.com/devgalib/skiff
summary="Fast, flexible file and folder sharing over your local Wi-Fi network"
has() { [[ ",$formats," == *",$1,"* ]]; }

mkdir -p dist
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Installs the app into a /usr-style tree under $1.
stage_usr() {
  local r=$1
  install -Dm755 "$bin_dir/skiff" "$r/usr/bin/skiff"
  install -Dm755 "$bin_dir/skiff-cli" "$r/usr/bin/skiff-cli"
  install -Dm644 "packaging/linux/$id.desktop" "$r/usr/share/applications/$id.desktop"
  install -Dm644 "packaging/linux/$id.svg" "$r/usr/share/icons/hicolor/scalable/apps/$id.svg"
  install -Dm644 "packaging/linux/$id.metainfo.xml" "$r/usr/share/metainfo/$id.metainfo.xml"
}

if has tar; then
  name="skiff-$ver-linux-$arch"
  d="$work/$name"
  mkdir -p "$d/share"
  install -m755 "$bin_dir/skiff" "$bin_dir/skiff-cli" "$d/"
  install -m644 LICENSE README.md "$d/"
  cp "packaging/linux/$id.desktop" "packaging/linux/$id.svg" "packaging/linux/$id.metainfo.xml" \
     packaging/linux/firewalld/skiff.xml "$d/share/"
  tar -C "$work" -czf "dist/$name.tar.gz" "$name"
  echo "built dist/$name.tar.gz"
fi

if has deb; then
  r="$work/deb"
  stage_usr "$r"
  install -Dm644 packaging/linux/firewalld/skiff.xml "$r/usr/lib/firewalld/services/skiff.xml"
  install -Dm644 README.md "$r/usr/share/doc/skiff/README.md"
  cat > "$r/usr/share/doc/skiff/copyright" <<EOF
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Skiff
Source: $repo_url

Files: *
Copyright: 2026 devgalib and Skiff contributors
License: GPL-3.0-or-later
 On Debian systems, the full text of the GNU General Public License
 version 3 can be found in /usr/share/common-licenses/GPL-3.
EOF
  mkdir -p "$r/DEBIAN"
  size=$(du -sk "$r/usr" | cut -f1)
  cat > "$r/DEBIAN/control" <<EOF
Package: skiff
Version: $ver
Architecture: $debarch
Maintainer: devgalib <86350811+devgalib@users.noreply.github.com>
Installed-Size: $size
Section: net
Priority: optional
Homepage: $repo_url
Depends: libc6 (>= 2.35), libgcc-s1, libegl1, libgl1, libxkbcommon0
Recommends: xdg-desktop-portal, libwayland-client0, libx11-6, libxcursor1, libxrandr2, libxi6, libxkbcommon-x11-0
Description: $summary
 Skiff finds other computers on your local network and sends files, whole
 folders or any mix of the two directly between them, using parallel
 connections and a configurable memory budget. Includes the skiff-cli
 command for headless machines.
EOF
  cat > "$r/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
command -v firewall-cmd >/dev/null 2>&1 && firewall-cmd --reload >/dev/null 2>&1 || true
exit 0
EOF
  chmod 755 "$r/DEBIAN/postinst"
  dpkg-deb --build --root-owner-group "$r" "dist/skiff_${ver}_${debarch}.deb"
fi

if has rpm; then
  top="$work/rpmbuild"
  mkdir -p "$top"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
  rpmbuild -bb --define "_topdir $top" --define "repo $PWD" --define "ver $ver" \
    --define "bindir_src $bin_dir" packaging/linux/skiff.spec
  cp "$top"/RPMS/*/*.rpm dist/
  echo "built $(cd dist && ls skiff-"$ver"-*.rpm)"
fi

if has appimage; then
  tool=${APPIMAGETOOL:-$(command -v appimagetool || true)}
  [[ -n "$tool" ]] || { echo "appimagetool not found; set APPIMAGETOOL=/path/to/appimagetool" >&2; exit 1; }
  a="$work/Skiff.AppDir"
  stage_usr "$a"
  install -Dm644 LICENSE "$a/usr/share/doc/skiff/LICENSE"
  cp "packaging/linux/$id.desktop" "$a/$id.desktop"
  cp "packaging/linux/$id.svg" "$a/$id.svg"
  # .DirIcon must be a PNG (appimagetool rejects an SVG one).
  command -v rsvg-convert >/dev/null || { echo "rsvg-convert not found (install librsvg2-bin or librsvg2-tools)" >&2; exit 1; }
  rsvg-convert -w 256 -h 256 "packaging/linux/$id.svg" -o "$a/.DirIcon"
  install -Dm644 "$a/.DirIcon" "$a/usr/share/icons/hicolor/256x256/apps/$id.png"
  cat > "$a/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/skiff" "$@"
EOF
  chmod 755 "$a/AppRun"
  # The tool is itself an AppImage; extract-and-run avoids needing FUSE (e.g. in CI).
  APPIMAGE_EXTRACT_AND_RUN=1 ARCH="$arch" "$tool" --no-appstream "$a" "dist/Skiff-$ver-$arch.AppImage"
  echo "built dist/Skiff-$ver-$arch.AppImage"
fi
