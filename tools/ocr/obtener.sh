#!/bin/sh
# Descarga los modelos de OCR de ocrs (detección y reconocimiento, ~12 MB) a tools/ocr/modelos/
# o a la carpeta que se indique:   sh tools/ocr/obtener.sh [carpeta]
# Los modelos son de Robert Knight (https://huggingface.co/robertknight/ocrs), licencia CC-BY-SA 4.0.
set -eu
DIR="${1:-$(dirname "$0")/modelos}"
mkdir -p "$DIR"
BASE="https://ocrs-models.s3-accelerate.amazonaws.com"
# Copia de reserva en Hugging Face (los mismos modelos con otro nombre).
HF="https://huggingface.co/robertknight/ocrs/resolve/main"
SHA_DET="a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe"
SHA_REC="86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5"

bajar() { # url destino
  if command -v curl >/dev/null 2>&1; then curl -fL --retry 3 -o "$2" "$1"
  else wget -O "$2" "$1"; fi
}
suma() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  else shasum -a 256 "$1" | cut -d' ' -f1; fi
}
obtener() { # nombre sha nombre_hf
  f="$DIR/$1.onnx"
  if [ -f "$f" ] && [ "$(suma "$f")" = "$2" ]; then echo "ya está: $f"; return; fi
  bajar "$BASE/$1.onnx" "$f.tmp" || bajar "$HF/$3" "$f.tmp"
  if [ "$(suma "$f.tmp")" != "$2" ]; then
    echo "AVISO: la suma SHA-256 de $1 no coincide con la conocida (¿modelo nuevo?)." >&2
  fi
  mv "$f.tmp" "$f"; echo "listo: $f"
}
obtener text-detection "$SHA_DET" text-detection-ssfbcj81.onnx
obtener text-recognition "$SHA_REC" text-rec-checkpoint-s52qdbqt.onnx
echo "Modelos en $DIR (o póngalos donde diga UCX_OCR_MODELOS, o junto al ejecutable)."
