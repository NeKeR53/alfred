#!/bin/sh
# Compile les deux programmes du banc et les copie à part : un passage n’est pas dérangé par la compilation suivante.
# Usage : scripts/banc/binaires.sh [dossier]
set -e
cd "$(dirname "$0")/../../src-tauri"
dossier="${1:-$HOME/.cache/alfred-banc/binaires}"
mkdir -p "$dossier" ../dist
[ -f ../dist/index.html ] || echo '<!doctype html>' > ../dist/index.html
nice -n 15 cargo build -j 6
coeur=$(nice -n 15 cargo test -j 6 --no-run --lib --message-format=json | grep '"executable":"' | sed 's/.*"executable":"\([^"]*\)".*/\1/' | tail -1)
cp -f target/debug/alfred "$dossier/alfred"
cp -f "$coeur" "$dossier/coeur"
echo "Binaires du banc : $dossier"
