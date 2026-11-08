# Investigación: cómo lo hacen los mejores (y qué se aplicó aquí)

Revisión de los proyectos libres de referencia para cada conversión (noviembre de 2026), con lo
que se tomó de cada uno. Lo marcado *[a revisar]* puede haber cambiado desde entonces.

## 1. PDF → Word

**[pdf2docx](https://github.com/ArtifexSoftware/pdf2docx)** (PyMuPDF + python-docx) es el término
medio práctico entre fidelidad y edición:

1. Limpia bloques y formas de la página.
2. Parte la página en **secciones** (franjas horizontales de 1 o 2 columnas).
3. En cada columna busca primero tablas con líneas (bordes y sombreados), luego tablas sin líneas
   (alineación del texto), después párrafos y por último el espacio vertical.
4. Jerarquía Page → Section → Column → Block → Line → Span → Char. Una línea fina bajo un texto es
   subrayado, no una forma.

Parámetros reales (`converter.py`): `min_section_height=20`, `connected_border_tolerance=0.5`,
`max_border_width=6`, `float_image_ignorable_gap=5`, `max_line_spacing_ratio=1.5`,
`line_overlap_threshold=0.9`, `line_separate_threshold=5`, `new_paragraph_free_space_ratio=0.85`,
alineación con tolerancias de 1/1/2 pt.

Otros enfoques:

* **Docling** (IBM, MIT), **Marker**, **MinerU**: modelos de maquetación (DocLayNet, VLM) y OCR.
  Buscan la semántica (Markdown/JSON), no la fidelidad visual.
* **LibreOffice** (`--infilter=writer_pdf_import`): un marco absoluto por renglón. Idéntico a la
  vista y casi imposible de editar.
* **Adobe / ABBYY**: híbrido; el flujo donde se puede y cuadros anclados donde no.

**Aplicado** (`crates/ucx-pdf/src/analisis.rs`, `crates/ucx-ooxml/src/docx.rs`):

* Franjas con su número de columnas → secciones de Word con `w:cols` de anchos desiguales, y saltos
  de columna donde cambia de columna el original.
* Columnas de texto corrido frente a formularios: si los renglones llenan la columna es texto; si
  comparten línea base de una columna a otra es una tabla sin líneas o una línea con tabulaciones.
* Párrafo nuevo por hueco vertical (> 1,3 × el interlineado típico), cambio de letra, renglón corto
  seguido de otro a la izquierda, sangría de primera línea o rótulo de lista.
* Medidas en Word: `w:spacing before` + `line` exacto, `w:ind` izquierda / primera línea / francesa /
  derecha, `w:tabs`, `w:jc`, `w:shd`. Listas como numeración de Word (`numbering.xml`) con su
  formato y su valor inicial.
* Dos modos: flujo (editable) y exacto (marcos `w:framePr` y tablas flotantes `w:tblpPr`).
* **Mejoras propias**: el escritor lleva el cursor real de Word para que un solapamiento no se
  acumule; el **interletrado de cada tramo** se calcula para que mida lo que medía en el original
  con la letra sustituta (no en renglones justificados, cuyo ancho ya incluye el estiramiento);
  superíndices y subíndices se pegan a su renglón; sin `compatibilityMode 15` (cambia cómo se
  parten los renglones respecto a Word 2010).

## 2. Tablas

**[pdfplumber](https://github.com/jsvine/pdfplumber)**: bordes de líneas y rectángulos → *snap*
(3 pt) → *join* (3 pt) → descartar < 3 pt → cruces (3 pt) → celdas = rectángulos mínimos con las
cuatro esquinas en cruces → tablas = celdas contiguas. Estrategia «text» con
`min_words_vertical=3`.

**[Camelot](https://github.com/camelot-dev/camelot)**: «lattice» rasteriza y busca líneas con
morfología de OpenCV; «stream» sigue a Nurminen (filas por línea base, columnas por huecos).
**[Tabula](https://github.com/tabulapdf/tabula-java)**: lo mismo con «spreadsheet» y «basic».

**Aplicado**: lattice *vectorial* (sin rasterizar: los segmentos salen del propio PDF, y los
rectángulos rellenos de menos de 2 pt cuentan como líneas), con las tolerancias de pdfplumber,
celdas combinadas donde falta la línea interior (→ `gridSpan`/`vMerge` y `mergeCells`), fondos de
celda por los rellenos que las cubren, y stream con ≥ 3 filas y columnas casi llenas.

## 3. PDF → HTML

**[pdf2htmlEX](https://github.com/pdf2htmlEX/pdf2htmlEX)** (GPLv3): fuentes incrustadas como WOFF,
fondo vectorial y capa de texto absoluta con `transform: matrix()`, espaciado de letras y palabras
exacto, CSS deduplicado.

**Aplicado** (`crates/ucx-html/src/exacto.rs`): cada página es un SVG con texto real en su línea
base, `textLength` + `lengthAdjust` para el ancho exacto, letras incrustadas en subconjunto (un
subconjuntador TrueType propio), imágenes una sola vez, enlaces. Y un modo que refluye.

## 4. PDF → PowerPoint y Excel

No hay herramienta libre de referencia: LibreOffice importa a Impress con un cuadro por renglón;
otras pegan una imagen por diapositiva.

**Aplicado**: diapositiva del tamaño de la página (1 pt = 12 700 EMU); un cuadro de texto por grupo
de renglones con `a:br` donde se partía y `spc` para el ancho exacto, `custGeom` para los trazos,
`p:pic` con recorte. En Excel, la rejilla de todas las tablas de una página se une para que los
anchos sean proporcionales; números, monedas, porcentajes y fechas pasan a valores con un formato
que reproduce su aspecto.

## 5. El ecosistema Rust (2026)

| Para qué | Elegido | Por qué |
|---|---|---|
| Leer PDF | **hayro** (MIT/Apache) | Rust puro, intérprete completo con `Device`, decodificadores JPX/JBIG2/CCITT, cifrado; corre en Android/iOS/WASM sin binarios. Parcheado (`vendor/hayro-font`) para dar nombre y descriptor de toda fuente. |
| Escribir PDF | **krilla** (MIT/Apache) | Subconjuntos de letra, `ToUnicode`, degradados, enlaces, metadatos. |
| Medir letras | **ttf-parser** | Sin asignaciones, rápido; el mismo que usa PixPin. |
| Leer Office | **pixpin-office / pixpin-hojas** | Ya maquetan como Office y están probados en PixPin. |
| Escribir OOXML | a mano | Control total de cada medida; sin plantillas. |

Descartados: **MuPDF** y **oxidize-pdf** (AGPL); **pdfium-render** (obliga a distribuir un binario
por plataforma; queda como posible motor alternativo); **pdf_oxide** (licencia confusa *[a revisar]*).

## 6. MS Project `.mpp`

Contenedor OLE2 con carpetas por versión (`114` = Project 2010+, `112` = 2007, `19` = 2000–2003) y,
por tabla (`TBkndTask`, `TBkndRsc`…), `FixedMeta/FixedData` y `VarMeta/Var2Data`, con posiciones
que cambian por versión. **[MPXJ](https://github.com/joniles/mpxj)** (LGPL-2.1) es el único lector
libre completo; no hay ninguno en Rust. **Aplicado**: MPXJ como proceso aparte (no contamina la
licencia), lectores propios de MSPDI, MPX y XER, y una ficha del `.mpp` (título, autor, versión)
sin Java.

## 7. Multiplataforma

**Tauri 2** (Windows, macOS, Linux, iOS, Android; WebView del sistema, binarios pequeños) para la
app; la vista previa del HTML convertido es directa. Para integrarlo en apps nativas, una ABI en C
(+ JNI para Android, *modulemap* para Swift). Alternativas consideradas: Flutter +
flutter_rust_bridge (más interfaz nativa, más peso), Slint (GPL para escritorio), Dioxus (móvil aún
verde), UniFFI (buena opción futura para generar Kotlin/Swift automáticamente).
