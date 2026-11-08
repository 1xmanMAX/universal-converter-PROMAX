# OCR (crate `ucx-ocr`)

Escaneos (PDF de solo imágenes) e imágenes (PNG, JPEG, TIFF, BMP, GIF, WebP) a texto que se puede
buscar y editar, en **Rust puro** con [ocrs](https://github.com/robertknight/ocrs) + [rten](https://github.com/robertknight/rten):
sin Tesseract ni ninguna biblioteca de C, compila igual para Windows, macOS, Linux, Android e iOS.

## Los modelos

Pesan ~12 MB y **no van en git**. Se bajan con:

```sh
sh tools/ocr/obtener.sh                     # Linux, macOS (o: sh obtener.sh /otra/carpeta)
powershell -ExecutionPolicy Bypass -File tools\ocr\obtener.ps1   # Windows
```

Quedan en `tools/ocr/modelos/text-detection.onnx` y `text-recognition.onnx`. El programa los busca:

1. en la carpeta de la variable `UCX_OCR_MODELOS`;
2. en `tools/ocr/modelos/` (carpeta actual o raíz del código);
3. junto al ejecutable: su carpeta, `modelos/`, `ocr/` (y `../Resources/ocr` en un `.app`).

Para distribuir la aplicación, copie los dos `.onnx` junto al ejecutable (o en los recursos de
la app Tauri/Android/iOS y apunte `UCX_OCR_MODELOS` allí). Si faltan, el error lo dice en castellano
con las rutas probadas.

**Licencias.** El código de `ocrs` y `rten` es MIT o Apache-2.0. El diccionario de tildes
(`palabras_es.txt`, dentro del binario) sale de wordfreq: datos CC-BY-SA 4.0, misma atribución. Los **modelos** son de Robert
Knight y se publican con licencia **CC-BY-SA 4.0** (entrenados con HierText, CC-BY-SA 4.0, y datos
sintéticos): se pueden redistribuir, también en productos comerciales, **citando la autoría**
(«Modelos de OCR: ocrs, Robert Knight, CC-BY-SA 4.0») y manteniendo esa licencia para los modelos
(o sus modificaciones). No contagia al código del programa.

## Pruebas

```sh
python3 tools/ocr/generar_pruebas.py        # imágenes y PDF de prueba con su texto (.txt)
CARGO_TARGET_DIR=target/agente-ocr cargo test --release -p ucx-ocr -- --nocapture
```

Las pruebas que necesitan los modelos se saltan (avisándolo) si no están. Miden la tasa de error de
caracteres (CER) y el tiempo de cada imagen.

## Castellano

El modelo de reconocimiento de ocrs solo tiene el alfabeto latino básico (97 clases): **no tiene
á é í ó ú ñ ü ¿ ¡**. Como se entrenó enseñándole «?» para todo lo que no está en su alfabeto, lee
«canci?n», «a?o», «compa??a», «iQu?» (¡Qué). `ucx_ocr::espanol::restaurar` lo arregla, solo si la
página parece castellano, con un diccionario de ~16 000 palabras con tilde o eñe
(`crates/ucx-ocr/src/palabras_es.txt`, de [wordfreq](https://github.com/rspeer/wordfreq), datos
CC-BY-SA 4.0; se regenera con `tools/ocr/generar_diccionario.py`): «canci?n» → «canción», «est?» →
«está», «llegar?» → «llegará» solo si sigue minúscula (si no, es el signo de la pregunta), los
signos de apertura y la «y» suelta que lee «V». Con eso, en las pruebas el castellano queda igual
de bien que el inglés (CER < 1 % a 150–300 ppp). Lo que falla es lo que el modelo lee mal de verdad
(«legar» por «llegar»).

Para un castellano perfecto habría que reentrenar el modelo de reconocimiento con esos caracteres
([ocrs-models](https://github.com/robertknight/ocrs-models) trae el entrenamiento) o usar Tesseract
(`spa`), que necesita su biblioteca de C y por eso no va incluido.
