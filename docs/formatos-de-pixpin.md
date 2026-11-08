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
| MPP, MPT, MPX | `motor/CronogramaMpp.kt` | MPXJ 16.11 | `ucx-proyecto::mpp` (MPXJ como proceso aparte) y `mpx` (propio) |
| MSPDI (`.xml`), XER | `motor/CronogramaDeObra.kt` | lectores propios | `ucx-proyecto::{mspdi, xer}` (portados) |
| Cronograma → HTML | `CronogramaDeObra.html` vía `guardados/ObraAPagina.kt` | tabla + Gantt | `ucx-proyecto::a_html` y Gantt imprimible `a_hojas` |
| BC3 (FIEBDC-3) | `motor/Presupuesto.kt` | presupuesto y valorizaciones | `ucx-proyecto::bc3` (portado con sus pruebas) |
| DWG / DXF | `herramientas/pixpin-cad-android` (Rust, opencadcodec) | planos por capas | *pendiente* |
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
editables, Office → PDF vectorial sin `PdfDocument` de Android y `.mpp` sin depender de MPXJ en el
teléfono si se convierte en el PC. Detalles en [bindings/README.md](../bindings/README.md).
