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
| **MS Project** (`.mpp`, `.mpx`, `.xml`), **Primavera** (`.xer`) | PDF · HTML · Excel · CSV · MSPDI | Gantt en A3 con ruta crítica, hitos, resúmenes y vínculos; `.mpp` de Project 98 a 2024 **sin Java** (ver abajo). |
| **Presupuestos BC3** (FIEBDC-3) | PDF · HTML · Excel · CSV | Capítulos, partidas, mediciones, porcentajes y certificaciones. |
| **PixPin** (`.pixpin`, `.pindesk`), Excalidraw | HTML · SVG | Lienzos, notas, tablas con fórmulas, chat y PDF del proyecto en una sola página. |
| Markdown, EPUB, CSV, texto, JSON | HTML | Página autocontenida, saneada, con modo oscuro. |
| **PDF escaneados, fotos** (PNG, JPG, TIFF…) | Word · texto · PDF buscable · HTML | **OCR** en Rust puro (`ocrs`), con enderezado y acentos del español restaurados. |
| **Planos CAD** (DWG, DXF) | PDF vectorial · visor HTML · SVG · PNG · DXF | Una hoja por presentación, capas, tipos y grosores de línea, textos SHX y TrueType, cotas, sombreados, sólidos ACIS en alambre. |
| **Ortofotos ECW** (v1 y v2) | PNG · PDF · visor HTML · TIFF | Con el lector ECW propio de PinDesk: la vista de su pirámide que cabe en 4096 px; el PDF a escala de mapa (1:500, 1:1000…) si está georreferenciado; el visor con datum, proyección y EPSG. |
| **Word 97, PowerPoint 97** (`.doc`, `.ppt`), **ODT/ODS/ODP**, **RTF**, HTML, Markdown | PDF · Word · Excel · PowerPoint · HTML · PNG | Se pasan primero a Office moderno fiel y siguen por su camino. |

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

* **El mismo número de páginas**: el escritor simula cómo partirá Word cada renglón con las
  letras de Office; si coincide, el párrafo queda en flujo (lo más editable); si no, se fuerzan los
  saltos del original. Cada hoja estima su alto y, si no cabe, comprime los espacios o pasa esa
  hoja sola a modo exacto. Las hojas que son formularios (cajas, etiquetas cortas) van en modo
  exacto, con un marco por pieza.
* **Fórmulas como ecuaciones de Word** (OMML): fracciones, raíces, índices, sumatorios e integrales
  con sus límites, paréntesis que crecen, letras de pizarra (ℝ) y negritas matemáticas; las
  fórmulas destacadas llevan su número a la derecha. En HTML salen como MathML y en Markdown como
  LaTeX (`$…$`).
* **Figuras y tablas sin rejilla**: los trazos, imágenes y rótulos de una gráfica se agrupan en un
  dibujo anclado en su sitio (y su cuadrícula ya no se toma por tabla); las tablas con solo rayas
  horizontales (*booktabs*), solo verticales o filas sombreadas salen como tablas de Word y Excel.

Verificado con documentos generados y PDF reales; cada resultado se vuelve a pasar a PDF con
LibreOffice y se compara renglón a renglón (`pruebas/generar/comparar.py`):

| PDF | Páginas del original → del Word |
|---|---|
| Informe de prueba (Word → PDF → Word) | 2 → 2, cada renglón a < 0,7 pt de su sitio |
| Artículo de arXiv (LaTeX, fórmulas, figuras) | 15 → 15 |
| Formulario W-9 del IRS | 6 → 6 |
| Artículo IEEE a dos columnas | 12 → 12 |
| Publicación del IRS con tablas y fotos | 8 → 8 |
| Instrucciones del 1040 | 6 → 6 |
| Folleto en español a tres columnas | 2 → 2 |
| BERT (arXiv, dos columnas, tablas *booktabs*) | 16 → 16 |
| LLaMA (arXiv, tablas y gráficas) | 27 → 27 |
| LoRA (arXiv) | 26 → 27 |

