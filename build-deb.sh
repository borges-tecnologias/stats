#!/usr/bin/env bash
# Gera o pacote .deb em ../dist/Stats-build.<NN>-linux-amd64.deb
#   <NN> = número do build, sequencial (01, 02, …), a partir dos .deb já existentes.
# Instalar:  sudo apt install ./Stats-build.01-linux-amd64.deb
# Remover:   sudo apt remove stats-overlay
set -euo pipefail
umask 022

SRC="$(cd "$(dirname "$0")" && pwd)"
DIST="$(dirname "$SRC")/dist"
PKG="stats-overlay"
ARCH="amd64"

version=$(sed -n 's/^VERSION = "\([0-9.]*\)".*/\1/p' "$SRC/stats_overlay.py")
[[ -n "$version" ]] || { echo "VERSION não encontrada em stats_overlay.py" >&2; exit 1; }

mkdir -p "$DIST"
last=0
shopt -s nullglob
for f in "$DIST"/Stats-build.*-linux-$ARCH.deb; do
    n=${f##*/Stats-build.}; n=${n%%-*}
    (( 10#$n > last )) && last=$((10#$n))
done
build=$(printf "%02d" $((last + 1)))

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
R="$STAGE/root"

install -Dm755 "$SRC/stats_overlay.py"  "$R/usr/lib/$PKG/stats_overlay.py"
install -Dm644 "$SRC/packaging/stats-overlay.svg" \
               "$R/usr/share/icons/hicolor/scalable/apps/$PKG.svg"
install -Dm644 "$SRC/README.md"     "$R/usr/share/doc/$PKG/README.md"
install -Dm644 "$SRC/CHANGELOG.md"  "$R/usr/share/doc/$PKG/CHANGELOG.md"

install -d "$R/usr/bin"
cat > "$R/usr/bin/$PKG" <<'SH'
#!/bin/sh
exec /usr/bin/python3 /usr/lib/stats-overlay/stats_overlay.py "$@"
SH
chmod 755 "$R/usr/bin/$PKG"

desktop() {
cat <<DESKTOP
[Desktop Entry]
Type=Application
Name=Stats Overlay
Comment=Monitor flutuante de GPU e RAM
Exec=$PKG
Icon=$PKG
Terminal=false
Categories=System;Monitor;
StartupNotify=false
X-GNOME-Autostart-enabled=true
DESKTOP
}
install -d "$R/usr/share/applications" "$R/etc/xdg/autostart"
desktop > "$R/usr/share/applications/$PKG.desktop"
desktop > "$R/etc/xdg/autostart/$PKG.desktop"

cat > "$R/usr/share/doc/$PKG/copyright" <<TXT
Stats Overlay $version (build $build)
Monitor flutuante de GPU e RAM para Ubuntu/GNOME.
TXT

install -d "$R/DEBIAN"
size=$(du -sk "$R" | cut -f1)
cat > "$R/DEBIAN/control" <<CTRL
Package: $PKG
Version: $version+build$build
Architecture: $ARCH
Maintainer: Stats Overlay <noreply@localhost>
Installed-Size: $size
Depends: python3, python3-gi, gir1.2-gtk-3.0, python3-gi-cairo, python3-psutil
Recommends: pkexec
Section: utils
Priority: optional
Description: Monitor flutuante de GPU e RAM
 Pílula translúcida, sempre no topo, que mostra uso da GPU, VRAM e RAM.
 O botão ••• abre os processos da GPU e do sistema, com ações para
 parar (serviço systemd ou SIGTERM) e matar (SIGKILL) cada processo.
CTRL
echo "/etc/xdg/autostart/$PKG.desktop" > "$R/DEBIAN/conffiles"

cat > "$R/DEBIAN/postinst" <<'SH'
#!/bin/sh
set -e
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -f /usr/share/icons/hicolor || true
command -v update-desktop-database >/dev/null && update-desktop-database -q /usr/share/applications || true
exit 0
SH
cp "$R/DEBIAN/postinst" "$R/DEBIAN/postrm"
chmod 755 "$R/DEBIAN/postinst" "$R/DEBIAN/postrm"

out="$DIST/Stats-build.$build-linux-$ARCH.deb"
dpkg-deb --root-owner-group -Zxz --build "$R" "$out" >/dev/null
echo "Pacote gerado: $out"
