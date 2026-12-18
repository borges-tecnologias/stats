#!/usr/bin/env bash
# Instala o Stats Overlay: atalho no menu de aplicativos e início automático.
# Uso: ./install.sh            (instala)
#      ./install.sh --remove   (remove)
set -euo pipefail

DIR="$(cd "$(dirname "$0")" && pwd)"
APPS="$HOME/.local/share/applications"
AUTO="$HOME/.config/autostart"
NAME="stats-overlay.desktop"

if [[ "${1:-}" == "--remove" ]]; then
    rm -f "$APPS/$NAME" "$AUTO/$NAME"
    echo "Stats Overlay removido do menu e do início automático."
    exit 0
fi

missing=()
python3 -c "import gi; gi.require_version('Gtk','3.0')" 2>/dev/null || missing+=(python3-gi gir1.2-gtk-3.0)
python3 -c "import psutil" 2>/dev/null || missing+=(python3-psutil)
python3 -c "import cairo" 2>/dev/null || missing+=(python3-gi-cairo)
if (( ${#missing[@]} )); then
    echo "Instalando dependências: ${missing[*]}"
    sudo apt install -y "${missing[@]}"
fi

chmod +x "$DIR/stats_overlay.py"
mkdir -p "$APPS" "$AUTO"
cat > "$APPS/$NAME" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Stats Overlay
Comment=Monitor flutuante de GPU e RAM
Exec=/usr/bin/python3 "$DIR/stats_overlay.py"
Icon=utilities-system-monitor
Terminal=false
Categories=System;Monitor;
X-GNOME-Autostart-enabled=true
DESKTOP
cp "$APPS/$NAME" "$AUTO/$NAME"
echo "Instalado. Abra 'Stats Overlay' no menu de aplicativos (também inicia com a sessão)."
