# Binary RPM for Fedora (and other RPM distros), built from already-compiled binaries.
# scripts/build-linux.sh --rpm and scripts/package-linux.sh run:
#   rpmbuild -bb --define "repo $PWD" --define "ver X.Y.Z" [--define "bindir_src DIR"] packaging/linux/skiff.spec
# bindir_src defaults to target/release.

%global debug_package %{nil}
%global _build_id_links none
%global __strip /bin/true
%{!?bindir_src: %global bindir_src %{repo}/target/release}

Name:           skiff
Version:        %{ver}
Release:        1%{?dist}
Summary:        Fast, flexible file and folder sharing over your local Wi-Fi network
License:        GPL-3.0-or-later
URL:            https://github.com/devgalib/skiff
ExclusiveArch:  x86_64 aarch64
Requires:       hicolor-icon-theme
Recommends:     xdg-desktop-portal

%description
Skiff finds other computers on your local network and sends files, whole
folders or any mix of the two directly between them, using parallel
connections and a configurable memory budget. Includes the skiff-cli
command for headless machines.

%install
install -Dm755 %{bindir_src}/skiff %{buildroot}%{_bindir}/skiff
install -Dm755 %{bindir_src}/skiff-cli %{buildroot}%{_bindir}/skiff-cli
install -Dm644 %{repo}/packaging/linux/io.github.devgalib.Skiff.desktop %{buildroot}%{_datadir}/applications/io.github.devgalib.Skiff.desktop
install -Dm644 %{repo}/packaging/linux/io.github.devgalib.Skiff.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/io.github.devgalib.Skiff.svg
install -Dm644 %{repo}/packaging/linux/io.github.devgalib.Skiff.metainfo.xml %{buildroot}%{_datadir}/metainfo/io.github.devgalib.Skiff.metainfo.xml
install -Dm644 %{repo}/packaging/linux/firewalld/skiff.xml %{buildroot}%{_prefix}/lib/firewalld/services/skiff.xml
install -Dm644 %{repo}/LICENSE %{buildroot}%{_datadir}/licenses/%{name}/LICENSE
install -Dm644 %{repo}/README.md %{buildroot}%{_docdir}/%{name}/README.md

%post
# Make the "skiff" firewalld service known. Opening it is left to the user:
#   sudo firewall-cmd --permanent --add-service=skiff && sudo firewall-cmd --reload
command -v firewall-cmd >/dev/null 2>&1 && firewall-cmd --reload >/dev/null 2>&1 || :
touch --no-create %{_datadir}/icons/hicolor >/dev/null 2>&1 || :

%files
%license %{_datadir}/licenses/%{name}/LICENSE
%doc %{_docdir}/%{name}/README.md
%{_bindir}/skiff
%{_bindir}/skiff-cli
%{_datadir}/applications/io.github.devgalib.Skiff.desktop
%{_datadir}/icons/hicolor/scalable/apps/io.github.devgalib.Skiff.svg
%{_datadir}/metainfo/io.github.devgalib.Skiff.metainfo.xml
%{_prefix}/lib/firewalld/services/skiff.xml
