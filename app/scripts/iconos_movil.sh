#!/bin/sh
# Pone el icono de la app en los proyectos generados (gen/android, gen/apple). `tauri android init`
# y `tauri ios init` los crean con el icono de muestra de Tauri.   sh app/scripts/iconos_movil.sh
set -eu
cd "$(dirname "$0")/.."
# La salida va junto a `gen/` porque la CLI busca los proyectos ahí; lo que no es móvil se tira.
TMP=src-tauri/.iconos-tmp
rm -rf "$TMP"
npm run --silent tauri -- icon src-tauri/icons/icon.png --ios-color "#5b45e0" -o "$TMP"
rm -rf "$TMP"
