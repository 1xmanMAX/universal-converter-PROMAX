#!/usr/bin/env bash
# Prueba de humo de la app de escritorio YA COMPILADA (Linux), con la interfaz de verdad:
# arranca `ucx-app` en un X virtual, elige un .docx con el diálogo de GTK, lo convierte a PDF,
# lo previsualiza, lo guarda con el diálogo nativo y comprueba el PDF. Deja capturas.
#
#   sudo apt install xvfb xdotool imagemagick poppler-utils
#   app/scripts/probar_escritorio.sh [binario] [carpeta-de-salida]
#
# El binario por defecto es `ucx-app` (el del .deb instalado). Los clics van por coordenadas de
# la ventana de 1200x800 (tauri.conf.json): si cambia la maquetación, ajústelas.
set -euo pipefail

BIN="${1:-ucx-app}"
SAL="$(realpath -m "${2:-capturas-escritorio}")"
RAIZ="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$SAL/home"
PANTALLA=":${UCX_PANTALLA:-97}"

Xvfb "$PANTALLA" -screen 0 1280x860x24 -nolisten tcp >"$SAL/xvfb.log" 2>&1 &
XPID=$!
trap 'kill $APID $XPID 2>/dev/null || true' EXIT
sleep 1
export DISPLAY="$PANTALLA" HOME="$SAL/home" WEBKIT_DISABLE_COMPOSITING_MODE=1 LIBGL_ALWAYS_SOFTWARE=1 NO_AT_BRIDGE=1

"$BIN" >"$SAL/app.log" 2>&1 &
APID=$!
# Escribe una ruta en el diálogo de GTK y lo acepta: Intro y, si el diálogo sigue abierto (GTK a
# veces solo completa la ruta), el botón de abajo a la derecha («Open»/«Save»).
aceptar_dialogo() {
  local w=$1 ruta=$2
  xdotool type --delay 15 "$ruta"
  sleep 0.5; xdotool key Return; sleep 1.5
  if xdotool getwindowname "$w" >/dev/null 2>&1 && xdotool search --name "$3" >/dev/null 2>&1; then
    eval "$(xdotool getwindowgeometry --shell "$w")"
    xdotool mousemove $((X + WIDTH - 45)) $((Y + HEIGHT - 24)) click 1
    sleep 1.5
  fi
}
captura() { import -window root "$SAL/$1.png"; echo "captura: $SAL/$1.png"; }
ventana() { # espera una ventana por su título
  for _ in $(seq 1 60); do w=$(xdotool search --name "$1" 2>/dev/null | tail -1) && [ -n "$w" ] && { echo "$w"; return; }; sleep 0.5; done
  echo "no apareció la ventana «$1»" >&2; captura error; exit 1
}

ventana "Universal Converter PROMAX" >/dev/null
sleep 6                                   # WebKit tarda en pintar la primera vez
captura 01-inicio

cp "$RAIZ/pruebas/archivos/informe.docx" "$SAL/informe.docx"
xdotool mousemove 347 160 click 1         # la zona «Suelte aquí sus archivos»
w=$(ventana "Select Files")
xdotool windowfocus --sync "$w" key ctrl+l
aceptar_dialogo "$w" "$SAL/informe.docx" "Select Files"
sleep 3
captura 02-detectado

xdotool mousemove 107 503 click 1         # «Convertir a PDF» (el destino elegido por defecto)
sleep 8                                   # la conversión corre en segundo plano
captura 03-convertido
xdotool mousemove 151 666 click 1         # «Ver»
sleep 4
captura 04-vista-previa

rm -f "$SAL/resultado.pdf"
xdotool mousemove 75 666 click 1          # «Guardar…»
w=$(ventana "Save File")
xdotool windowfocus --sync "$w" key ctrl+a
aceptar_dialogo "$w" "$SAL/resultado.pdf" "Save File"
sleep 2
captura 05-guardado

head -c 5 "$SAL/resultado.pdf" | grep -q '%PDF-' || { echo "FALLO: no se guardó un PDF" >&2; exit 1; }
if command -v pdfinfo >/dev/null; then pdfinfo "$SAL/resultado.pdf" | grep -E 'Pages|Creator'; fi
echo "BIEN: informe.docx → resultado.pdf ($(stat -c %s "$SAL/resultado.pdf") bytes) por la interfaz de la app"
