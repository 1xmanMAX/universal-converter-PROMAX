# Los formatos de PixPin / PinDesk (Android) y dónde están en el conversor

Inventario del repositorio `PIXPIN_PRO_ANDROID` (Kotlin + Rust) hecho para este proyecto: qué
formatos abre o exporta la app, dónde está su código y qué se trajo aquí. Rutas de Kotlin bajo
`app/src/main/java/com/forge/pixpin/`.

El enrutador de la app es `guardados/ModoDePaso.kt` (`visorPara()`: PDF, OFFICE, EPUB, HTML, HOJA,
PLANO, MODELO_3D, OBRA, MARKDOWN, TEXTO, IMAGEN, VIDEO).

| Formato | En PixPin | Cómo | En el conversor |
|---|---|---|---|
| PDF (ver) | `motor/PdfDoc.kt`, `pdf/LectorPdfActivity.kt` | `PdfRenderer` de Android | `ucx-pdf::leer` (hayro, Rust puro) |
| PDF (vectorial) | `motor/PlanoDePdf.kt` (1828 l.), `PdfLectura.kt` | intérprete propio de Kotlin | `ucx-pdf::leer` + `analisis` |
| PDF → HTML | `motor/PdfAHtml.kt` | párrafos que refluyen | `ucx-html::documento_a_html` (y el exacto) |
| PDF (escribir) | `motor/PdfEscritura.kt`, `LetrasDelPdf.kt` | escritor propio, subconjuntos | `ucx-pdf::escribir` (krilla) |
| DOCX, PPTX (ver) | `herramientas/pixpin-office-android` (Rust, JNI) → PXOF → `office/PintorOffice.kt` | maquetación página a página | **traído tal cual**: `vendor/pixpin-office` |
| DOCX → HTML | `motor/DocxAHtml.kt` | HTML reflujado | `ucx-html` (por el documento analizado) |
| DOCX (escribir) | `motormd/ExportarDocx.kt` (desde Markdown) | OOXML a mano | `ucx-ooxml::docx` (desde cualquier documento) |
| XLSX, XLS (ver) | `pixpin-hojas` (Rust, JNI) → PXHJ → `excel/VistaHoja.kt` | rejilla como Excel | **traído tal cual**: `vendor/pixpin-hojas`; `ucx::hojas_calculo` |
| ODS, CSV (importar) | `motor/ImportarHojas.kt` | a tabla con fórmulas | CSV → HTML/XLSX |
| XLSX (escribir) | `ia/Xlsx.kt` (mínimo) | una hoja | `ucx-ooxml::xlsx` (estilos, combinaciones, formatos) |
| EPUB | `motor/EpubAHtml.kt` | capítulos a un HTML | `ucx-html::epub_a_html` |
| Markdown | `motormd/Markdown.kt`, `MarkdownHtml.kt` | HTML | `ucx-html::markdown_a_html` (GFM) |
| SVG (escribir) | `motor/DrawSvg.kt`, `PlanoSvg.kt` | escena → SVG | `ucx-html::hojas_a_svg`, `excalidraw_a_svg` |
| `.excalidraw` | `motor/ExcalidrawStore.kt`, `Scene.kt`, `Element.kt` | lienzos de dibujo | `ucx-html::excalidraw_a_svg` |
| `.pixpin` / `.pindesk` | `motor/PaquetePixpin.kt`; `docs/formato-pixpin.md` | ZIP del proyecto | `ucx-html::pixpin_a_html` |
| Página web de un proyecto | `motor/ExportarHtml.kt` (2380 l.), `ExportarProyectoWeb.kt` | un solo HTML con visor | `ucx-html::pixpin_a_html` (lienzos, notas, tablas con fórmulas, chat, PDF) |
| MPP, MPT, MPX | `motor/CronogramaMpp.kt` → `librerias/lector-project` | lector propio de Rust (JNI) | **traído tal cual**: `vendor/lector-project` (`ucx-proyecto::lector`), sin Java; MPXJ solo de reserva |
| MSPDI (`.xml`), XER | `motor/CronogramaDeObra.kt` | lectores propios | MSPDI con `lector-project` (el portado `mspdi` de reserva); XER con el portado `xer` (`lector-project` de reserva) |
| Cronograma → HTML | `CronogramaDeObra.html` vía `guardados/ObraAPagina.kt` | tabla + Gantt | `ucx-proyecto::a_html` y Gantt imprimible `a_hojas` |
| BC3 (FIEBDC-3) | `motor/Presupuesto.kt` | presupuesto y valorizaciones | `ucx-proyecto::bc3` (portado con sus pruebas) |
| DWG / DXF | `herramientas/pixpin-cad-android` → `librerias/lector-cad` | planos por capas, 3D | `ucx-cad`: `acadrust` + **`vendor/lector-cad`** (sólidos ACIS y reserva) |
| IFC, RVT, OBJ, LandXML | `motor/LectorIfc.kt`, `bim/*` | modelos 3D | *pendiente* |
| DOC, PPT, ODT, ODP, RTF | — | no soportados | se reconocen; *pendiente* |

