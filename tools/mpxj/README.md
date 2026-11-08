# MPXJ: los `.mpp` originales de MS Project

El `.mpp` (y la plantilla `.mpt`) de MS Project 98–2024 es un **archivo compuesto de OLE** con tablas propias
de cada versión, cerradas y sin publicar. Quien las descifró es **[MPXJ](https://github.com/joniles/mpxj)**
(Jon Iles, LGPL-2.1), que es Java. `ucx-proyecto` lo usa como un **puente**: se ejecuta
`ConvertirMpp.java`, que lee el archivo con `UniversalProjectReader` y lo escribe en MS Project XML (MSPDI)
con `MSPDIWriter`; el XML lo lee el lector propio en Rust. MPXJ se usa tal cual, sin modificarlo.

Los demás formatos (MSPDI `.xml`, Primavera `.xer`, `.mpx`, presupuestos `.bc3`) se leen en Rust sin
nada de esto.

## Activarlo

1. **Java 11 o posterior** (`java -version`). Se busca en `UCX_JAVA` (el ejecutable o su carpeta),
   `JAVA_HOME/bin/java` o el `PATH`.
2. **MPXJ**: `tools/mpxj/obtener.sh` lo descarga (con todas sus dependencias) en `tools/mpxj/lib/`.
   También vale poner en `UCX_MPXJ_JAR` la ruta de `mpxj.jar` (con sus dependencias en la misma carpeta) o
   de la carpeta que los tiene. Se busca además `tools/mpxj/lib` junto al ejecutable y en la carpeta actual.

Otras variables: `UCX_MPXJ_CLASSPATH` (rutas de más para el classpath), `UCX_MPXJ_SEGUNDOS` (tiempo máximo,
180 por omisión).

## A mano

```sh
java -cp "tools/mpxj/lib/*" tools/mpxj/ConvertirMpp.java obra.mpp obra.xml   # Java 11+: sin compilar
```

Código de salida: 0 bien, 2 uso, 3 no se pudo leer (el motivo en la salida de errores), 4 con contraseña.

## Sin Java

`ucx_proyecto::mpp::ficha` lee lo estándar del contenedor OLE (la ficha `SummaryInformation`: título,
autor, fechas; y la versión del formato por la carpeta `   114` = Project 2010+,
`   112` = 2007, `   19` = 2000–2003, `   1` = 98) y el error explica cómo activar la lectura. Mientras tanto, el
cronograma se puede guardar desde MS Project como XML (Archivo → Guardar como → XML).

Los `.jar` no se suben al repositorio (`tools/mpxj/lib/` es local).
