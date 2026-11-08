# Calidad: corpus, robustez y rendimiento

Informe de QA del conversor (noviembre de 2026). Resume **cómo** se probó, **con qué archivos**, los
**resultados** (aciertos por conversión, rendimiento) y la **lista de fallos** ordenada por gravedad,
cada uno con su reproducción mínima. Los números son de la CLI `ucx` en versión `release` en una
máquina de 4 núcleos y 15 GB, Linux.

## 1. Método

| Pieza | Dónde | Qué hace |
|---|---|---|
| Corpus sintético | [`pruebas/corpus/hacer_corpus.py`](../pruebas/corpus/hacer_corpus.py) | Genera los casos límite (ver §2) con reportlab, pypdf, python-docx, python-pptx y openpyxl. |
| Archivos fijos | [`pruebas/corpus/fijos/`](../pruebas/corpus/fijos) ([`hacer_fijos.sh`](../pruebas/corpus/hacer_fijos.sh)) | 44 archivos pequeños (≤ 200 KB, todos sintéticos) que van en el repositorio. |
| Arnés del corpus | [`crates/ucx/tests/corpus.rs`](../crates/ucx/tests/corpus.rs) (`#[ignore]`, `UCX_CORPUS`) | Cada archivo a **cada** destino de `ucx::destinos_de`, con la CLI en un proceso aparte: tiempo límite (30 s, se mata el proceso), pánico (código 101 o «panicked at»), aborto por señal, memoria pico (`VmHWM` de `/proc`), tamaño de la salida. Modo `UCX_MODO=hilo`: `ucx::convertir` en un hilo con `catch_unwind`. Escribe un TSV. |
| Validación de salidas | [`pruebas/corpus/validar.py`](../pruebas/corpus/validar.py) | PDF con `pdfinfo`; DOCX/XLSX/PPTX con python-docx/openpyxl/python-pptx; HTML con `html.parser` (cierres huérfanos); SVG/XML con `xml.etree`; PNG con Pillow (y cada PNG de un ZIP); CSV/MD/TXT como UTF-8. Además, una muestra de 42 salidas Office se abrió con `soffice --headless --convert-to pdf`. |
| Robustez rápida | [`crates/ucx/tests/robustez.rs`](../crates/ucx/tests/robustez.rs) | Siempre: los fijos a todos sus destinos y 1 156 variantes rotas a PDF y texto; ningún pánico ni cuelgue (≈ 15 s en release). |
| Fuzz | `robustez.rs::fuzz_truncar_y_voltear` (`#[ignore]`) | Por archivo: truncado en N sitios, N variantes con 1–16 bytes cambiados y, en los ZIP de Office, partes XML truncadas, vaciadas, con bytes rotos o con **atributos numéricos cambiados por −1, 0, 99999999999, 1e309, NaN o vacío**, reempaquetadas. Cada variante a todos los destinos con la CLI en un proceso (se puede matar). `UCX_FUZZ_GUARDAR` guarda cada entrada que falla. |
| Fallos conocidos | [`crates/ucx/tests/conocidos.rs`](../crates/ucx/tests/conocidos.rs) | Una prueba `#[ignore]` por fallo (B1–B7); hoy **las 7 fallan**, como debe ser. Quien arregle uno quita su `#[ignore]` y su nombre de `CONOCIDOS` en `robustez.rs`. |
| Fidelidad del texto | [`pruebas/corpus/comparar_texto.py`](../pruebas/corpus/comparar_texto.py) | Bolsa de palabras de `ucx a.pdf a.txt` frente a `pdftotext`. |
| Resumen | [`pruebas/corpus/resumen.py`](../pruebas/corpus/resumen.py) | Del TSV a las tablas de este documento. |

Cómo repetirlo:

