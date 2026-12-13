# De dónde sale esta librería

Es una **copia** de `lector-cad`, el lector de planos **DWG** (R13 a 2018+) y **DXF** (ASCII y binario, R12 a 2018+) en Rust, que hizo el equipo del PC de PinDesk.

| | |
|---|---|
| Repositorio | `github.com/1xmanMAX/pixpin_pro_windows` (privado) |
| Rama | `main` (con la rama `opt-cad` ya juntada) |
| Commit copiado | `e91ff3a` (`e91ff3a1b502b9033e27488ecfd6aa75eb4f6aa7`, 0.19.0 del PC); la carpeta es la de `a821ea1` (`a821ea1e4e37d4e5f6a0d4ef0ce249da89d1210d`, el último commit que la toca: lo de `opt-cad`, que son los objetos de un DWG leídos en hilos, la `Entidad` de 288 a 136 bytes, un solo vector de puntos para los niveles del teselado y menos memoria de pico; 10-nov-2026) |
| Carpeta de origen | `librerias/lector-cad` |
| Licencia | **propietaria de PinDesk** (ver `LICENSE`), del mismo dueño que esta app |
| Copiado | 2026-11-10, con `git archive origin/main librerias/lector-cad` (sin `target/` ni muestras). La copia anterior era de `claude/lector-cad-unificado` (`ceaaa93`), y la de antes, del 2026-11-09, de `claude/lector-cad-3d` |

## Para qué está aquí

La usa `herramientas/pixpin-cad-android` (la `libpixpincad.so` del proceso `:planos`) como dependencia por ruta,
en lugar de opencadcodec (MPL-2.0). La app no la llama directamente: la puerta sigue siendo `PlanoNativo` (JNI) y los formatos de
la caché (PXCAD y PX3D) no cambian. La FFI en C, el puente JNI propio (`--features jni`), `compilar-android.sh`
y la herramienta de volcado vienen con la copia pero **la app no los usa**.

Es su propio espacio de Cargo (`Cargo.toml` de esta carpeta): `cargo test` aquí prueba la librería sola.

## Qué usa de ella `pixpin-cad-android` (10-nov-2026)

- **Desde `e91ff3a`**, la API de Rust nueva de `opt-cad` (ver `librerias/SINCRONIA.md` del PC): las formas grandes en
  caja (`Forma::Insercion(i)`, `Elipse`, `Spline`, `Solido`, `Cara3d`, `Imagen`), `Vertices` en las polilíneas y los
  puntos y el estilo de cada trazo del teselado aparte (`Teselado::recorrer`). La lectura va con `cajas: false` y
  los hilos por defecto (`Opciones::hilos = 0`: los de la máquina, hasta 8; sale lo mismo con cualquiera).

- La lectura (`leer_archivo`) y el DXF R12 (`escribir::a_dxf_r12`), como antes.
- **El 3D**: `tres_d::malla_de_entidad` por entidad (sólidos y superficies ACIS, MESH, lo que tiene espesor), con
  `Opciones3d::nivel(1)`; ya no existe `lector_cad::solidos`.
- **El teselado 2D**, con sus reglas: las primitivas `geom::tramos_arco`, `teselar::tramo_bulto` y `teselar::spline`
  con la flecha según el radio (`src/pc/teselar.rs`), `teselar::teselar` para las polilíneas con ancho (un plano de esa
  sola entidad), `tres_d::aristas_de_entidad` para ver los sólidos en alambre en planta, y la regla de unir los trazos
  seguidos. Los círculos y arcos siguen exactos en la tarjeta, los sombreados con patrón por píxel y las letras con las
  fuentes de la app: eso el teselado de la librería no lo da.

## Qué se cambió respecto al original

Todo es byte a byte lo del PC en `e91ff3a`, salvo un fichero que no se copió:

- **`crates/lector-cad/src/teselar.rs.orig`**: un resto de un `patch` que el PC subió sin querer (nadie lo usa).

