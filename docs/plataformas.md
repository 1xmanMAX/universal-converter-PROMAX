# Plataformas: qué se ha compilado y probado de verdad

Informe de plataforma (noviembre de 2026). Hasta ahora la app, las bibliotecas y la publicación
estaban escritas pero sin compilar fuera de Linux; aquí está lo que se compiló, lo que se ejecutó,
los tamaños y cómo repetirlo. Máquina: Linux x86_64 (Ubuntu 24.04), 4 núcleos, sin Xcode ni
dispositivos. Rust 1.97, Tauri CLI 2.12, NDK r28c (28.2.13676358), JDK 21.

> Los binarios de este informe se compilaron con el perfil `release` pero con
> `CARGO_PROFILE_RELEASE_LTO=thin` y `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16` (salvo las `.so` de
> Android, con el perfil tal cual: LTO completo). Con el perfil de publicación (`lto = "fat"`,
> `codegen-units = 1`) salen algo más pequeños y tardan bastante más en compilar.

## Resumen

| Plataforma | Compilado | Ejecutado | Prueba |
|---|---|---|---|
| **Linux, app de escritorio** | ✅ `.deb` (18,4 MB) | ✅ en Xvfb, con la interfaz | Word → PDF elegido con el diálogo de GTK, vista previa y guardado con el diálogo nativo; PDF → Word exacto; tema oscuro. |
| Linux, `.AppImage` | ❌ | — | `tauri build` descarga `linuxdeploy` de GitHub y aquí la red lo bloquea (502). En CI sí se genera. |
| **App: órdenes por IPC** | ✅ | ✅ (`cargo test`) | `src-tauri/src/lib.rs`, `pruebas_ipc`: el IPC de Tauri con el runtime simulado. |
| **Android, biblioteca JNI** | ✅ arm64-v8a y x86_64 | ✅ en la JVM del anfitrión (x86_64 Linux) | Exportaciones `Java_com_forge_ucx_Ucx_*` comprobadas con `llvm-nm`; las 4 funciones llamadas desde Java. |
| **Android, app (APK)** | ✅ arm64, 39,2 MB (firmado con clave de prueba) | ❌ sin emulador | Sin KVM no arranca un emulador; `apksigner verify` y `aapt2` lo dan por bueno. |
| **Windows, CLI y DLL** | ✅ `x86_64-pc-windows-gnu` (MinGW) | ✅ con wine 9.0 | `ucx.exe informe.docx informe.pdf`: PDF **idéntico byte a byte** al de Linux; la DLL desde un programa en C. |
| **iOS** | ✅ `cargo check` `aarch64-apple-ios` (núcleo y app) | ❌ | La `.ipa` se hace en un Mac o en Actions (`ios.yml`), ver §5. |
| macOS | ❌ | ❌ | Necesita un Mac (o el CI). |

## 1. Linux: la app de escritorio (Tauri 2)

```sh
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libayatana-appindicator3-dev patchelf
npm i -g @tauri-apps/cli@2          # o: cargo install tauri-cli --version "^2" --locked
cd app && tauri build --bundles deb  # (y appimage, rpm si hay red a GitHub)
sudo apt install "./src-tauri/target/release/bundle/deb/Universal Converter PROMAX_0.1.0_amd64.deb"
```

| Pieza | Tamaño |
|---|---|
| `Universal Converter PROMAX_0.1.0_amd64.deb` | 18,4 MB (instalado: 43,6 MB) |
| `/usr/bin/ucx-app` | 44,6 MB |

El `.deb` depende solo de `libwebkit2gtk-4.1-0` y `libgtk-3-0`; instala el lanzador
(`Universal Converter PROMAX.desktop`, sección `office`) y los iconos de 32, 128 y 256 px.

**Prueba con la interfaz de verdad** ([`app/scripts/probar_escritorio.sh`](../app/scripts/probar_escritorio.sh)):
arranca `ucx-app` en Xvfb, pulsa la zona de archivos, escribe la ruta de
`pruebas/archivos/informe.docx` en el diálogo de GTK, pulsa «Convertir a PDF», «Ver» y
«Guardar…», escribe la ruta en el diálogo nativo de guardar y comprueba el PDF:

```
captura: …/01-inicio.png … 05-guardado.png
Creator:         Universal Converter PROMAX
Pages:           2
BIEN: informe.docx → resultado.pdf (63219 bytes) por la interfaz de la app
```

Visto en las capturas:

- La ventana pinta la interfaz (no el aviso «sin motor»: `window.__TAURI__` está).
- El archivo con `ñ` en el nombre (`informe año.docx`) se detecta como **Word** por su contenido;
  solo salen los destinos posibles (PDF, HTML, PNG, SVG, PowerPoint, Excel, Markdown, Texto).
