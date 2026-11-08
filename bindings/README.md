# Enlaces: usar el núcleo `ucx` desde otras plataformas

Todo sale de un solo crate, [`crates/ucx-ffi`](../crates/ucx-ffi), que compila a la vez como
`cdylib` (`.so` / `.dylib` / `.dll`), `staticlib` (`.a` / `.lib`) y `rlib`:

| Pieza | Dónde | Para |
|---|---|---|
| ABI de C | `crates/ucx-ffi/include/ucx.h` (+ `module.modulemap`) | C, C++, Swift, C#, Python (ctypes)... |
| JNI (`--features jni`) | `crates/ucx-ffi/src/jni.rs` | Android (Kotlin/Java) |
| Kotlin | [`kotlin/Ucx.kt`](kotlin/Ucx.kt) | `com.forge.ucx.Ucx` |
| Swift | [`swift/Ucx.swift`](swift/Ucx.swift) | iOS / macOS |

## La ABI de C en una página

```c
#include "ucx.h"

UcxBuffer out = {0};
int r = ucx_convertir(datos, len, "informe.pdf", "docx", "{\"modo_docx\":\"exacto\",\"paginas\":\"1-3\"}", &out);
if (r == UCX_OK) {
    fwrite(out.datos, 1, out.len, f);
    ucx_liberar_buffer(&out);
} else {
    char *e = ucx_ultimo_error();      /* por hilo */
    fprintf(stderr, "ucx (%d): %s\n", r, e);
    ucx_liberar_cadena(e);
}

char *ext  = ucx_detectar(datos, len, "x.pdf");   /* "pdf" o NULL */
char *dest = ucx_destinos("pdf");                 /* ["docx","xlsx",...] */
ucx_liberar_cadena(ext); ucx_liberar_cadena(dest);
```

Opciones (JSON, todo opcional): `modo_docx` (`"flujo"` = editable, `"exacto"` = idéntico),
`paginas` (`[1,2]` o `"1-3,5"`; vacío = todas), `html_exacto` (bool), `ppp` (número),
`contrasena` (texto). Ningún pánico de Rust cruza la frontera: se devuelve `UCX_ERR_PANICO`.

## Android (cargo-ndk → `jniLibs`)

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk
export ANDROID_NDK_HOME=$ANDROID_HOME/ndk/<versión>

cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 -P 24 \
    -o app/src/main/jniLibs \
    build --release -p ucx-ffi --features jni