```sh
export CARGO_TARGET_DIR=$PWD/target/agente-qa
cargo build --release -p ucx-cli
cargo test --release -p ucx --test robustez                  # rápida (también en `cargo test`)
cargo test --release -p ucx --test conocidos -- --ignored    # B1–B7: hoy fallan las 7

# Corpus completo (fuera del repositorio):
C=/ruta/corpus; mkdir -p $C/sintetico
pruebas/corpus/descargar.sh $C                               # PDF y Office públicos (ver §2)
python3 pruebas/corpus/hacer_corpus.py $C/sintetico --fuentes $C/fuentes --pdf-base $C/pdf/arxiv_attention.pdf
UCX_CORPUS=$C UCX_RESULTADOS=$C/../resultados.tsv UCX_HILOS=3 \
  cargo test --release -p ucx --test corpus -- --ignored --nocapture
python3 -I pruebas/corpus/resumen.py $C/../resultados.tsv

# Fuzz (≈ 10 min por 64 archivos):
UCX_FUZZ_DIR=/ruta/semillas UCX_FUZZ_GUARDAR=/tmp/graves UCX_FUZZ_TSV=/tmp/fuzz.tsv \
  cargo test --release -p ucx --test robustez fuzz -- --ignored --nocapture
```

## 2. Corpus

**131 archivos, 44 MB** (fuera del repositorio), **1 088 conversiones** en la pasada completa.

| Grupo | Archivos | Qué cubre |
|---|---:|---|
| arXiv | 5 | Artículos a dos columnas con fórmulas, figuras y tablas: *Attention*, ResNet, BERT, GPT-3 (75 págs.), uno con chino. |
| IRS | 6 | Formularios del gobierno de EE. UU. (1040, W-4, W-9, Schedule C) y publicaciones largas (p17: 142 págs.; i1040gi: 126 págs.). |
| pdf.js | 21 | Casos raros de la batería de Mozilla: CJK sin incrustar (EUC-JP, Shift-JIS, JIS7), árabe CID TrueType, texto vertical, `/Rotate`, DeviceN, patrones, transparencias, tamaños de página distintos. |
| py-pdf/sample-files | 23 | PDF/A, LibreOffice, Google Docs, pdfkit, LaTeX (con índice, multicolumna), formularios, adjuntos, anotaciones, CMYK, escala de grises, imagen en línea, árabe (*habibi*), metadatos ilegibles, cifrado con contraseña desconocida. |
| Apache POI y python-docx | 27 | Word (tablas anidadas, listas numeradas complejas, encabezados y pies, dibujos, documento incrustado), PowerPoint (gráficos de barras y tarta, SmartArt, tablas, formas, temas), Excel (fórmulas, gráficos, tablas, comentarios) y **XLS 97-2003**. |
| Sintéticos | 48 | Ver abajo. |

Los sintéticos (`hacer_corpus.py`): PDF de 500 páginas, página de 14 400 × 14 400 pt (la mayor
permitida) y de 3 × 3 pt, dos columnas, tablas con y sin rejilla, CJK sin incrustar (fuentes CID de
Adobe: chino, japonés, coreano), CJK y árabe **incrustados** (ZCOOL XiaoWei y Amiri, OFL), páginas con
`/Rotate 90` y mezcladas 0/90/180/270, **cifrados** RC4-128 y AES-256 con contraseña de usuario y
AES-128 solo de propietario, **escaneados** sin capa de texto (gris y 1 bit torcido), truncados, con
`xref` roto, basura tras la cabecera, solo cabecera, vacío, árbol de páginas cíclico con `/Count`
mentiroso, `MediaBox` degenerado; DOCX con tablas anidadas a 4 niveles y celdas combinadas, RTL
(árabe, hebreo), emoji, 60 secciones alternando orientación, márgenes y columnas, 1 500 párrafos,
imagen de 6000 × 4000 más ancha que la página, letra de 0,5 y 400 pt; PPTX con 4 gráficos, tabla
combinada, 30 formas giradas en grupo, cuadro fuera de la diapositiva, 250 diapositivas con notas,
diapositiva de 56 × 1 pulgadas; XLSX de **100 000 filas**, celdas combinadas, gráficos, 42 hojas,
nombre de hoja con emoji, celda de 32 000 caracteres, `#DIV/0!`, columna de 0,1 de ancho, fila de
400 pt, y una hoja con celdas en XFD1 y A1048576; MS Project XML (25 y 3 000 tareas, con
predecesoras inexistentes, cíclico, vacío), MPX, XER, BC3, CSV, Markdown con `<script>`, JSON y texto.