y **un cambio de Android que hay que llevar al PC** (18-nov-2026, las presentaciones de los planos; ver
`docs/presentaciones-del-plano.md`). Solo se lee más; nada de lo que ya se leía cambia:

- `modelo.rs`: `Ventana` tiene `recorte` (el handle de la entidad que la recorta, DXF 340; 0 sin ella) y
  `capas_congeladas` (los handles de las capas inutilizadas en ella, DXF 341). `Presentacion` tiene `papel:
  Option<Papel>`, el papel de su configuración de impresión (`AcDbPlotSettings`: ancho y alto en mm, márgenes 40-43,
  origen 46/47, unidades 72 y giro 73), y el `struct Papel` nuevo.
- `dxf/entidades.rs`: lee los 340 y 341 del VIEWPORT y lo de `AcDbPlotSettings` del LAYOUT.
- `dwg/objetos.rs`: lo mismo del DWG. En el VIEWPORT, el BL antes del estado es el número de capas inutilizadas y, en el
  flujo de handles (R2000+, ODA 20.4.33), van esas capas y después el handle del recorte; si no cuadra, se quedan sin
  leer. En el LAYOUT, las seis BD de los márgenes y el papel, el origen y las unidades y el giro (antes se saltaban).

Lo que **no** se tocó y el PC quizá quiera mirar: un DWG no guarda el número de cada ventana (69), así que todas leen
`id: 0` y `teselar::ventanas` dibuja también la del espacio papel como una ventana más (Android la reconoce aparte: es
la primera del bloque y se mira a sí misma). Y `teselar::ventanas` gira con `-giro` y suma `centro_vista` al objetivo
sin girarlo; Android lo hace como AutoCAD (`VIEWTWIST` gira el modelo contra reloj en el papel y el centro de la vista
va en el sistema de la vista): con giro 0 da lo mismo.

Y **otro cambio de Android que hay que llevar al PC** (19-nov-2026, ver `docs/presentaciones-desfase-para-el-pc.md`):

- `dwg/bits.rs`: `Bits::tu` (las cadenas UTF-16 de un DWG 2007+) cambia los `\U+XXXX` por su carácter con
  `texto::escapes_unicode_owned`, como ya hacían `Bits::t8` (las de 8 bits) y el DXF (`dxf/pares.rs`). Civil 3D deja
  así lo que va en sus MTEXT (las etiquetas de área de las secciones salían «12.34 m\U+00b2» en vez de «12.34 m²»). Con
  su prueba (`la_cadena_utf16_cambia_los_escapes_unicode`).

Lo propio es:

- **`PROCEDENCIA.md`**: este fichero.

## Cómo actualizarla

Desde el clon del repositorio del PC, en el commit que se quiera:

```sh
git -C <repo del PC> archive <commit> librerias/lector-cad | tar -x -C <este repositorio>
```

y cambiar el commit de arriba. Después, `herramientas/pixpin-cad-android/compilar.sh` y comparar los planos y
modelos de muestra con los de antes (ver `herramientas/pixpin-cad-android/src/pc/leer.rs`, las pruebas `#[ignore]`).

## Igual que la del PC (29-nov-2026)

Copiada de vuelta del PC (`PIXPIN_PRO_WINDOWS`, `main` en `44d8f449`), como pide su `librerias/SINCRONIA.md`: `cargo fmt` y tres arreglos de clippy 1.97 (el alias `dwg::SeccionObjetos`, `indexing_slicing` permitido en las pruebas de `civil.rs` y los bits de una cabecera de prueba agrupados de cuatro en cuatro, el mismo número). No se trae el `teselar.rs.orig` ni su `compilar-android.sh` (el de aquí pide el NDK r28 o más). **El código hace lo mismo**: `cargo test --release --workspace` pasa aquí y las `.so` no se recompilan por esto (no cambia lo que hacen).