```

Eso deja `jniLibs/<abi>/libucx_ffi.so` (arm64-v8a: 27 MB, 12,6 MB comprimida en el APK; solo
necesita `libc`, `libm` y `libdl`, y sus segmentos van alineados a 16 KB, como pide Android 15).
cargo-ndk copia también `librten-*.so` y `libocrs-*.so`, que deja de paso una dependencia:
`libucx_ffi.so` no las usa, bórrelas (`find jniLibs -name '*.so' ! -name libucx_ffi.so -delete`). Copie `bindings/kotlin/Ucx.kt` en
`app/src/main/java/com/forge/ucx/Ucx.kt` (el paquete **debe** ser `com.forge.ucx`: los nombres
JNI exportados son `Java_com_forge_ucx_Ucx_*`) y:

```kotlin
val docx = withContext(Dispatchers.Default) {
    Ucx.convertir(bytesPdf, "informe.pdf", "docx", Ucx.Opciones(modoDocx = Ucx.ModoDocx.EXACTO))
}
```

Los errores llegan como `IllegalStateException` con el mensaje del núcleo.

### Integrarlo en PixPin Android (`com.forge.pixpin`)

PixPin ya carga sus propias bibliotecas Rust por JNI, así que `ucx` entra como una `.so` más:

1. Compile con el comando de arriba y ponga la salida en el `jniLibs` del módulo de PixPin
   (`-o <pixpin>/app/src/main/jniLibs`). Conviva sin conflicto con las `.so` de PixPin porque
   tiene nombre propio (`libucx_ffi.so`).
2. Añada `Ucx.kt` **en su paquete `com.forge.ucx`** (no lo mueva a `com.forge.pixpin`, o cambie
   los nombres `Java_com_forge_ucx_Ucx_*` en `jni.rs`). Kotlin admite varios paquetes en un
   mismo módulo.
3. `System.loadLibrary("ucx_ffi")` se hace solo en el `init` del objeto `Ucx`.
4. Ejemplo: exportar un proyecto `.pixpin` o un lienzo Excalidraw a PDF desde el menú de
   compartir: `Ucx.convertir(bytes, "lienzo.excalidraw", "pdf")` en un `Dispatchers.Default`, y
   el resultado a un `ActivityResultContracts.CreateDocument("application/pdf")`.
5. Si PixPin y ucx comparten dependencias Rust y quiere una sola `.so`, la alternativa es
   depender de `ucx-ffi` (como `rlib`, `features = ["jni"]`) desde el crate JNI de PixPin: las
   exportaciones `Java_com_forge_ucx_*` quedarán en su biblioteca y `Ucx.kt` debe cargar ésa
   (cambie el `loadLibrary`).

Tamaño: el perfil `release` del workspace ya usa `lto = "fat"`, `codegen-units = 1` y
`strip = true`. Para Android conviene además `opt-level = "z"` si el tamaño importa más que la
velocidad.

## iOS (XCFramework)

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios
cargo build --release -p ucx-ffi --target aarch64-apple-ios
cargo build --release -p ucx-ffi --target aarch64-apple-ios-sim
cargo build --release -p ucx-ffi --target x86_64-apple-ios
lipo -create target/aarch64-apple-ios-sim/release/libucx_ffi.a \
             target/x86_64-apple-ios/release/libucx_ffi.a \
     -output target/libucx_ffi-sim.a
xcodebuild -create-xcframework \
    -library target/aarch64-apple-ios/release/libucx_ffi.a -headers crates/ucx-ffi/include \
    -library target/libucx_ffi-sim.a                       -headers crates/ucx-ffi/include \
    -output UcxFFI.xcframework
```

Arrastre `UcxFFI.xcframework` a Xcode (o declárelo como `binaryTarget` en un `Package.swift`),
añada `bindings/swift/Ucx.swift` y:

```swift
let docx = try Ucx.convertir(pdf, nombre: "informe.pdf", destino: "docx")
```

`include/module.modulemap` expone la cabecera como el módulo `UcxFFI`. Para macOS es lo mismo
con `aarch64-apple-darwin` / `x86_64-apple-darwin`.

## Windows (DLL)

```powershell
cargo build --release -p ucx-ffi
# target\release\ucx_ffi.dll + ucx_ffi.dll.lib (importación) + ucx_ffi.lib (estática)
```

Desde Linux se puede compilar cruzado con MinGW (`sudo apt install mingw-w64`,
`rustup target add x86_64-pc-windows-gnu`, `cargo build --release -p ucx-cli -p ucx-ffi --target
x86_64-pc-windows-gnu`): sale `ucx_ffi.dll` + `libucx_ffi.dll.a` (importación para MinGW).

Enlace con `ucx_ffi.dll.lib` e incluya `ucx.h` (que declara `__declspec(dllimport)`); para
enlazar la estática defina `UCX_STATIC` y añada `ws2_32.lib userenv.lib ntdll.lib bcrypt.lib`.
Desde C#:

```csharp
[DllImport("ucx_ffi", CallingConvention = CallingConvention.Cdecl)]
static extern int ucx_convertir(byte[] e, UIntPtr len, string nombre, string destino, string op, out UcxBuffer s);
```

## Linux / macOS

```sh
cargo build --release -p ucx-ffi
cc demo.c -Icrates/ucx-ffi/include -Ltarget/release -lucx_ffi -o demo
```

## Pruebas

`cargo test -p ucx-ffi` llama a las funciones `extern "C"` desde Rust (punteros nulos, JSON
malo, errores por hilo, pánicos atrapados, liberar dos veces lo vacío, una conversión real).
`cargo check -p ucx-ffi --features jni` comprueba las exportaciones JNI.

Lo verificado en cada plataforma (tamaños, exportaciones, pruebas con wine y con la JVM): [docs/plataformas.md](../docs/plataformas.md).
