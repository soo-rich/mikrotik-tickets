#!/usr/bin/env bash
# Ajoute l'application au menu, pour l'utilisateur actuel seulement.
# Dans l'archive téléchargée, le programme est déjà là ; dans le code source, on le compile.
set -euo pipefail
cd "$(dirname "$0")"

if [ -f Cargo.toml ]; then
  cargo build --release
  programme=target/release/mikrotik-tickets icone=static/icone.svg
else
  programme=mikrotik-tickets icone=icone.svg
fi
binaire="$HOME/.local/bin/mikrotik-tickets"
donnees="${XDG_DATA_HOME:-$HOME/.local/share}"
install -Dm755 "$programme" "$binaire"
install -Dm644 "$icone" "$donnees/icons/hicolor/scalable/apps/mikrotik-tickets.svg"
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