- La conversión tarda 0,0–0,2 s; la vista previa del PDF usa el visor de PDF de WebKitGTK
  (2 páginas, igual que el original).
- «Guardar…» abre el diálogo de GTK con el nombre sugerido (`informe año.pdf`) y el filtro PDF, y la
  app muestra «Guardado en …».
- PDF → Word en modo **Exacto**: 6,4 KB, con las dos imágenes; tema oscuro correcto.

Notas para quien lo repita:

- Variables útiles en un X virtual: `WEBKIT_DISABLE_COMPOSITING_MODE=1 LIBGL_ALWAYS_SOFTWARE=1`.
  WebKit tarda unos segundos en pintar la primera vez.
- El campo de ruta del diálogo de GTK a veces solo completa con Intro; el script pulsa entonces el
  botón «Open»/«Save».

## 2. Las órdenes de la app por el IPC (sin ventana)

`cargo test --manifest-path app/src-tauri/Cargo.toml` (también en CI) monta la app con
`tauri::test::mock_builder()` y llama a `version`, `destinos`, `detectar` y `convertir` como lo
hace `app.js`: cuerpo crudo y cabeceras `x-ucx-nombre` (`informe%20a%C3%B1o.docx`),
`x-ucx-destino` y `x-ucx-opciones` (JSON codificado). Comprueba Word → PDF y Word → PNG
(página 1, 72 ppp), y los errores («falta el formato de destino», «página no válida»). Para poder
hacerlo, `guardar` es genérica en el runtime y las órdenes se registran en `con_ordenes()`. La app
se monta con el `tauri.conf.json` y las `capabilities/` de verdad y la petición llega desde el
origen local (`tauri://localhost`; `http://tauri.localhost` en Windows y Android), así que también
comprueba que los permisos dejan llamar a las órdenes. Resultado: 6 pruebas, todas bien; Clippy
de la app (`--all-targets`) sin avisos.

## 3. Android

### SDK y NDK (todo se descarga de dl.google.com, que es accesible)

```sh
# cmdline-tools (181 MB) → $ANDROID_HOME/cmdline-tools/latest
sdkmanager --install "ndk;28.2.13676358" "platforms;android-36" "build-tools;35.0.0" "platform-tools"
rustup target add aarch64-linux-android x86_64-linux-android armv7-linux-androideabi i686-linux-android
cargo install cargo-ndk --locked
```

### La biblioteca `libucx_ffi.so` (JNI)

```sh
export ANDROID_NDK_HOME=$ANDROID_HOME/ndk/28.2.13676358
cargo ndk -t arm64-v8a -t x86_64 -P 24 -o jniLibs build --release --locked -p ucx-ffi --features jni
llvm-nm -D --defined-only jniLibs/arm64-v8a/libucx_ffi.so | grep Java_
```

| ABI | `libucx_ffi.so` | comprimida (gzip, ≈ lo que ocupa en el APK) | Compilación |
|---|---|---|---|
| arm64-v8a | 27,0 MB | 12,6 MB | 7,5 min (LTO completo) |
| x86_64 | 32,0 MB | 13,8 MB | 11 min |

- Exporta `Java_com_forge_ucx_Ucx_{convertir,detectar,destinos,version}` y toda la ABI de C
  (`ucx_convertir`, `ucx_detectar`, `ucx_destinos`, `ucx_liberar_buffer`, `ucx_liberar_cadena`,
  `ucx_ultimo_error`, `ucx_version`).
- Solo necesita `libc.so`, `libm.so` y `libdl.so` (no `libc++_shared.so`).
- Segmentos `LOAD` alineados a 16 KB (0x4000): vale para los dispositivos con páginas de 16 KB que
  exige Google Play para Android 15+.
- cargo-ndk copia también `librten-*.so` y `libocrs-*.so` (≈ 0,4 MB cada una), restos de una
  dependencia que `libucx_ffi.so` no usa: `release.yml` ya las borra antes de empaquetar.

**Probada en la JVM**: la misma biblioteca compilada para el anfitrión (`cargo build -p ucx-ffi
--features jni`) cargada desde una clase Java `com.forge.ucx.Ucx` con las mismas firmas que
`bindings/kotlin/Ucx.kt`:

```
version = 0.1.0
detectar = docx                                   (nombre «informe año.docx»)
destinos(docx) = ["pdf","html","png","svg","pptx","xlsx","md","txt"]
pdf = 63219 bytes, cabecera %PDF-                 (el mismo PDF que en Linux y Windows)
excepción esperada: no se puede convertir de txt a pdf
excepción esperada: formato de destino desconocido: «nada»
```

Los errores llegan como `IllegalStateException`, como dice `bindings/README.md`.

