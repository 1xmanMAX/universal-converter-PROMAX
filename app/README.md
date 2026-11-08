# Universal Converter PROMAX — la app

Una sola app (Tauri 2) para **Windows, macOS, Linux, Android e iOS** sobre el núcleo `ucx`.

```
app/
├── ui/                 interfaz: HTML/CSS/JS sin marcos ni compilación (frontendDist)
│   ├── index.html
│   ├── estilos.css     claro/oscuro, adaptable a teléfonos
│   └── app.js          lotes, destinos válidos, opciones, progreso, guardar, vista previa
├── src-tauri/          crate `ucx-app` (workspace propio; NO es miembro del workspace raíz)
│   ├── src/lib.rs      órdenes: detectar, destinos, convertir, guardar, version
│   ├── tauri.conf.json identificador com.forge.ucx, todos los paquetes, móvil
│   ├── capabilities/   permisos (diálogos y escritura de archivos)
│   └── icons/          generados con scripts/generar_iconos.py
└── scripts/
    ├── generar_iconos.py       iconos PNG/ICO/ICNS con Pillow
    ├── probar_ui.js            prueba de la interfaz en Chromium (Playwright, núcleo simulado)
    └── probar_escritorio.sh    prueba de humo de la app compilada (Xvfb + xdotool, núcleo real)
```

## Qué hace

- Suelte uno o varios archivos (o púlselos para elegirlos). Cada uno muestra el formato
  **detectado por su contenido** (no por la extensión).
- Solo aparecen los destinos posibles (`ucx::destinos_de`); en un lote mixto, cada botón dice
  para cuántos archivos vale (`2/3`) y los demás se omiten con su motivo.
- Opciones: Word **Editable** (párrafos y tablas de verdad) o **Exacto** (cada bloque en su
  sitio); páginas (`1-3, 5`); contraseña de PDF; HTML exacto/fluido; resolución de PNG.
- Las conversiones corren en el grupo de hilos bloqueantes (`spawn_blocking`), hasta 3 a la
  vez, con progreso por archivo.
- **Guardar…** abre el diálogo nativo (en Android/iOS, el selector del sistema) y escribe con
  `tauri-plugin-fs` (que entiende las URI `content://` de Android).
- Vista previa de HTML (en un `iframe` aislado, sin scripts), PDF (`<object>`, o la página 1
  como imagen donde no hay visor de PDF, p. ej. Android) e imágenes.
- Abierta en un navegador sin Tauri, la interfaz lo dice y no intenta convertir.

Los bytes viajan **crudos** por IPC (cuerpo binario + cabeceras `x-ucx-*`), no como JSON.

## Requisitos

- Rust estable (≥ 1.92) y la CLI de Tauri 2: `cd app && npm ci` (la de `package.json`; use
  `npm run tauri --` en lugar de `cargo tauri`) o `cargo install tauri-cli --version "^2" --locked`.
  Para **Android** use una de esas dos, no una CLI instalada con `npm i -g`: el proyecto de Gradle
  que genera `android init` vuelve a llamar a la CLI y con la global busca `node tauri`, que no
  existe.
- Linux: `sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libayatana-appindicator3-dev`
- Windows: WebView2 (viene con Windows 10/11) y las herramientas de compilación de MSVC.
- macOS/iOS: Xcode.
- Android: Android Studio (SDK + NDK), `JAVA_HOME` (JDK 17), `ANDROID_HOME` y `NDK_HOME`, y
  `rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android`.

## Escritorio

```sh
cd app
cargo tauri dev            # ventana con recarga de la interfaz
cargo tauri build          # instaladores: .msi/.exe, .dmg/.app, .deb/.rpm/.AppImage
```

`cargo tauri build` usa el perfil `release` de `src-tauri/Cargo.toml` (LTO completo).

## Android

```sh
cd app
cargo tauri android init           # una vez: crea src-tauri/gen/android
cargo tauri android dev            # en un emulador o dispositivo conectado
cargo tauri android build --apk    # o --aab para Google Play
```

El APK sin firmar queda en `src-tauri/gen/android/app/build/outputs/apk/`. Para firmarlo,
configure `keystore.properties` en `gen/android` (ver la guía de Tauri sobre firma en Android).

## iOS

```sh
cd app
cargo tauri ios init               # una vez: crea src-tauri/gen/apple (proyecto de Xcode)
cargo tauri ios dev                # simulador o dispositivo
cargo tauri ios build              # .ipa (necesita un equipo de desarrollo en Xcode)
```

## Iconos

```sh
python3 app/scripts/generar_iconos.py      # 32x32, 128x128, 128x128@2x, icon.png, .ico, .icns, Square*
# o, a partir de un diseño propio (genera también los de Android e iOS):
cd app && cargo tauri icon mi-icono-1024.png
```

## Pruebas

```sh
cargo test --manifest-path app/src-tauri/Cargo.toml        # opciones, páginas, URI y las órdenes por IPC
npm i --no-save playwright && npx playwright install chromium
node app/scripts/probar_ui.js /tmp/capturas                 # interfaz con el núcleo simulado
```

`probar_ui.js` comprueba la detección, los destinos válidos, las opciones enviadas al núcleo
(con nombres con `ñ`), los omitidos y los errores, la vista previa sin scripts y que no haya
desplazamiento horizontal, y deja capturas de escritorio (1280×800) y teléfono (390×844) en
claro y oscuro.

Las pruebas de `src-tauri` llaman a las órdenes **a través del IPC de Tauri** con el runtime
simulado (`tauri::test`, sin ventana): los mismos cuerpos crudos y cabeceras `x-ucx-*` que manda
`app.js`, con un `.docx` real convertido a PDF y a PNG y los errores de opciones.

Prueba de humo de la app de escritorio ya compilada, con la interfaz y el núcleo de verdad
(Linux; elige `pruebas/archivos/informe.docx` en el diálogo de GTK, lo pasa a PDF, lo
previsualiza y lo guarda con el diálogo nativo):

```sh
sudo apt install xvfb xdotool imagemagick poppler-utils
app/scripts/probar_escritorio.sh ucx-app /tmp/capturas-escritorio   # o la ruta del binario
```

Lo que se ha compilado y probado en cada sistema está en [docs/plataformas.md](../docs/plataformas.md).