## 3. Resultados

### 3.1 Tasa de aciertos

«Bien» = la conversión terminó y la salida la abre la herramienta de validación. «Err» = el
conversor devolvió `Err` (en este corpus, **casi siempre lo correcto**: PDF vacíos, truncados sin
remedio —poppler tampoco los abre—, cifrados sin la contraseña, cronogramas sin tareas, MPX/MPP sin
Java). Ninguna conversión del corpus real entró en pánico.

| Origen | Conversiones | Bien | Err | Pánico / tiempo / inválida | % bien |
|---|---:|---:|---:|---:|---:|
| PDF | 711 | 661 | 47 | 3 | 93 % |
| DOCX | 136 | 136 | 0 | 0 | 100 % |
| PPTX | 77 | 77 | 0 | 0 | 100 % |
| XLSX | 99 | 90 | 0 | 9 | 91 % |
| XLS | 18 | 18 | 0 | 0 | 100 % |
| MS Project XML | 24 | 19 | 5 | 0 | 79 % |
| MPX / XER | 18 | 10 | 8 | 0 | 56 % |
| CSV, MD, JSON, TXT | 5 | 5 | 0 | 0 | 100 % |
| **Todas** | **1 088** | **1 016** | **60** | **12** | **93 %** |

Por destino, con origen PDF (79 archivos): DOCX, XLSX, PPTX, HTML, MD, TXT, SVG y PDF 94 % cada uno
(los 5 PDF ilegibles de §2); PNG 87 % (además, B4 y la página enorme). Con origen XLSX, todas las
pérdidas son de `hoja_esquinas.xlsx` (B1) en los 8 destinos que no son XLSX, más un tiempo agotado
de 100 000 filas → PNG por carga de la máquina (47 s a solas). Los 3 casos «tiempo» de PDF → PNG
(`muchas_paginas`, `irs_p17`) fueron por carga: a solas tardan 13 s y 6 s.

Otros resultados:

* **Fuzz**: 18 840 conversiones de variantes rotas de 64 archivos reales y 13 413 de los fijos.
  **Ninguna de PDF** dio pánico ni se colgó (hayro aguanta bien); todos los graves salieron de
  Word (B2, B3, B7, B8) y de un bit cambiado en un XLSX (B8).
* **LibreOffice** abrió las 42 salidas DOCX/XLSX/PPTX de la muestra (PDF reales, CJK, árabe,
  girados, escaneados, formularios, tablas anidadas, gráficos).
* **Texto frente a `pdftotext`** (cobertura de palabras de poppler en la salida de ucx): 95–100 %
  en arXiv, IRS, LaTeX, LibreOffice, Google Docs y PDF/A. El árabe y el CJK de ucx son *mejores* que
  los de poppler (orden lógico; poppler da el árabe al revés y no lee el CID sin su paquete de
  idioma). Malas: páginas giradas (**B5**: 0 % con `/Rotate 90`), `pdfjs_TAMReview` (45 %, pero
  el PDF no trae ToUnicode y poppler también saca basura) y `pypdf_habibi` (B10).

### 3.2 Rendimiento

A solas (mejor de dos), memoria pico del proceso:

