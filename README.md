# Universal Converter PROMAX

**Convierte documentos de un formato a otro y que el resultado se vea igual que el original.**
PDF a Word, Excel y PowerPoint *editables*; Word, PowerPoint y Excel a PDF; cronogramas de MS Project
(`.mpp`) a PDF; cualquier cosa a una página web de un solo archivo, como hace PixPin.

Escrito en **Rust**: un solo núcleo rápido y sin dependencias de sistema que corre en Windows, macOS,
Linux, Android e iOS (app Tauri 2, biblioteca C/JNI/Swift y línea de órdenes).

```
ucx informe.pdf informe.docx          # PDF → Word editable que se ve como el PDF
ucx *.pdf -a xlsx -o tablas/          # todas las tablas de muchos PDF a Excel, en paralelo
ucx cronograma.mpp -a pdf             # MS Project → Gantt imprimible (A3, ruta crítica)
ucx proyecto.pindesk -a html          # un proyecto de PixPin → una página web
```

## Qué convierte

| Desde | A | Cómo |
|---|---|---|
| **PDF** | **Word** (`.docx`) | Análisis de maquetación: párrafos, columnas, tablas, listas y títulos *de verdad*, con espacios, interlineado, sangrías y tabulaciones exactos. Modo `--exacto`: cada párrafo en su sitio. |
| PDF | **Excel** (`.xlsx`) | Tablas con líneas (rejilla dibujada) y sin líneas (alineación); números, monedas, porcentajes y fechas como valores, celdas combinadas, bordes y fondos. |
| PDF | **PowerPoint** (`.pptx`) | Una diapositiva por página; cuadros de texto editables en su sitio (< 2 pt de error), formas, trayectos e imágenes. |
| PDF | HTML · Markdown · texto · PNG · SVG | HTML exacto (estilo pdf2htmlEX, con las letras incrustadas) o que refluye. |
| **Word**, **PowerPoint** | **PDF** · PNG · SVG · HTML | Maquetados página a página con el motor de PixPin, como los imprime Office. |
| Word, PowerPoint | Excel, PowerPoint, Word, Markdown, texto | Pasando por el mismo análisis que un PDF. |
| **Excel** (`.xlsx`, `.xls`) | PDF · HTML · CSV · XLSX · PNG | Impresión como Excel (orden de página, ajuste, saltos), HTML con pestañas, XLS → XLSX. |
| **MS Project** (`.mpp`, `.mpx`, `.xml`), **Primavera** (`.xer`) | PDF · HTML · Excel · CSV · MSPDI | Gantt en A3 con ruta crítica, hitos, resúmenes y vínculos; `.mpp` con MPXJ (ver abajo). |
| **Presupuestos BC3** (FIEBDC-3) | PDF · HTML · Excel · CSV | Capítulos, partidas, mediciones, porcentajes y certificaciones. |
| **PixPin** (`.pixpin`, `.pindesk`), Excalidraw | HTML · SVG | Lienzos, notas, tablas con fórmulas, chat y PDF del proyecto en una sola página. |
| Markdown, EPUB, CSV, texto, JSON | HTML | Página autocontenida, saneada, con modo oscuro. |

`ucx formatos` lista todos los caminos. El formato de entrada se reconoce **por el contenido**
(firma, lo que hay dentro del ZIP o del contenedor OLE), no por la extensión.

## Cómo se consigue la fidelidad

Todo pasa por uno de dos modelos intermedios ([`crates/ucx-modelo`](crates/ucx-modelo/src/lib.rs)):

```
  PDF ─┐                          ┌─► PDF vectorial (letras incrustadas en subconjunto)
 DOCX ─┤                          ├─► HTML/SVG exacto · PNG
 PPTX ─┼─► HOJAS (todo colocado) ─┼─► PowerPoint (cuadros en su sitio)
 XLSX ─┤          │               │
  MPP ─┘          ▼ análisis de maquetación
            DOCUMENTO (flujo) ────┬─► Word (párrafos, tablas, columnas)
                                  ├─► Excel (tablas a celdas)
                                  └─► HTML que refluye · Markdown · texto
```

Lo que lo hace bueno, aprendido de los mejores proyectos libres ([docs/investigacion.md](docs/investigacion.md)):