**Calidad y robustez** ([docs/calidad.md](docs/calidad.md)): 1 088 conversiones sobre 131 archivos
reales (93 % correctas; casi todos los errores son archivos rotos o cifrados que tampoco abre
poppler) y ~32 000 variantes dañadas a propósito: ni pánicos ni cuelgues tras los arreglos, con
límites para valores absurdos (hojas de Excel dispersas, tamaños de letra o de hoja imposibles).

**Velocidad** (compilado en `release`): PDF → Word 66–142 páginas/s en documentos reales (el
artículo de 15 páginas en ~0,25 s); Word → PDF 69–694 páginas/s; Excel de 100 000 filas → PDF
(2 174 páginas) en 4 s; PowerPoint → PDF ~2 400 páginas/s; OCR ~1 s por página. Las páginas de un PDF se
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

Compilado y probado (detalles y medidas en [docs/plataformas.md](docs/plataformas.md)): app de
Linux (`.deb`, manejada de verdad con Xvfb), `ucx.exe` y `ucx_ffi.dll` de Windows (con wine),
`libucx_ffi.so` de Android (arm64 y x86_64, alineada a 16 KB) y un APK, y comprobación para iOS.
Falta probar en un teléfono real y en Windows/macOS reales.

Las versiones se publican con `.github/workflows/release.yml` (binarios de la CLI, bibliotecas para
Android/iOS y la app para cada sistema).

### MS Project `.mpp`

El `.mpp` / `.mpt` (Project 98, 2000–2003, 2007 y 2010–2024) se lee con **`lector-project`**, el lector
propio de PinDesk (`vendor/lector-project`, Rust sin `unsafe` ni dependencias): **sin Java**, igual en
Windows, Linux, macOS, Android e iOS. Da tareas, EDT, fechas, duraciones, avance, hitos, resúmenes,
ruta crítica, predecesoras con tipo y posposición, recursos, asignaciones y calendarios; lo que Project
no guarda (resúmenes, holgura total, tareas críticas) lo calcula con las reglas de Project. Con el juego
de pruebas público de MPXJ (609 `.mpp`): se leen los 454 que traen tareas (los demás son de solo
calendarios o recursos, o tienen contraseña) y, comparados con el MSPDI del mismo proyecto, dan las
mismas tareas, fechas, duraciones, avance y predecesoras. `ucx obra.mpp -a mspdi` escribe el XML de
Project también sin Java.

