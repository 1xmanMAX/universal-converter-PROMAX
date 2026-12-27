#!/bin/sh
# Compila la app para iPhone y iPad. Solo en un Mac con Xcode (Apple no lo permite en otro sistema).
#
#   sh app/scripts/ios.sh simulador   # .app para el simulador
#   sh app/scripts/ios.sh ipa         # .ipa SIN firmar (se firma al instalarla: Sideloadly, AltStore…)
#   sh app/scripts/ios.sh firmada     # .ipa firmada con su cuenta de Apple Developer
#
# `firmada` necesita APPLE_DEVELOPMENT_TEAM (el Team ID) y la cuenta iniciada en Xcode, o bien
# APPLE_API_ISSUER, APPLE_API_KEY y APPLE_API_KEY_PATH. UCX_EXPORTAR elige para qué es:
# debugging (por defecto, sus dispositivos), release-testing (TestFlight/ad hoc) o
# app-store-connect. El resultado queda en dist/.
set -eu
MODO="${1:-}"
case "$MODO" in simulador | ipa | firmada) ;; *) sed -n '2,13p' "$0"; exit 2 ;; esac
[ "$(uname)" = Darwin ] || { echo "Hace falta un Mac con Xcode." >&2; exit 1; }
xcodebuild -version >/dev/null 2>&1 || { echo "Instale Xcode y ejecute: sudo xcode-select -s /Applications/Xcode.app" >&2; exit 1; }
RAIZ="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$RAIZ"

for h in xcodegen:xcodegen pod:cocoapods; do
  command -v "${h%%:*}" >/dev/null 2>&1 || brew install "${h##*:}"
done
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
sh tools/ocr/obtener.sh

cd app
npm ci
[ -d src-tauri/gen/apple ] || npm run tauri -- ios init --ci
sh scripts/iconos_movil.sh

# LTO «thin»: el completo tarda varias veces más y apenas reduce el tamaño.
export CARGO_PROFILE_RELEASE_LTO="${CARGO_PROFILE_RELEASE_LTO:-thin}" CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-16}"
SALIDA=src-tauri/gen/apple/build
rm -rf "$SALIDA"
case "$MODO" in
  simulador) npm run tauri -- ios build --ci --target aarch64-sim --no-sign --features ocr-incrustado ;;
  ipa) npm run tauri -- ios build --ci --target aarch64 --no-sign --features ocr-incrustado ;;
  firmada)
    if [ -z "${APPLE_DEVELOPMENT_TEAM:-}${APPLE_API_KEY:-}" ]; then echo "Falta APPLE_DEVELOPMENT_TEAM (su Team ID)." >&2; exit 1; fi
    npm run tauri -- ios build --ci --target aarch64 --export-method "${UCX_EXPORTAR:-debugging}" --features ocr-incrustado ;;
esac

mkdir -p "$RAIZ/dist"
if [ "$MODO" = simulador ]; then
  APP="$(find "$SALIDA" -name '*.app' -type d -not -path '*.xcarchive*' | head -1)"
  [ -n "$APP" ] || { echo "No se generó la .app" >&2; exit 1; }
  rm -rf "$RAIZ/dist/UCX-simulador.app"
  cp -R "$APP" "$RAIZ/dist/UCX-simulador.app"
  echo "Listo: dist/UCX-simulador.app"
else
  IPA="$(find "$SALIDA" -name '*.ipa' | head -1)"
  [ -n "$IPA" ] || { echo "No se generó la .ipa" >&2; exit 1; }
  [ "$MODO" = ipa ] && N=UniversalConverterPROMAX-ios-sin-firmar.ipa || N=UniversalConverterPROMAX-ios.ipa
  cp "$IPA" "$RAIZ/dist/$N"
  echo "Listo: dist/$N"
fi
