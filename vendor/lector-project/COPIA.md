# Esta copia

Copia del crate núcleo `lector-project` de PinDesk (`pixpin_pro_android/librerias/lector-project/crates/lector-project`,
commit `7bcd5324` del 9-dic-2026), del mismo autor que el conversor y usado con su permiso. Licencia
propietaria de PinDesk (`LICENSE`); procedencia del código en `PROCEDENCIA.md`.

Se copió solo el núcleo (`src/`, `tests/`, `README.md`): sin la FFI en C/JNI, sin la herramienta de
volcado, sin `target/` ni los guiones de Android. El `Cargo.toml` es propio de esta copia (paquete
suelto, sin el `[workspace]` de PinDesk; aquí es miembro del espacio de trabajo del conversor). El código
no se ha tocado: para actualizar, se vuelve a copiar `src/` y `tests/`.

Sin `unsafe` y sin dependencias de sistema: compila igual para Windows, Linux, macOS, Android, iOS y Wasm.