[MPXJ](https://github.com/joniles/mpxj) (Java, LGPL) queda solo de reserva, si `lector-project` no
pudiera con un archivo y hay Java: `tools/mpxj/obtener.sh` lo descarga en `tools/mpxj/lib` (o se indica
con `UCX_MPXJ_JAR`). MSPDI (`.xml`) y MPX también van con `lector-project` (el lector propio de antes
queda de reserva) y XER con el lector propio (con `lector-project` de reserva); el porqué, en
[docs/formatos-de-pixpin.md](docs/formatos-de-pixpin.md#cronogramas-qué-lector-va-primero).

### Planos (DWG, DXF)

Se abren con `acadrust` y su escena (curvas de verdad, MTEXT con formato, tipos de línea, sombreados).
Lo que a `acadrust` le falta lo pone **`lector-cad`**, el lector propio de PinDesk (`vendor/lector-cad`):
los **sólidos y superficies ACIS** (3DSOLID, REGION, BODY, *SURFACE) salen en alambre, y si `acadrust`
no abre un plano (o lo abre vacío), el plano entero sale de `lector-cad`. Detalles y números en
[docs/formatos-de-pixpin.md](docs/formatos-de-pixpin.md#planos-acadrust-y-lector-cad).

## Estructura

```
crates/
  ucx            el enrutador: detecta el formato y elige el camino
  ucx-cli        la línea de órdenes `ucx`
  ucx-modelo     los dos modelos intermedios (hojas y documento)
  ucx-fuentes    medir y pintar con la misma letra; equivalentes métricos de Office
  ucx-pdf        leer (hayro), analizar la maquetación, escribir (krilla), rasterizar (hayro y el de lector-pdf)
  ucx-ooxml      escribir Word, Excel y PowerPoint
  ucx-html       HTML exacto y que refluye, Markdown, PixPin, Excalidraw, EPUB, CSV, JSON
  ucx-proyecto   MS Project, Primavera, BC3: lectores, Gantt y presupuestos
  ucx-ocr        OCR de escaneos e imágenes
  ucx-cad        DWG y DXF: lectura, hojas vectoriales, visor HTML, DXF
  ucx-legado     DOC, PPT, ODT/ODS/ODP, RTF, HTML y Markdown a OOXML
  ucx-ffi        ABI en C, JNI para Android
vendor/          motores de PixPin (oficina, hojas, lector-project, lector-cad, lector-pdf, lector-ecw) y hayro-font, hayro y rten-gemm
                 parcheados (ver los comentarios de `[patch.crates-io]` en Cargo.toml)
app/             la app Tauri 2
bindings/        envoltorios Kotlin y Swift
pruebas/         generadores de documentos de prueba y comparador visual
```

## Desarrollo

```
cargo test --workspace --release        # ~380 pruebas
python3 pruebas/generar/hacer_archivos.py pruebas/archivos
cargo run -p ucx-pdf --example volcar -- archivo.pdf 1     # qué ve el análisis en la página 1
```

### OCR

Los modelos de `ocrs` (CC-BY-SA 4.0, 12 MB) no van en el repositorio: `tools/ocr/obtener.sh`
(o `obtener.ps1` en Windows) los descarga en `tools/ocr/modelos/` (o se indica la carpeta con
`UCX_OCR_MODELOS`). Sin ellos, un PDF escaneado se convierte igual (sin texto reconocido).

## Límites conocidos

* Fórmulas: acentos (m̂), matrices y sistemas de varias líneas alineadas se reconstruyen solo en
  parte; LibreOffice dibuja las ecuaciones a 12 pt, por lo que un artículo muy denso en fórmulas
  puede ganar una página al abrirlo allí. Las figuras vectoriales van a Word como imagen a 200 ppp.
* Algunas hojas (primeras páginas de artículos, tablas o figuras muy anchas) siguen en modo
  exacto (marcos): se ven igual pero se editan peor. Dos columnas de números muy juntas pueden
  quedar en una misma celda.
* La validación se hizo con LibreOffice; el Word generado usa elementos estándar (saltos,
  guiones opcionales, interletrado, marcos), pero no se ha abierto en Microsoft Word.
* OCR: solo alfabeto latino (sin CJK ni cirílico), sin negrita/cursiva; ~0,1 s por renglón.
* PowerPoint 97 y ODP: los gráficos incrustados (objetos OLE) se pierden.
* CAD: sin imágenes raster; los sólidos ACIS salen en alambre (sin caras ocultas ni sombreado);
  los DWG anteriores a R13 se leen solo en parte. El lector de DWG (`acadrust`) es MPL-2.0.
* `.mpp` con contraseña de lectura no se abre (con contraseña solo de escritura, sí).

## Licencia

MIT. Incluye código de PixPin (MIT), hayro-font, hayro y rten-gemm (MIT/Apache-2.0) y las letras Carlito, Caladea y
Liberation (SIL OFL 1.1, ver `assets/fuentes/LICENCIA-*`), las letras SHX Hershey de PixPin y
`acadrust` (MPL-2.0) para leer DWG, y `lector-project` y `lector-cad` de PinDesk (propietarios, del mismo
autor, ver `vendor/lector-*/LICENSE`); los modelos de OCR (CC-BY-SA 4.0) se descargan aparte. MPXJ (LGPL-2.1) no se incluye: se
descarga aparte y se ejecuta como proceso independiente.
