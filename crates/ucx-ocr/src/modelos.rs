//! **Dónde están los modelos** y el motor de OCR, cargado una sola vez.
//!
//! Los modelos de `ocrs` (detección y reconocimiento, ~12 MB en ONNX) no van en git: se bajan con
//! `tools/ocr/obtener.sh` (o `obtener.ps1` en Windows). Se buscan, por orden:
//!
//! 1. la carpeta de la variable de entorno `UCX_OCR_MODELOS`;
//! 2. `tools/ocr/modelos/` (desde la carpeta actual y desde la raíz del código, para desarrollo);
//! 3. junto al ejecutable: su carpeta, `modelos/` y `ocr/` dentro de ella (y `../Resources/ocr`
//!    en un paquete de macOS).
//!
//! En cada carpeta valen `text-detection.onnx` + `text-recognition.onnx` (o `.rten`).
//!
//! Con la función `modelos-incrustados` los modelos van además dentro del binario y se usan cuando
//! no se encuentra ninguna carpeta (la app de Android y el paquete de Windows).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ocrs::{OcrEngine, OcrEngineParams};

pub const DETECCION: &str = "text-detection";
pub const RECONOCIMIENTO: &str = "text-recognition";

/// El alfabeto del modelo de `ocrs`, igual que el suyo pero con «€» donde `ocrs` pone una «E» de
/// relleno (la clase del euro existe en el modelo; `ocrs` la escribe como «E»).
const ALFABETO: &str = " 0123456789!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~€ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// Las carpetas donde se buscan los modelos, en orden.
pub fn carpetas_candidatas() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(d) = std::env::var_os("UCX_OCR_MODELOS") {
        v.push(PathBuf::from(d));
    }
    v.push(PathBuf::from("tools/ocr/modelos"));
    v.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/ocr/modelos"));
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        v.push(dir.join("modelos"));
        v.push(dir.join("ocr"));
        v.push(dir.join("../Resources/ocr"));
        v.push(dir.clone());
    }
    v
}

fn modelo_en(dir: &Path, nombre: &str) -> Option<PathBuf> {
    ["onnx", "rten"].iter().map(|ext| dir.join(format!("{nombre}.{ext}"))).find(|p| p.is_file())
}

/// Las rutas de los dos modelos, o un error en castellano que dice qué hacer.
pub fn buscar_modelos() -> Result<(PathBuf, PathBuf), String> {
    let carpetas = carpetas_candidatas();
    for d in &carpetas {
        if let (Some(det), Some(rec)) = (modelo_en(d, DETECCION), modelo_en(d, RECONOCIMIENTO)) {
            return Ok((det, rec));
        }
    }
    let lista: Vec<String> = carpetas.iter().map(|d| format!("  · {}", d.display())).collect();
    Err(format!(
        "No se encuentran los modelos de OCR (text-detection.onnx y text-recognition.onnx).\n\
         Descárguelos con «sh tools/ocr/obtener.sh» (Windows: «powershell tools/ocr/obtener.ps1»)\n\
         o indique su carpeta en la variable de entorno UCX_OCR_MODELOS. Se buscaron en:\n{}",
        lista.join("\n")
    ))
}

#[cfg(feature = "modelos-incrustados")]
static INCRUSTADOS: Option<(&[u8], &[u8])> =
    Some((include_bytes!(env!("UCX_OCR_DET_INCRUSTADO")), include_bytes!(env!("UCX_OCR_REC_INCRUSTADO"))));
#[cfg(not(feature = "modelos-incrustados"))]
static INCRUSTADOS: Option<(&[u8], &[u8])> = None;

/// `true` si los modelos están disponibles (sin cargarlos): en una carpeta o dentro del binario.
pub fn hay_modelos() -> bool {
    INCRUSTADOS.is_some() || buscar_modelos().is_ok()
}

static MOTOR: OnceLock<Result<OcrEngine, String>> = OnceLock::new();

/// El motor de OCR, cargado la primera vez que se pide (unos 50 ms) y compartido entre hilos.
pub fn motor() -> Result<&'static OcrEngine, String> {
    MOTOR
        .get_or_init(|| {
            let (det, rec) = match (buscar_modelos(), INCRUSTADOS) {
                (Ok((det, rec)), _) => {
                    let cargar = |p: &Path| rten::Model::load_file(p).map_err(|e| format!("No se pudo cargar el modelo de OCR {}: {e}", p.display()));
                    (cargar(&det)?, cargar(&rec)?)
                }
                (Err(_), Some((det, rec))) => {
                    let cargar = |b: &'static [u8]| rten::Model::load_static_slice(b).map_err(|e| format!("No se pudo cargar el modelo de OCR incrustado: {e}"));
                    (cargar(det)?, cargar(rec)?)
                }
                (Err(e), None) => return Err(e),
            };
            OcrEngine::new(OcrEngineParams { detection_model: Some(det), recognition_model: Some(rec), alphabet: Some(ALFABETO.into()), ..Default::default() })
                .map_err(|e| format!("No se pudo iniciar el motor de OCR: {e}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}
