#!/bin/sh
# Prueba en el simulador (Mac): convierte los PDF de prueba con el motor corriendo DENTRO de iOS,
# compara cada resultado con el de macOS y arranca la app para hacerle una captura.
#   sh app/scripts/ios.sh simulador && sh app/scripts/probar_ios.sh
set -eu
RAIZ="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$RAIZ"
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
cargo build --release --locked -p ucx-cli --features ocr-incrustado
cargo build --release --locked -p ucx-cli --features ocr-incrustado --target aarch64-apple-ios-sim
MAC="$RAIZ/target/release/ucx"
IOS="$RAIZ/target/aarch64-apple-ios-sim/release/ucx"

ID="$(xcrun simctl list devices available | grep -E 'iPhone' | grep -oE '[0-9A-F-]{36}' | head -1)"
[ -n "$ID" ] || { echo "No hay ningún simulador de iPhone instalado." >&2; exit 1; }
xcrun simctl boot "$ID" 2>/dev/null || true
xcrun simctl bootstatus "$ID" -b >/dev/null

T="$(mktemp -d)"
bien=0; distintos=0; mal=0
for f in pruebas/corpus/fijos/*.pdf; do
  n="$(basename "$f" .pdf)"
  for d in docx xlsx pptx html png; do
    a=0; b=0
    "$MAC" "$RAIZ/$f" "$T/$n.mac.$d" >/dev/null 2>&1 || a=$?
    xcrun simctl spawn "$ID" "$IOS" "$RAIZ/$f" "$T/$n.ios.$d" >/dev/null 2>&1 || b=$?
    if [ "$b" -ge 128 ] || { [ "$a" -eq 0 ] && [ "$b" -ne 0 ]; }; then mal=$((mal + 1)); echo "MAL       $n → $d (iOS $b, macOS $a)"
    elif [ "$a" -ne 0 ]; then bien=$((bien + 1)) # falla igual en los dos (archivo dañado a propósito)
    elif cmp -s "$T/$n.mac.$d" "$T/$n.ios.$d"; then bien=$((bien + 1))
    else distintos=$((distintos + 1)); echo "DISTINTO  $n → $d"; fi
  done
done
echo "iOS frente a macOS: $bien idénticos, $distintos distintos, $mal fallos"

APP="$RAIZ/dist/UCX-simulador.app"
if [ -d "$APP" ]; then
  xcrun simctl install "$ID" "$APP"
  # Con dos archivos, como si se abrieran desde fuera: la captura enseña si el motor los reconoce.
  xcrun simctl launch "$ID" com.forge.ucx "$RAIZ/pruebas/corpus/fijos/tabla_densa.pdf" "$RAIZ/pruebas/archivos/informe.docx"
  sleep 12
  mkdir -p "$RAIZ/dist"
  xcrun simctl io "$ID" screenshot "$RAIZ/dist/captura-ios.png"
  # Si se cerró sola, `terminate` falla: la app no estaba en marcha.
  xcrun simctl terminate "$ID" com.forge.ucx || { echo "La app se cerró sola al arrancar." >&2; exit 1; }
fi
[ "$mal" -eq 0 ]
