#!/usr/bin/env bash
# Build the Linux distributables from already compiled binaries: an AppImage, a
# .deb and a .rpm. The binaries are not built here; CI builds them and points
# BIN_DIR at the result.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
VERSION=${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)}
ARCH=${ARCH:-$(uname -m)}
BIN_DIR=${BIN_DIR:-$ROOT/target/release}
WEBVIEW_BIN=${WEBVIEW_BIN:-$BIN_DIR/rotrix-desktop-webview}
OUT_DIR=${OUT_DIR:-$ROOT/dist}
ICON_SOURCE=${ICON_SOURCE:-$ROOT/crates/rotrix-tray/assets/tray/mo-tray-colorful-normal.png}
APPIMAGETOOL=${APPIMAGETOOL:-}

case "$ARCH" in
    x86_64 | amd64) DEB_ARCH=amd64 RPM_ARCH=x86_64 APPIMAGE_ARCH=x86_64 ;;
    aarch64 | arm64) DEB_ARCH=arm64 RPM_ARCH=aarch64 APPIMAGE_ARCH=aarch64 ;;
    *) echo "unsupported architecture: $ARCH" >&2; exit 1 ;;
esac

for binary in rotrixd rotrix rotrix-desktop; do
    [ -x "$BIN_DIR/$binary" ] || { echo "missing $BIN_DIR/$binary" >&2; exit 1; }
done
[ -x "$WEBVIEW_BIN" ] || { echo "missing $WEBVIEW_BIN" >&2; exit 1; }

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
STAGE=$WORK/root
mkdir -p "$STAGE/usr/bin" "$STAGE/usr/share/applications" \
    "$STAGE/usr/share/icons/hicolor/512x512/apps" "$STAGE/usr/share/doc/rotrix"

install -m 0755 "$BIN_DIR/rotrixd" "$STAGE/usr/bin/rotrixd"
install -m 0755 "$BIN_DIR/rotrix" "$STAGE/usr/bin/rotrix"
install -m 0755 "$BIN_DIR/rotrix-desktop" "$STAGE/usr/bin/rotrix-desktop"
install -m 0755 "$WEBVIEW_BIN" "$STAGE/usr/bin/rotrix-desktop-webview"
install -m 0644 "$ROOT/packaging/rotrix.desktop" "$STAGE/usr/share/applications/rotrix.desktop"
install -m 0644 "$ICON_SOURCE" "$STAGE/usr/share/icons/hicolor/512x512/apps/rotrix.png"
install -m 0644 "$ROOT/README.md" "$ROOT/LICENSE" "$ROOT/THIRD_PARTY_NOTICES.md" \
    "$STAGE/usr/share/doc/rotrix/"

mkdir -p "$OUT_DIR"

appimage() {
    local appdir=$WORK/Rotrix.AppDir
    local tool=$APPIMAGETOOL
    mkdir -p "$appdir"
    cp -a "$STAGE/." "$appdir/"
    install -m 0755 "$ROOT/packaging/AppRun" "$appdir/AppRun"
    install -m 0644 "$ROOT/packaging/rotrix.desktop" "$appdir/rotrix.desktop"
    install -m 0644 "$ICON_SOURCE" "$appdir/rotrix.png"
    cp "$appdir/rotrix.png" "$appdir/.DirIcon"
    if [ -z "$tool" ]; then
        tool=$WORK/appimagetool
        curl -fsSL -o "$tool" \
            "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$APPIMAGE_ARCH.AppImage"
        chmod +x "$tool"
    fi
    # No FUSE inside containers, so the tool unpacks itself and runs from /tmp.
    ARCH=$APPIMAGE_ARCH APPIMAGE_EXTRACT_AND_RUN=1 "$tool" --no-appstream \
        "$appdir" "$OUT_DIR/rotrix-$VERSION-$APPIMAGE_ARCH.AppImage" > "$WORK/appimagetool.log" 2>&1 ||
        { cat "$WORK/appimagetool.log" >&2; return 1; }
    [ -s "$OUT_DIR/rotrix-$VERSION-$APPIMAGE_ARCH.AppImage" ]
}

deb() {
    local root=$WORK/deb
    mkdir -p "$root/DEBIAN"
    cp -a "$STAGE/." "$root/"
    cat > "$root/DEBIAN/control" <<CONTROL
Package: rotrix
Version: $VERSION
Architecture: $DEB_ARCH
Maintainer: SSIT2051 <ssit2051@users.noreply.github.com>
Installed-Size: $(du -sk "$STAGE" | cut -f1)
Depends: libc6, libgtk-3-0, libwebkit2gtk-4.1-0
Recommends: ffmpeg, yt-dlp
Section: net
Priority: optional
Homepage: https://github.com/SSIT2051/rotrix
Description: Download manager with BitTorrent, HTTP and media support
 Rotrix is a Rust port of Motrix: HTTP/HTTPS downloads with ranges, resume and
 speed limits, an in-process BitTorrent engine, HLS manifests and media
 extraction, driven from a local web UI or the rotrix CLI.
CONTROL
    dpkg-deb --root-owner-group -Zxz --build "$root" \
        "$OUT_DIR/rotrix_${VERSION}_${DEB_ARCH}.deb" > /dev/null
}

rpm() {
    local top=$WORK/rpm
    mkdir -p "$top"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
    cat > "$top/SPECS/rotrix.spec" <<SPEC
Name:           rotrix
Version:        $VERSION
Release:        1
Summary:        Download manager with BitTorrent, HTTP and media support
License:        AGPL-3.0-only
URL:            https://github.com/SSIT2051/rotrix
BuildArch:      $RPM_ARCH
Requires:       gtk3
Requires:       webkit2gtk4.1

%description
Rotrix is a Rust port of Motrix: HTTP/HTTPS downloads with ranges, resume and
speed limits, an in-process BitTorrent engine, HLS manifests and media
extraction, driven from a local web UI or the rotrix CLI.

%install
mkdir -p %{buildroot}
cp -a %{stage_path}/. %{buildroot}/

%files
/usr/bin/rotrixd
/usr/bin/rotrix
/usr/bin/rotrix-desktop
/usr/bin/rotrix-desktop-webview
/usr/share/applications/rotrix.desktop
/usr/share/icons/hicolor/512x512/apps/rotrix.png
/usr/share/doc/rotrix

%changelog
SPEC
    # A private database keeps rpmbuild off the read-only system one.
    rpmbuild -bb --quiet \
        --define "_topdir $top" \
        --define "_dbpath $top/db" \
        --define "stage_path $STAGE" \
        --define "_binary_payload w2.xzdio" \
        "$top/SPECS/rotrix.spec"
    cp "$top"/RPMS/*/rotrix-"$VERSION"-1*.rpm "$OUT_DIR/"
}

appimage
deb
rpm

(cd "$OUT_DIR" && sha256sum ./*.AppImage ./*.deb ./*.rpm > SHA256SUMS)
ls -l "$OUT_DIR"