### La app Android (Tauri)

Sí se compila y se empaqueta (solo arm64, `--target aarch64`):

```sh
cd app
npm ci                                            # la CLI de Tauri de app/package.json
npm run tauri -- android init --ci                # crea src-tauri/gen/android (no va al repositorio)
sh scripts/iconos_movil.sh                        # el icono de la app (init deja el de Tauri)
npm run tauri -- android build --apk --target aarch64 --ci --features ocr-incrustado
```

| Pieza | Tamaño |
|---|---|
| `app-universal-release-unsigned.apk` (arm64-v8a) | 39,2 MB |
| `lib/arm64-v8a/libucx_app_lib.so` dentro | 37,5 MB (sin comprimir) |
| `classes.dex` | 1,5 MB |

`aapt2 dump badging`: paquete `com.forge.ucx`, versión 0.1.0 (código 1000), `minSdk` 24,
`targetSdk`/`compileSdk` 37, etiqueta «Universal Converter PROMAX». Alineado (`zipalign -P 16`)
y firmado con una clave de prueba, `apksigner verify` lo da por bueno (esquemas v2 y v3).
Gradle 9.6.1 y el plugin de Android 9.3.1 instalan solos `platforms;android-37.0` y
`build-tools;36.0.0`.

Tres tropiezos, ya resueltos o documentados:

1. **La CLI global no vale para Android.** Con `tauri` instalado aparte, `android init` genera un
   `BuildTask.kt` que ejecuta `node tauri android android-studio-script` y Gradle falla con
   `Cannot find module …/src-tauri/tauri`. Con `app/package.json` (nuevo) y `npm run tauri`, el
   proyecto llama a `npm run -- tauri …` y funciona. `release.yml` ya lo hace así.
2. En esta red, `repo.maven.apache.org` responde **429 Too Many Requests**; se usó un script de
   inicio de Gradle (`$GRADLE_USER_HOME/init.d/`) que cambia Maven Central por el espejo de Google
   (`maven-central.storage-download.googleapis.com`). En GitHub Actions no hace falta.
3. El envoltorio de Gradle se rindió a los 10 s descargando la distribución (140 MB) por el proxy;
   subir `networkTimeout` en `gen/android/gradle/wrapper/gradle-wrapper.properties` lo arregla.

**No se ha ejecutado**: esta máquina no tiene KVM (`/dev/kvm` no existe, la CPU no expone
`vmx`/`svm`), así que un emulador x86_64 no arranca con aceleración y las imágenes arm64 no corren
en un anfitrión x86_64. Para probarlo: `adb install` en un teléfono, o el emulador en una máquina
con KVM y `--target x86_64`.

### Lo que falta en un dispositivo Android real

- Instalar el APK firmado y convertir con el selector del sistema (URI `content://` al abrir y al
  guardar con `tauri-plugin-fs`).
- Vista previa de PDF: Android WebView no tiene visor; la app enseña la página 1 como imagen.
- Memoria y tiempo con archivos grandes en un teléfono de gama media.
- La `.so` cargada desde Kotlin dentro de PixPin (`System.loadLibrary("ucx_ffi")`).

## 4. Windows (compilado cruzado con MinGW, probado con wine)

```sh
sudo apt install mingw-w64 wine64
rustup target add x86_64-pc-windows-gnu
cargo build --release --locked --target x86_64-pc-windows-gnu -p ucx-cli -p ucx-ffi
/usr/lib/wine/wine64 target/x86_64-pc-windows-gnu/release/ucx.exe informe.docx informe.pdf
```

| Pieza | Tamaño |
|---|---|
| `ucx.exe` | 36,8 MB |
| `ucx_ffi.dll` | 48,4 MB (exporta las 7 funciones `ucx_*`) |
| `libucx_ffi.dll.a` | 5 KB (biblioteca de importación de MinGW) |

La DLL solo importa DLL del sistema (`KERNEL32`, `msvcrt`, `ntdll`, `USERENV`, `WS2_32`,
`bcryptprimitives`, `api-ms-win-core-synch`): no hace falta repartir `libgcc`/`libwinpthread`.

Con wine 9.0:

```
ucx 0.1.0
✔ informe.docx → informe.pdf (22 ms)          ← idéntico byte a byte al PDF de Linux
✔ informe.pdf → informe.docx (11 ms)
✔ presupuesto.xlsx → .\presupuesto.pdf (4 ms)
```

Y un programa en C compilado con `x86_64-w64-mingw32-gcc` contra `ucx.h` + `libucx_ffi.dll.a`
(con `__declspec(dllimport)`) detecta, lista destinos, convierte la página 1 a PDF (61 619 bytes,
1 página) y lee el error por hilo (`formato de destino desconocido: «nada»`).