| Conversión | Archivo | Páginas | Tiempo | Páginas/s | Memoria |
|---|---|---:|---:|---:|---:|
| PDF → DOCX | arxiv_attention.pdf | 15 | 0,23 s | 66 | 61 MB |
| PDF → DOCX | arxiv_gpt3.pdf | 75 | 0,85 s | 89 | 270 MB |
| PDF → DOCX | irs_p17.pdf | 142 | 1,00 s | 142 | 194 MB |
| PDF → DOCX | irs_i1040gi.pdf | 126 | 1,21 s | 105 | 250 MB |
| PDF → DOCX | GeoTopo.pdf (LaTeX) | 117 | 0,99 s | 118 | 152 MB |
| PDF → DOCX | muchas_paginas.pdf | 500 | 1,01 s | 494 | 67 MB |
| DOCX → PDF | docx_largo.docx | 241 | 0,38 s | 634 | 49 MB |
| DOCX → PDF | gpt3 (DOCX salido de PDF) | 99 | 1,43 s | 69 | 266 MB |
| DOCX → PDF | p17 (DOCX salido de PDF) | 386 | 1,34 s | 287 | 318 MB |
| XLSX → PDF | hoja_100k_filas.xlsx | 2 174 | 3,95 s | 550 | 115 MB |
| XLSX → PDF | poi_formulas.xlsx | 114 | 0,08 s | 1 503 | 13 MB |
| PPTX → PDF | muchas_diapositivas.pptx | 250 | 0,10 s | 2 392 | 14 MB |
| PDF → PDF | arxiv_gpt3.pdf | 75 | 1,81 s | 41 | 303 MB |
| PDF → PNG (150 ppp) | irs_p17.pdf | 142 | 6,04 s | 24 | 349 MB |

En la pasada completa (3 conversiones a la vez, con el fuzz al lado): PDF → DOCX 36 págs./s
(1 167 págs. en 32 s), DOCX → PDF 179 págs./s, XLSX → PDF 172 págs./s.

**Nada pasa de 2 s por página** salvo la página de 200 × 200 pulgadas a PNG (21 s y **3,5 GB**, ver
B2). Lo más pesado en memoria: XLSX de 100 000 filas → DOCX (600 MB) y → PNG (todas las páginas en
memoria: un ZIP de 594 MB, ver B9).

## 4. Fallos, por prioridad

Las líneas son las del árbol al terminar este informe. Las reproducciones mínimas están en
`pruebas/corpus/fijos/` (las genera `hacer_corpus.py`).

### P0: cuelgues, abortos y pánicos

**B1. Hoja con celdas en las esquinas: cuelgue y varios GB de memoria (XLSX → todo salvo XLSX).**
`hoja_esquinas.xlsx` (4,8 KB: solo `XFD1` y `A1048576`, como un archivo real con una celda con formato
perdida al final). El rango usado es la hoja entera (16 384 × 1 048 576) y se recorre celda a celda:
* `crates/ucx/src/hojas_calculo.rs:391-392` (`paginar`): una página por cada tira de columnas × tira
  de filas, también las vacías (≈ 34 millones de páginas) → PDF, PNG, SVG, DOCX, MD, TXT no acaban.
* `hojas_calculo.rs:1227` y siguientes (`tabla_html`): `0..=uf × 0..=uc` → HTML: 2 GB en 30 s.
* `hojas_calculo.rs:1071-1072` (`a_csv`): un `Vec<String>` de 16 384 por cada uno de 1 048 576
  renglones → CSV: 3,1 GB en 30 s; en el fuzz, el núcleo mató el proceso por memoria (SIGKILL).

```sh
ucx pruebas/corpus/fijos/hoja_esquinas.xlsx /tmp/a.pdf     # no termina (también .csv .html .txt)
```
Arreglo sugerido: paginar solo las tiras con contenido (como Excel, que no imprime páginas en
blanco) o el área de impresión; en HTML/CSV, recorrer las filas que existen y recortar columnas
vacías finales; un tope de páginas y de celdas con `Err` claro.

**B2. Pánico en el rasterizador con páginas o figuras muy grandes (→ PNG, y PDF → DOCX).**
`thread 'main' panicked at vello_common-0.3.0/src/util.rs:237:59: called Option::unwrap() on a None value`
(desbordamiento de `u16` de las teselas). Llega por `crates/ucx-pdf/src/rasterizar.rs:25`
(`pdf_a_png`), que no limita el tamaño en píxeles, desde:
* PDF → PNG con un `MediaBox` ancho: `mediabox_ancho.pdf` (300 bytes, 200 000 × 50 pt).
* DOCX → PNG con `w:pgSz w:w="99999999999"`.
* PDF → DOCX: las figuras vectoriales se rasterizan a 200 ppp (`crates/ucx-ooxml/src/docx.rs:375`
  → `rasterizar.rs:32` `elementos_a_png`); una figura de más de ~23 000 pt de lado entra en pánico.