Formatos intermedios de PixPin (Rust → Kotlin por JNI): PXOF (`pxof.rs` ↔ `office/Pxof.kt`),
PXHJ/PXHL/PXHG/PXHT (`hojas.rs` ↔ `excel/Pxhj.kt`), PXCAD v3 (`pixpin-cad-android` ↔
`planos/ModeloCad.kt`).

## Cómo puede PixPin usar el conversor

`crates/ucx-ffi` con la característica `jni` exporta `com.forge.ucx.Ucx.convertir(bytes, nombre,
destino, opciones)`. PixPin ya carga bibliotecas de Rust por JNI (`libpixpinoffice.so`,
`libpixpincad.so`), así que basta con compilar `libucx_ffi.so` con `cargo ndk`, copiarla a
`jniLibs/` y añadir `bindings/kotlin/Ucx.kt`. Con eso PixPin gana PDF → Word/Excel/PowerPoint
editables, Office → PDF vectorial sin `PdfDocument` de Android y `.mpp` a PDF en el propio teléfono
(con `lector-project`, sin Java ni MPXJ). Detalles en [bindings/README.md](../bindings/README.md).

## Cronogramas: qué lector va primero

`ucx-proyecto` tiene dos lectores para MSPDI, MPX y XER: los portados de PixPin (`mspdi.rs`, `mpx.rs`,
`xer.rs`) y `lector-project` (`vendor/lector-project`, que además lee el `.mpp`). Se compararon con
`cargo run --release -p ucx-proyecto --example comparar_lectores -- <archivos>` (con `ARBOL=1` enseña las
dos tablas; con `PAR=<otro>` compara con lo que da el lector propio de otro archivo, p. ej. el MSPDI del
mismo proyecto que un `.mpp`) en `crates/ucx-proyecto/tests/datos`, `pruebas/corpus/fijos`, las muestras
de PixPin y el juego de pruebas público de MPXJ (`junit/data`, no se sube al repositorio). En
`ucx_proyecto::leer`:

| Formato | Primero | Si falla | Por qué |
|---|---|---|---|
| `.mpp` / `.mpt` | `lector-project` | MPXJ (Java), si está | Antes sin Java no se leía ninguno. De los 609 `.mpp` de MPXJ se leen los 454 que traen tareas (8230 tareas; MPP8 24 de 24, MPP9 158, MPP12 130, MPP14 99); los otros 155 son de solo calendarios, recursos o propiedades (152) o tienen contraseña (3), y dan su error. En los 177 `.mpp` que tienen el MSPDI del mismo proyecto, 128 dan exactamente lo mismo (tareas, niveles, fechas, duración, avance, resumen, hito, crítica, predecesoras); los otros 49 solo difieren en la marca de crítica de muestras de tareas sueltas (el propio MSPDI de MPXJ la cambia según la versión de Project) o por nombres repetidos al emparejar |
| MSPDI | `lector-project` | el propio | Iguales en los 95 MSPDI de MPXJ con tareas y en `los_alamos.xml`; `lector-project` acierta las duraciones transcurridas (24 h de reloj = «1 dt», el propio daba 3 días), rehace los resúmenes por la jerarquía como Project (el propio se fiaba de `<Summary>` aunque contradijera el esquema) y calcula la ruta crítica y la holgura si el archivo no las trae |
| MPX | `lector-project` | el propio, luego MPXJ | Lee las fechas con día de la semana (`Tue 07/01/03`: el propio se quedaba sin fechas en 14 de los 15 MPX de MPXJ con tareas), el orden día/mes sin registro 12 (`pruebas/corpus/fijos/proyecto.mpx`: el propio leía el 3 de febrero como 2 de marzo) y nueve idiomas. Al MPX sin horas se le pone 8:00–17:00, como hacía el propio |
| XER | el propio | `lector-project` | El propio enseña la EDT como P6 (el nodo del proyecto es el título), marca los hitos (`TT_Mile`, `TT_FinMile`) y escribe las predecesoras por código de actividad; `lector-project` pone el código de la EDT en lugar del de la actividad, no marca los hitos y añade el nodo del proyecto como una tarea más. Fechas, duraciones, holguras y vínculos coinciden |

