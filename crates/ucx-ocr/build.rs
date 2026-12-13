//! Con la función `modelos-incrustados`, localiza los dos modelos de OCR para `include_bytes!`.
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=UCX_OCR_MODELOS");
    if std::env::var_os("CARGO_FEATURE_MODELOS_INCRUSTADOS").is_none() {
        return;
    }
    let raiz = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../tools/ocr/modelos");
    let mut carpetas: Vec<PathBuf> = std::env::var_os("UCX_OCR_MODELOS").map(PathBuf::from).into_iter().collect();
    carpetas.push(raiz);
    let buscar = |d: &Path, n: &str| ["onnx", "rten"].iter().map(|e| d.join(format!("{n}.{e}"))).find(|p| p.is_file());
    for d in &carpetas {
        if let (Some(det), Some(rec)) = (buscar(d, "text-detection"), buscar(d, "text-recognition")) {
            let det = det.canonicalize().unwrap();
            let rec = rec.canonicalize().unwrap();
            println!("cargo:rerun-if-changed={}", det.display());
            println!("cargo:rerun-if-changed={}", rec.display());
            println!("cargo:rustc-env=UCX_OCR_DET_INCRUSTADO={}", det.display());
            println!("cargo:rustc-env=UCX_OCR_REC_INCRUSTADO={}", rec.display());
            return;
        }
    }
    panic!(
        "La función «modelos-incrustados» necesita los modelos de OCR: ejecute «sh tools/ocr/obtener.sh» \
         o indique su carpeta en UCX_OCR_MODELOS. Se buscaron en: {carpetas:?}"
    );
}
