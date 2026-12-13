#!/usr/bin/env bash
# Rehace los archivos pequeños de pruebas/corpus/fijos (≤ 200 KB cada uno) que usa la prueba rápida
# `cargo test -p ucx --test robustez`. Todos son sintéticos (las letras incrustadas, Amiri y ZCOOL
# XiaoWei, son OFL).
#
#   pruebas/corpus/hacer_fijos.sh [DIR_FUENTES]
set -euo pipefail
cd "$(dirname "$0")/../.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fuentes=${1:-}
python3 pruebas/corpus/hacer_corpus.py "$tmp/a" --rapido ${fuentes:+--fuentes "$fuentes"}
# Las variantes giradas, cifradas, escaneadas y truncadas salen de un PDF base pequeño.
python3 pruebas/corpus/hacer_corpus.py "$tmp/b" --rapido --pdf-base "$tmp/a/dos_columnas.pdf"
dest=pruebas/corpus/fijos
mkdir -p "$dest"
for f in cjk_cid_sin_incrustar.pdf cjk_incrustado.pdf arabe_incrustado.pdf dos_columnas.pdf tablas.pdf arbol_ciclico.pdf \
         mediabox_raro.pdf pagina_diminuta.pdf pagina_enorme.pdf basura_con_cabecera.pdf solo_cabecera.pdf vacio.pdf \
         anidadas_rtl_emoji.docx imagen_enorme_fuentes_raras.docx muchas_secciones.docx vacio.docx graficos_tabla_grupos.pptx vacio.pptx diapositiva_pancarta.pptx \
         combinadas_graficos_hojas.xlsx hoja_esquinas.xlsx vacio.xlsx proyecto_pequeno.xml proyecto_ciclico.xml proyecto_vacio.xml proyecto.mpx proyecto_incompleto.mpx \
         cronograma.xer presupuesto.bc3 mediabox_ancho.pdf gridspan_enorme.docx pgsz_negativo.docx tabla.csv notas.md datos.json texto.txt; do
  [ -f "$tmp/a/$f" ] && cp "$tmp/a/$f" "$dest/"
done
for f in rotado_mixto.pdf cifrado_rc4_usuario_qa.pdf cifrado_aes256_usuario_qa.pdf cifrado_aes128_propietario.pdf \
         escaneado_torcido_1bit.pdf truncado_mitad.pdf xref_roto.pdf; do
  cp "$tmp/b/$f" "$dest/"
done
# Formas vectoriales sencillas (cajas, flechas, rayas, viñetas dibujadas): formas de Word nativas.
python3 pruebas/corpus/hacer_formas.py "$dest/formas_vectoriales.pdf"
# Una tabla de datos densa (rayas cada 5 filas, columnas sombreadas): tabla de Word en flujo.
python3 pruebas/corpus/hacer_tabla_densa.py "$dest/tabla_densa.pdf"
# Árabe y hebreo (orden visual de LibreOffice): orden lógico y w:bidi.
python3 pruebas/corpus/hacer_rtl.py "$dest/rtl_arabe_hebreo.pdf"
# Sin la contraseña: debe dar Err, no pánico.
cp "$dest/cifrado_aes256_usuario_qa.pdf" "$dest/cifrado_aes256_sin_contrasena.pdf"
find "$dest" -size +200k -print -delete
ls -la "$dest"
