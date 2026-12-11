#!/usr/bin/env bash
set -euo pipefail

binary=${1:?Usage: build-packages.sh BINARY_PATH OUTPUT_DIR [FORMATS]}
output=${2:?Usage: build-packages.sh BINARY_PATH OUTPUT_DIR [FORMATS]}
formats=${3:-deb,rpm,appimage}

root=$(cd "$(dirname "$0")/../.." && pwd)
binary=$(realpath "$binary")
output=$(realpath -m "$output")
version=$(python3 "$root/scripts/version.py" --check)

mkdir -p "$output"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

install_tree() {
  local dest=$1
  install -Dm755 "$binary" "$dest/usr/bin/office363"
  install -Dm644 "$root/packaging/office363.desktop" "$dest/usr/share/applications/office363.desktop"
  install -Dm644 "$root/assets/icons/32x32.png" "$dest/usr/share/icons/hicolor/32x32/apps/office363.png"
  install -Dm644 "$root/assets/icons/128x128.png" "$dest/usr/share/icons/hicolor/128x128/apps/office363.png"
  install -Dm644 "$root/assets/icons/128x128@2x.png" "$dest/usr/share/icons/hicolor/256x256/apps/office363.png"
  install -Dm644 "$root/LICENSE" "$dest/usr/share/doc/office363/copyright"
}

has_format() {
  [[ ",$formats," == *",$1,"* ]]
}

if has_format deb; then
  deb_root="$work/deb"
  install_tree "$deb_root"
  mkdir -p "$deb_root/DEBIAN"
  installed_kb=$(du -sk "$deb_root/usr" | cut -f1)
  cat > "$deb_root/DEBIAN/control" <<EOF
Package: office363
Version: ${version}
Section: utils
Priority: optional
Architecture: amd64
Installed-Size: ${installed_kb}
Maintainer: Office363 <https://github.com/amarenyo/office363>
Homepage: https://github.com/amarenyo/office363
Depends: python3, cabextract, tar, curl, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libwayland-client0
Description: Microsoft 365 installer for Linux
 Installs original 64-bit Microsoft 365 applications (Word, Excel,
 PowerPoint, Outlook and OneNote) on Linux using umu-launcher,
 GE-Proton and the Office Deployment Tool.
EOF
  dpkg-deb --root-owner-group --build "$deb_root" "$output/Office363_${version}_amd64.deb"
fi

if has_format rpm; then
  rpm_top="$work/rpmbuild"
  mkdir -p "$rpm_top"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
  cat > "$rpm_top/SPECS/office363.spec" <<EOF
%global debug_package %{nil}
%global _build_id_links none
%global __strip /bin/true
%global __brp_check_rpaths %{nil}

Name:           office363
Version:        ${version}
Release:        1
Summary:        Microsoft 365 installer for Linux
License:        LGPL-2.1-only
URL:            https://github.com/amarenyo/office363
Requires:       python3
Requires:       cabextract
Requires:       tar
Requires:       curl
Requires:       libxkbcommon
Requires:       libxkbcommon-x11
Requires:       libX11
Requires:       libX11-xcb
Requires:       libXcursor
Requires:       libXi
Requires:       libwayland-client
AutoReqProv:    no

%description
Installs original 64-bit Microsoft 365 applications (Word, Excel, PowerPoint,
Outlook and OneNote) on Linux using umu-launcher, GE-Proton and the Office
Deployment Tool.

%install
install -Dm755 "${binary}" "%{buildroot}/usr/bin/office363"
install -Dm644 "${root}/packaging/office363.desktop" "%{buildroot}/usr/share/applications/office363.desktop"
install -Dm644 "${root}/assets/icons/32x32.png" "%{buildroot}/usr/share/icons/hicolor/32x32/apps/office363.png"
install -Dm644 "${root}/assets/icons/128x128.png" "%{buildroot}/usr/share/icons/hicolor/128x128/apps/office363.png"
install -Dm644 "${root}/assets/icons/128x128@2x.png" "%{buildroot}/usr/share/icons/hicolor/256x256/apps/office363.png"
install -Dm644 "${root}/LICENSE" "%{buildroot}/usr/share/licenses/office363/LICENSE"

%files
/usr/bin/office363
/usr/share/applications/office363.desktop
/usr/share/icons/hicolor/32x32/apps/office363.png
/usr/share/icons/hicolor/128x128/apps/office363.png
/usr/share/icons/hicolor/256x256/apps/office363.png
%license /usr/share/licenses/office363/LICENSE
EOF
  rpmbuild --quiet --target x86_64 --define "_topdir $rpm_top" -bb "$rpm_top/SPECS/office363.spec"
  built_rpm=$(find "$rpm_top/RPMS" -name '*.rpm' | head -n1)
  cp "$built_rpm" "$output/Office363-${version}-1.x86_64.rpm"
fi

if has_format appimage; then
  appdir="$work/Office363.AppDir"
  install_tree "$appdir"
  cp "$root/packaging/office363.desktop" "$appdir/office363.desktop"
  cp "$root/assets/icons/128x128.png" "$appdir/office363.png"
  cp "$root/assets/icons/128x128.png" "$appdir/.DirIcon"
  cat > "$appdir/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/office363" "$@"
EOF
  chmod 0755 "$appdir/AppRun"

  cache_dir="${XDG_CACHE_HOME:-$HOME/.cache}/office363"
  mkdir -p "$cache_dir"
  tool_cache="$cache_dir/appimagetool-1.9.1-x86_64.AppImage"
  expected_sha="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"
  if [[ ! -x "$tool_cache" ]] || [[ "$(sha256sum "$tool_cache" | cut -d' ' -f1)" != "$expected_sha" ]]; then
    tool_tmp="$work/appimagetool.tmp"
    curl -fsSL "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage" -o "$tool_tmp"
    actual_sha=$(sha256sum "$tool_tmp" | cut -d' ' -f1)
    if [[ "$actual_sha" != "$expected_sha" ]]; then
      echo "appimagetool SHA-256 mismatch: $actual_sha" >&2
      exit 1
    fi
    chmod 0755 "$tool_tmp"
    mv "$tool_tmp" "$tool_cache"
  fi

  ARCH=x86_64 "$tool_cache" --appimage-extract-and-run --no-appstream "$appdir" "$output/Office363_${version}_amd64.AppImage"
  chmod 0755 "$output/Office363_${version}_amd64.AppImage"
fi