* **Leer el PDF entero, no solo su texto.** [`hayro`](https://github.com/LaurenzV/hayro) interpreta
  cada página (todas las fuentes, JPEG 2000, JBIG2, CCITT, cifrado) y un `Device` propio recoge cada
  glifo con su matriz, su Unicode y su fuente; los caminos como rectángulos, líneas o trayectos; y las
  imágenes (los JPEG sin recomprimir). `hayro-font` va parcheado para dar el nombre y el descriptor
  también de las fuentes Type1 (LaTeX, formularios): negrita, cursiva y familia correctas.
* **Tablas como pdfplumber/Camelot**: segmentos imantados (3 pt), unidos (3 pt), cruces (3 pt),
  celdas mínimas cerradas y combinadas donde falta la línea; tablas sin líneas por filas que
  comparten línea base en columnas con huecos comunes.
* **Franjas y columnas como pdf2docx**, con detección de columnas de texto corrido frente a
  formularios, superíndices y subíndices pegados a su renglón, títulos por tamaño de letra y listas
  numeradas reales de Word.
* **Medidas exactas en Word**: espacio antes e interlineado exactos, el cursor de Word se lleva
  aparte para que un solapamiento no desplace el resto de la hoja; márgenes del contenido; y el
  **interletrado de cada tramo** se ajusta para que mida lo que medía en el original aunque la
  letra se sustituya (como `letter-spacing` en pdf2htmlEX): los renglones se parten donde se partían.
* **Letras que miden igual que las de Office**: Carlito (Calibri), Caladea (Cambria) y Liberation
  (Arial, Times New Roman, Courier New, Arial Narrow) van dentro del binario, así una conversión
  sale igual en cualquier sistema y Word parte los renglones como en el original.

Verificado con documentos generados, un artículo científico real (arXiv, 15 páginas) y un
formulario oficial (W-9): el resultado se convierte de vuelta a PDF con LibreOffice y se compara
renglón a renglón (`pruebas/generar/comparar.py`). En el informe de prueba, cada renglón del Word
reconstruido cae a menos de 0,1 pt de su sitio original.

**Velocidad** (un núcleo, compilado en `release`): artículo de 15 páginas PDF → Word en ~0,2 s;
Word de 2 páginas → PDF en ~20 ms; 200 páginas a HTML exacto en ~60 ms. Las páginas de un PDF se
leen en paralelo y los lotes de la CLI se convierten en paralelo.

## Integración con PixPin

El conversor nace del código de **PixPin / PinDesk** (Android) y lo reutiliza tal cual:

* `vendor/pixpin-office` — el maquetador de Word y PowerPoint (página a página, como Office).
* `vendor/pixpin-hojas` — el lector de Excel (`.xlsx` y `.xls` BIFF8) con formatos de número,
  estilos, formato condicional y combinaciones.
* `vendor/pixpin-docs` — su lector de XML.
* Los formatos de obra de PixPin (`CronogramaDeObra.kt`, `CronogramaMpp.kt`, `Presupuesto.kt`) y sus
  exportadores a HTML (`ExportarHtml.kt`, `DrawSvg.kt`, `MarkdownHtml.kt`, `EpubAHtml.kt`) portados a
  Rust en `crates/ucx-proyecto` y `crates/ucx-html`, incluido el paquete `.pixpin`/`.pindesk`.

Y en sentido contrario, PixPin puede usar el conversor: `crates/ucx-ffi` exporta funciones JNI
(`com.forge.ucx.Ucx`) y una ABI en C; ver [bindings/README.md](bindings/README.md). El inventario
completo de los formatos de PixPin y dónde está cada uno: [docs/formatos-de-pixpin.md](docs/formatos-de-pixpin.md).

## Plataformas

| Dónde | Qué | Cómo |
|---|---|---|
| Línea de órdenes (todas) | `ucx` | `cargo build --release` → `target/release/ucx` |
| Windows, macOS, Linux, Android, iOS | App con arrastrar y soltar, lotes, vista previa | [app/README.md](app/README.md) (Tauri 2) |
| Android (Kotlin), iOS (Swift), C/C++, .NET | Biblioteca | [bindings/README.md](bindings/README.md) (`crates/ucx-ffi`) |
| Rust | Crate `ucx` | `ucx::convertir(&bytes, Some("a.pdf"), ucx::Formato::Docx, &Default::default())` |

Las versiones se publican con `.github/workflows/release.yml` (binarios de la CLI, bibliotecas para
Android/iOS y la app para cada sistema).

### MS Project `.mpp`

El `.mpp` es un formato cerrado; el único lector libre que lo entiende de verdad es
[MPXJ](https://github.com/joniles/mpxj) (Java, LGPL). El conversor lo usa como proceso aparte si hay
Java: `tools/mpxj/obtener.sh` lo descarga en `tools/mpxj/lib` (o se indica con `UCX_MPXJ_JAR`).
Sin Java, un `.mpp` da un mensaje claro con su título, autor y versión, y los `.xml` (MSPDI), `.mpx`
y `.xer` se leen sin nada más.

## Estructura

```
crates/
  ucx            el enrutador: detecta el formato y elige el camino
  ucx-cli        la línea de órdenes `ucx`
  ucx-modelo     los dos modelos intermedios (hojas y documento)
  ucx-fuentes    medir y pintar con la misma letra; equivalentes métricos de Office
  ucx-pdf        leer (hayro), analizar la maquetación, escribir (krilla), rasterizar
  ucx-ooxml      escribir Word, Excel y PowerPoint
  ucx-html       HTML exacto y que refluye, Markdown, PixPin, Excalidraw, EPUB, CSV, JSON
  ucx-proyecto   MS Project, Primavera, BC3: lectores, Gantt y presupuestos
  ucx-ffi        ABI en C, JNI para Android
vendor/          motores de PixPin y hayro-font parcheado
app/             la app Tauri 2
bindings/        envoltorios Kotlin y Swift
pruebas/         generadores de documentos de prueba y comparador visual
```

## Desarrollo

```
cargo test --workspace --release        # ~290 pruebas
python3 pruebas/generar/hacer_archivos.py pruebas/archivos
cargo run -p ucx-pdf --example volcar -- archivo.pdf 1     # qué ve el análisis en la página 1
```

## Límites conocidos

* Word/PowerPoint 97-2003 (`.doc`, `.ppt`), ODF y RTF se reconocen pero aún no se convierten.
* PDF escaneados sin capa de texto: salen como imagen (sin OCR todavía).
* Las fórmulas matemáticas de un PDF se reconstruyen como texto con sub/superíndices, no como
  ecuaciones de Word; las figuras vectoriales van a Word como imagen a 200 ppp en su sitio.
* En páginas muy densas (tablas grandes, fórmulas), el modo de flujo puede pasar a la página
  siguiente algún renglón; el modo `--exacto` no.
* HTML de entrada (a PDF o Word) todavía no.

## Licencia

MIT. Incluye código de PixPin (MIT), hayro-font (MIT/Apache-2.0) y las letras Carlito, Caladea y
Liberation (SIL OFL 1.1, ver `assets/fuentes/LICENCIA-*`). MPXJ (LGPL-2.1) no se incluye: se
descarga aparte y se ejecuta como proceso independiente.
