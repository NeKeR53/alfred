#!/bin/sh
# Recompile Alfred et remplace /Applications/Alfred.app, sans fermer l’Alfred ouvert : il voit la nouvelle version
# (app_update.rs) et propose « Relancer ». Lancé par `pnpm socle:updated` après chaque publication de socle-ui
# (`npm run publish:local` dans app-design), ou à la main. Deux demandes rapprochées donnent un seul build de plus.
set -eu
cd "$(dirname "$0")/.."
# Seule la copie principale déploie : une copie de travail secondaire (worktree) écraserait l’app par un autre code.
if [ "$(git rev-parse --git-dir)" != "$(git rev-parse --git-common-dir)" ]; then
  echo "Copie de travail secondaire : pas de déploiement."
  exit 0
fi
LOCK=src-tauri/target/.deploy-local.lock
PENDING=src-tauri/target/.deploy-local.pending
mkdir -p src-tauri/target
if ! mkdir "$LOCK" 2>/dev/null; then
  touch "$PENDING"
  echo "Un déploiement tourne déjà : il repartira à la fin."
  exit 0
fi
trap 'rmdir "$LOCK" 2>/dev/null || true' EXIT
while :; do
  rm -f "$PENDING"
  pnpm install --prefer-offline
  pnpm tauri build --bundles app
  BUILT=src-tauri/target/release/bundle/macos/Alfred.app
  NEW=/Applications/.Alfred.new.app
  OLD=/Applications/.Alfred.old.app
  rm -rf "$NEW" "$OLD"
  ditto "$BUILT" "$NEW"
  [ -e /Applications/Alfred.app ] && mv /Applications/Alfred.app "$OLD"
  mv "$NEW" /Applications/Alfred.app
  rm -rf "$OLD"
  echo "Alfred déployé dans /Applications : l’Alfred ouvert propose de relancer."
  [ -e "$PENDING" ] || break
done