* Sin pánico pero igual de malo: `pagina_enorme.pdf` (14 400 pt, legal) → PNG reserva **3,5 GB** y
  tarda 21 s (900 Mpx; Pillow lo rechaza como «bomba de descompresión»).

```sh
ucx pruebas/corpus/fijos/mediabox_ancho.pdf /tmp/a.png     # pánico (código 101)
```
Arreglo sugerido: en `pdf_a_png` y `elementos_a_png`, reducir la escala para que ningún lado pase
de, p. ej., 16 384 px (y el área de ~100 Mpx), y comprobar que el tamaño es finito y positivo.

**B3. `w:gridSpan` enorme en una celda de Word: aborto por memoria (todo destino desde DOCX).**
`memory allocation of 400000000000 bytes failed` (SIGABRT, no se puede atrapar con `catch_unwind`);
con `w:gridSpan="4000000000"` el proceso crece hasta que el núcleo lo mata. En
`vendor/pixpin-office/src/docx/bloques.rs:1689` (`tramo_de`) el valor se lee como `usize` sin
límite; `bloques.rs:1368-1374` suma los tramos y hace `rejilla.extend(repeat_n(resto, falta))`.
`rejilla_antes`/`rejilla_despues` (`w:gridBefore`/`w:gridAfter`) tienen el mismo riesgo.
(PowerPoint, `pptx/mod.rs:556`, no se cae con valores enormes.)

```sh
ucx pruebas/corpus/fijos/gridspan_enorme.docx /tmp/a.pdf   # aborta
```
Arreglo sugerido: limitar el tramo a 63 (máximo de Word) o a las columnas que quedan en la rejilla.

**B7. Página de Word de ancho negativo: pánico en el análisis (DOCX → TXT, MD, XLSX; PPTX igual).**
`panicked at core/src/num/f32.rs:1565:9: min > max, or either was NaN. min = 0.0, max = -0.020000001`
en `crates/ucx-pdf/src/analisis.rs:990`: `x0.clamp(0.0, p.ancho * 0.4)` con `p.ancho < 0`.
Reproducción: `pgsz_negativo.docx` (`<w:pgSz w:w="-1" w:h="15840"/>`).

```sh
ucx pruebas/corpus/fijos/pgsz_negativo.docx /tmp/a.txt     # pánico (código 101)
```
Arreglo sugerido: en el lector de Word, tamaños de página (y márgenes) finitos y ≥ 1 pt; en el
análisis, `clamp(0.0, (p.ancho * 0.4).max(0.0))`.

### P1: resultados equivocados

**B5. Se pierde el texto de las páginas giradas (PDF → TXT, MD, DOCX, XLSX, HTML que refluye).**
`rotado_90.pdf` (4 páginas de *Attention* con `/Rotate 90`): `pdftotext` saca 1 783 palabras, ucx
**8** (solo el sello lateral de arXiv, que tras el giro queda horizontal). `rotado_mixto.pdf`
(0/90/180/270): 24 %. El PDF → PDF sí las conserva. Causa: el lector aplica el giro de la página
(`initial_transform(true)`) y el texto girado va en un `Elemento::Grupo`, y
`crates/ucx-pdf/src/analisis.rs:180-186` manda todo grupo que no sea solo traslación a `dibujos`:
en DOCX sale como imagen y en texto/Markdown/XLSX desaparece.
Arreglo sugerido: si todo el texto de una página está girado el mismo múltiplo de 90°, analizarla
sin el giro (o desgirar el grupo) y poner la página en apaisado; en todo caso, no tirar el texto de
los grupos girados en las salidas de texto.

