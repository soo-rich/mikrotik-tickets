#!/usr/bin/env bash
# Compile l'application et l'ajoute au menu, pour l'utilisateur actuel seulement.
set -euo pipefail
cd "$(dirname "$0")"

cargo build --release
binaire="$HOME/.local/bin/mikrotik-tickets"
donnees="${XDG_DATA_HOME:-$HOME/.local/share}"
install -Dm755 target/release/mikrotik-tickets "$binaire"
install -Dm644 static/icone.svg "$donnees/icons/hicolor/scalable/apps/mikrotik-tickets.svg"
mkdir -p "$donnees/applications"
cat > "$donnees/applications/mikrotik-tickets.desktop" <<FIN
[Desktop Entry]
Type=Application
Name=Tickets hotspot
Comment=Créer et imprimer les tickets du hotspot MikroTik
Exec="$binaire" --ouvrir
Icon=mikrotik-tickets
Terminal=false
Categories=Network;Office;
FIN
echo "Installé. Cherche « Tickets hotspot » dans le menu des applications."
