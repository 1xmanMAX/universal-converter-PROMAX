# Banco de fidelidad (PDF → Word y otros formatos)

Instrumento para medir, de forma repetible, cuánto se parece lo que produce `ucx` al PDF original
sobre un corpus variado (oficina, formularios, gobierno ES/PE/EE. UU., artículos a una y dos
columnas, libros, diapositivas, hojas de cálculo, folletos, fichas técnicas, periódico, recibo,
CJK/árabe, páginas giradas, escaneos reales y escaneos sintéticos con su texto «verdad»).

Los PDF **no se versionan**: `corpus.tsv` lista el origen (URL, ruta del repo, generador) y la
licencia de cada uno, y `preparar_corpus.py` los descarga o genera.

## Archivos

| Archivo | Qué hace |
|---|---|
| `corpus.tsv` | Manifiesto: `id`, `categoria`, `origen`, `fuente`, `paginas` (recorte), `licencia`, `notas`. |
| `corpus_web.tsv`, `corpus_web2.tsv` | 55 y 65 PDF más de la web, para comprobar que lo ajustado con `corpus.tsv` vale en general (`--manifiesto`). El segundo se reservó para la medida final del 27-12-2026. Las fórmulas necesitan `libreoffice-math`: sin él salen en blanco y bajan la nota. |
| `preparar_corpus.py` | Descarga (curl), recorta páginas (pypdf), copia los locales, genera sintéticos y escaneos. |
| `generar_sinteticos.py` | PDF de estructura conocida: ReportLab (`sint_*`), Word/Excel/PowerPoint → LibreOffice (`lo_*`), HTML → Chrome (`cr_*`). |
| `medir.py` | Convierte con ucx, renderiza con LibreOffice, calcula métricas, resume y compara ejecuciones. |
| `palabras_perdidas.py` | Palabras del original que ni están en el texto del docx renderizado ni tienen tinta en su sitio (texto perdido de verdad), por documento. |
| `lado_a_lado.py` | PNG con original y resultado, página a página, para mirar los defectos. |
| `auditar_caracteres.py` | Compara glifo a glifo el carácter que lee ucx con pdfium y pdftotext: una línea por (fuente, código) en que discrepan. |
| `resultados/` | Ejecuciones de referencia (JSON) que conviene guardar. |

## Uso

```sh
# 0) Binario (si no existe):
cargo build --release -p ucx-cli

# 1) Corpus (78 PDF, ~100 MB; tarda ~1 min). Idempotente: solo baja/genera lo que falte.
python3 -I pruebas/fidelidad/preparar_corpus.py /ruta/banco/corpus          # --forzar, --solo id1,id2
#    Los orígenes «pdfs:» se buscan en $UCX_PDFS.

# 2) Medir (4 procesos; ~6 min el corpus entero, 185 tareas)
python3 -I pruebas/fidelidad/medir.py --corpus /ruta/banco/corpus --salida /ruta/banco/run.json
#    --ucx BIN (o $UCX) · --formatos docx,html · --solo id1,id2 · --categorias academico,formulario
#    --procesos 4 · --timeout 180 · --conservar-png · --todos-los-formatos
#    Escribe run.json, run.tsv, run.resumen.txt y deja los .docx/.pdf intermedios en run_trabajo/<id>/<formato>/

# 3) Ver resumen de una ejecución, o comparar dos (qué documentos mejoran/empeoran por métrica)
python3 -I pruebas/fidelidad/medir.py --resumen run.json
python3 -I pruebas/fidelidad/medir.py --comparar base.json nuevo.json [--umbral 0.02]

# 4) Mirar un documento (páginas más distintas por defecto) o los N peores
python3 -I pruebas/fidelidad/lado_a_lado.py run.json arxiv_resnet --paginas 1,2 --salida resnet.png
python3 -I pruebas/fidelidad/lado_a_lado.py run.json --peores 10          # → <dir de run>/lado_a_lado/
```

Ciclo típico de mejora: medir `base.json` → cambiar el código → recompilar → medir `nuevo.json`
(se puede restringir con `--solo`) → `--comparar base.json nuevo.json` → mirar con `lado_a_lado.py`
lo que empeoró.

Un fallo (ucx que se cae, se cuelga o LibreOffice que no abre el archivo) no detiene la ejecución:
queda como `ok: false` con su `error` y cuenta en la columna `fallos`.

## Formatos medidos