Falta en un Windows de verdad: la versión MSVC (`x86_64-pc-windows-msvc`, la que publica el CI,
con `ucx_ffi.dll.lib`), la app Tauri con WebView2 (instaladores `.msi`/NSIS), rutas con letras
de unidad y nombres con acentos en la consola de Windows, y Windows en ARM64.

## 5. iOS y macOS

Apple solo deja compilar y firmar apps de iPhone en un Mac con Xcode. Desde Linux se comprueba
que el código es válido para iOS; la `.ipa` sale de un Mac propio o de GitHub Actions.

### Compilar la app

En un Mac con Xcode (el script instala lo demás):

```sh
sh app/scripts/ios.sh simulador    # dist/UCX-simulador.app
sh app/scripts/ios.sh ipa          # dist/UniversalConverterPROMAX-ios-sin-firmar.ipa
APPLE_DEVELOPMENT_TEAM=ABCDE12345 sh app/scripts/ios.sh firmada   # dist/UniversalConverterPROMAX-ios.ipa
sh app/scripts/probar_ios.sh       # convierte dentro del simulador, compara con macOS y arranca la app
```

Sin Mac: en GitHub, **Actions → App iOS → Run workflow** (`.github/workflows/ios.yml`). Deja la
`.ipa` sin firmar y una captura de la app en el simulador. Se lanza a mano porque en un repositorio
privado cada minuto de macOS descuenta 10 del cupo.

### Instalarla en un iPhone

| Vía | Hace falta | Dura |
|---|---|---|
| `.ipa` sin firmar + [Sideloadly](https://sideloadly.io) o AltStore, desde Windows o Mac | un Apple ID gratuito | 7 días; se renueva con el mismo programa |
| `ios.sh firmada` | cuenta de Apple Developer (de pago) | 1 año |
| TestFlight / App Store (`UCX_EXPORTAR=app-store-connect`) | la misma cuenta | sin límite en la App Store |

### Lo que la app hace distinto en iOS

- **Guardar**: iOS no da una ruta donde escribir, exporta un archivo ya hecho. Se prepara entero
  antes de abrir el selector, así llega completo también a iCloud Drive o Google Drive.
- **Abrir en…**: `src-tauri/Info.ios.plist` declara los formatos (también MPP, DWG, DXF, BC3, que iOS
  no conoce) y `RunEvent::Opened` los pasa a la interfaz por la orden `abierto`.
- **Vista previa de PDF** por páginas (WKWebView solo enseña la primera de un PDF incrustado).
- **Compartir** cuando el sistema lo ofrece, campos de 16 px (sin zoom al tocarlos), botones de 44 px,
  y conversiones de una en una por el límite de memoria.
- El OCR va dentro del binario (`--features ocr-incrustado`).

### Qué está comprobado

| | Desde Linux | Queda para un Mac / iPhone |
|---|---|---|
| Núcleo (`ucx-ffi`) y app (`ucx_app_lib`) | ✅ `cargo check` para `aarch64-apple-ios` | compilar, enlazar |
| Órdenes nuevas | ✅ pruebas por IPC con el runtime simulado | |
| Interfaz | ✅ Chromium imitando iPhone 14 e iPad Pro (`probar_ui.js`) | WebKit de verdad |
| Selector de archivos, «Abrir en…», Compartir, firma | — | todo |

El `cargo check` de la app usa un compilador de C vacío para un archivo Objective-C de una dependencia
(necesita el SDK de Apple); el código Rust sí se comprueba entero.

## 6. CI

- `ci.yml` corre también en `push` a `claude/**` (y a mano con `workflow_dispatch`). Trabajos:
  pruebas en Linux, Windows y macOS (`release` sin LTO completo, más rápido), Clippy del
  workspace y de la app, la app (pruebas por IPC + interfaz en Chromium con Playwright), y
  comprobaciones de Android (`cargo ndk … check --features jni`) e iOS (`cargo check`).
  Todos con `Swatinem/rust-cache@v2`; la app tiene su propio workspace (`app/src-tauri -> target`).
- Los modelos de OCR (`tools/ocr/modelos/*.onnx`) y MPXJ (`tools/mpxj/lib`) no están en el
  repositorio: sus pruebas se omiten solas.
- `release.yml`: `macos-13` ya no existe (x86_64 de macOS se compila cruzado desde
  `macos-latest`); nombres de archivo sin `/` cuando se lanza a mano desde una rama
  (`claude/...`); caché para las apps; el APK se adjunta a la publicación; se quitan las `.so`
  sobrantes de Android.
- Validados con `yaml.safe_load` y [actionlint](https://github.com/rhysd/actionlint) 1.7.7 (sin
  avisos).