`ucx obra.mpp -a mspdi` (y desde MPX o XER) escribe el MSPDI con `escribir_mspdi` desde el modelo completo
de `lector-project` (calendarios, tareas, línea base, recursos y asignaciones), sin Java; MPXJ solo si
`lector-project` no puede. Lo que se escribe se vuelve a leer igual con los dos lectores de MSPDI (prueba
`a_mspdi_sin_java`, y `los_mpp_de_verdad` con `UCX_PRUEBAS_MPP=<junit/data>` en los 454 `.mpp`).

## Planos: `acadrust` y `lector-cad`

`ucx-cad` usa los dos (`ucx_cad::leer_con`; el campo `Dibujo::lector` dice cuál abrió el plano):

1. **`acadrust` primero**, con la escena de `ucx-cad`: arcos, círculos, elipses y *bulges* como Bézier,
   MTEXT con negrita, colores y cortado por palabras, alineación de TEXT, polilíneas anchas, tipos de
   línea y sombreados.
2. **Los sólidos y superficies ACIS** (3DSOLID, REGION, BODY, *SURFACE), que `acadrust` no dibuja, se
   añaden en alambre desde `lector-cad` (`lcad::acis`: se tesela una copia del plano con solo los ACIS y
   los INSERT, para no repetir nada).
3. **Todo el plano con `lector-cad`** (`lcad::dibujo`: su teselado pasado a la misma escena, con las
   presentaciones ya recortadas por sus ventanas) si `acadrust` no lo abre, se cae o lo abre sin nada que
   dibujar. El DXF de salida de un plano así es un R12 (`lector_cad::escribir`).

Comparados con `cargo run --release -p ucx-cad --example comparar_cad -- <carpetas>` y
`--example plano -- <plano> <salida> [--lector-cad]` en los 314 planos de prueba de LibreDWG
(`test/test-data`: 142 DWG de R1.4 a 2018 y 166 DXF; no se suben, su licencia es la de LibreDWG) y los 6
de `crates/ucx-cad/pruebas`:

| | `acadrust` | `lector-cad` |
|---|---|---|
| Se abren (R13 en adelante y DXF) | 306 de 306 | 306 de 306 |
| DWG R10–R12 (7) | en parte (13–14 entidades de 2 de ellos) | no (versión no soportada) |
| Entidades del modelo | iguales en 305 de 306 | iguales; `example_r14.dxf`: 67 donde `acadrust` da 0 |
| Sólidos y superficies ACIS | no se dibujan | 123 en 23 planos, en alambre (uno de `ATMOS-DC22S.dwg` sin dibujo) |
| Tiempo de lectura de los 306 | 747 ms | 74 ms |
| Calidad del dibujo (`completo.dxf`) | MTEXT con formato y cortado, alineación de textos, polilíneas anchas, splines curvas | textos sin formato y a veces corridos, sin las polilíneas anchas, splines de ajuste como quebradas |

Con lo de arriba, por el CLI: 310 de 314 planos a PDF, HTML y PNG (los 4 que no son de R1.4 y R2.10, que
no abre ninguno) y 139 de 142 DWG a DXF. Los 23 planos con ACIS salen ahora con sus sólidos (antes
quedaban en «sin dibujar»).