- **docx** en todos los documentos: es el destino principal. Se renderiza con
  `soffice --headless --convert-to pdf` (perfil privado por proceso) y se compara con el original.
- **pptx** solo en `diapositivas` (renderizado igual que docx).
- **xlsx** solo en `hoja_calculo`, `estructura` y documentos cuyas notas mencionan tablas: solo
  texto de celdas (F1) y estructura (hojas, celdas, combinadas). `--todos-los-formatos` lo amplía.
  Los números se comparan como se ven, con su formato (`3765` con `#,##0.00` es «3,765.00»; `0.12`
  con `0%`, «12%»; las fechas, con su código), no como se guardan.
- **html** en todos: texto (sin etiquetas) contra el original; no se mide lo visual.

## Métricas

Texto de referencia: `pdftotext` del original; en los escaneos sintéticos, del PDF nacido digital del
que salen (`<id>.verdad.pdf`); en los escaneos reales, de su capa de texto OCR si la tienen (es
aproximada); si no hay texto, las métricas de texto quedan vacías. Texto del resultado: `pdftotext`
del PDF renderizado por LibreOffice. Ambos se normalizan (NFKC, sin guiones de corte, espacios únicos).

| Métrica | Definición | Mejor |
|---|---|---|
| `paginas_orig/res`, `pág=` | Páginas del original y del resultado renderizado; `pág=` es la fracción de documentos con el mismo número. | igual |
| `cer` | Distancia de Levenshtein entre caracteres / longitud de la referencia (tope 1). Mide texto perdido, cambiado y desordenado. | 0 |
| `wer` | Lo mismo sobre secuencias de palabras: es la medida de **orden de lectura** con penalización por faltas. | 0 |
| `f1`, `prec`, `rec` | F1 de la bolsa de palabras (sin orden): `rec` baja = texto perdido (p. ej. OCR que falta, texto convertido en imagen); `prec` baja = texto duplicado o basura. | 1 |
| `tau` | τ de Kendall de las posiciones de las palabras que aparecen una sola vez en ambos textos: 1 = mismo orden, 0 = sin relación, −1 = invertido. | 1 |
| `ssim` | SSIM (ventana 7×7) entre páginas renderizadas a 50 ppp en gris y desenfocadas (σ 1,5), redimensionando el resultado al tamaño del original; página que falta = 0. | 1 |
| `tinta_iou` | IoU de las zonas «con tinta» (gris < 215, dilatadas 3×3) por página: es más sensible que el SSIM a bloques que se mueven, desaparecen o se desbordan. `tinta_por_pagina` en el JSON. | 1 |
| `misma_pag` | De las palabras únicas presentes en ambos, fracción que cae en la misma página (detecta desbordes y corrimientos de página). | 1 |
| `desplaz_pt` | Distancia media (puntos) entre el centro de cada palabra única en el original y en el resultado, entre las que están en la misma página (`pdftotext -bbox-layout`). | 0 |
| `paginas_tam_distinto` | Páginas cuyo tamaño/orientación no coincide. | 0 |
| `puntuacion` | 0–100: media de 1−cer, f1, max(tau,0), tinta_iou y min/max de páginas (lo que exista). Sirve para ordenar, no para concluir. | 100 |
| `t_conv`, `t_render` | Segundos de ucx y de LibreOffice. | — |

**Estructura del DOCX** (`estructura` en el JSON): párrafos (`w:p`), tablas (`w:tbl`) y filas, imágenes
(`pic:pic`) frente a `imagenes_orig` (`pdfimages -list` del original), formas nativas (`wps:wsp`,
`v:shape`), cuadros de texto, marcos (`w:framePr`), elementos de lista (`w:numPr`), ecuaciones
(`m:oMath`), secciones, notas al pie, anclas/en línea, y las hojas en **modo exacto**: se ejecuta ucx
con `UCX_DEPURAR=1` y se cuentan las hojas con «hoja N: EXACTA» o «hoja N: formulario» en stderr
(`hojas_exactas`, `exactas%` en el resumen) y las que terminaron en flujo «con riesgo».

## Notas

- Todo PDF descargado se trata como dato no confiable: los scripts se ejecutan con `python3 -I` y viven
  fuera de la carpeta del corpus.
- Las métricas dependen de las fuentes instaladas y de la versión de LibreOffice; compara solo
  ejecuciones hechas en la misma máquina.
- Las métricas visuales comparan contra el PDF de entrada (también en los escaneos).