**B4. PDF → PNG no usa la contraseña.** `convertir.rs:270`: si el origen es PDF y no hay páginas
elegidas, pasa los bytes tal cual a `pdf_a_png`, que no recibe `Opciones::contrasena`. Los demás
destinos (DOCX, PDF, SVG...) sí la usan.

```sh
ucx pruebas/corpus/fijos/cifrado_aes256_usuario_qa.pdf /tmp/a.png --contrasena qa
# ✘ no se pudo escribir: PDF no válido: Decryption(PasswordProtected)
```

**B8. Amplificación de páginas: un solo número absurdo multiplica las páginas por miles.**
Del fuzz: `w:sz` de un estilo a `99999999999` (letra de 50 000 millones de puntos) → 45 295
páginas (`vendor/pixpin-office/src/docx/estilos.rs:104`, sin límite); otros atributos de estilos
dan 31 808 páginas desde 20 (PNG: 150 s, 327 MB); un bit cambiado en `poi_formulas.xlsx` → 15 154
páginas desde 114. No es un cuelgue, pero sirve para tumbar un servicio con un archivo de pocos KB.
Arreglo sugerido: limitar tamaños de letra (Word: 1 638 pt), interlineados y espacios a valores
de Office, y un tope de páginas por conversión configurable en `Opciones`.

**B11. PDF → DOCX infla las páginas.** Ida y vuelta PDF → DOCX → PDF con el propio ucx: `irs_p17`
142 → **386** páginas, `arxiv_gpt3` 75 → 99; en LibreOffice: `pdfjs_TAMReview` 23 → 52,
`irs_fw4` 5 → 10, `irs_f1040` 2 → 4, `arxiv_attention` 15 → 19. El texto está entero, pero el
documento ya no «se ve igual». Para revisar en `crates/ucx-ooxml/src/docx.rs` (espaciados y alturas
exactas que no caben, o saltos de página de más).

### P2: menores

* **B6.** `destinos_de` (`convertir.rs:59`) anuncia BC3 → MSPDI (`xml`), pero `convertir` no tiene
  ese camino: `ucx presupuesto.bc3 a.mspdi` → «no se puede convertir de bc3 a xml».
* **B9.** PDF/Office de varias páginas → PNG devuelve un **ZIP** con nombre `.png`
  (`convertir.rs:275`); con 2 174 páginas, 594 MB todos en memoria. Mejor avisar (o pedir `.zip`) y
  escribir las páginas según se rasterizan.
* **B10.** Glifos sin Unicode salen como U+FFFD en TXT/MD/DOCX (`pypdf_habibi.pdf`:
  «habibi�����»; `pdfjs_TAMReview.pdf`: páginas enteras de �). Mejor omitirlos o intentar el nombre
  del glifo.
* **B12.** En la rama PNG, un PDF ilegible o cifrado da «no se pudo **escribir**: PDF no válido»
  (`convertir.rs:270-271`, `map_err(Error::Escritura)`); debería ser `Error::Lectura`.
* **B13.** Un MPX sin registros 60/61 da un mensaje que mezcla dos errores
  («El MPX no dice qué campos traen las tareas (registros 60/61) (Falta MPXJ ...)») y sugiere
  instalar Java aunque el problema es el archivo.
* Un PDF truncado a la mitad (`truncado_mitad.pdf` del corpus grande) no se recupera; poppler
  tampoco, así que no se cuenta como fallo.

## 5. Notas para quien siga

* La prueba rápida no ejecuta los archivos de `CONOCIDOS` (`robustez.rs`): un cuelgue en un hilo
  no se puede parar y B1/B3 agotan la memoria de la máquina. Al arreglar un fallo, quitarlo de
  `CONOCIDOS` y el `#[ignore]` de su prueba en `conocidos.rs`.
* El corpus descargado no va al repositorio: las fuentes están en `pruebas/corpus/descargar.sh`.
* Para ver la línea exacta de un pánico de la CLI: `strip = true` en `release` quita los
  símbolos; un perfil con `inherits = "release"`, `strip = false` y
  `debug = "line-tables-only"` y `RUST_BACKTRACE=1` da la traza completa.
