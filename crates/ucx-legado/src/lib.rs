//! **Los formatos de los demás a OOXML fiel**: ODF (texto, hoja de cálculo, presentación), RTF,
//! Word 97-2003 (`.doc`), PowerPoint 97-2003 (`.ppt`), HTML y Markdown se convierten en un
//! `.docx`, `.xlsx` o `.pptx` con sus estilos, y el motor de PixPin (que maqueta OOXML como
//! Office) hace el resto: PDF, HTML exacto, PNG...
//!
//! Todo en Rust puro y con límites: una entrada cortada o hostil da un error, nunca un pánico.

#![allow(clippy::type_complexity, clippy::too_many_arguments)]

pub mod doc;
pub mod docx;
pub mod html;
pub mod modelo;
mod odf;
pub mod odp;
#[cfg(feature = "xlsx")]
pub mod ods;
pub mod odt;
pub mod ppt;
pub mod pptx;
pub mod rtf;
mod zipw;

/// HTML (cualquier juego de caracteres) a Word, con A4, márgenes de 2,5 cm, Calibri 11 y títulos.
pub fn html_a_docx(bytes: &[u8]) -> Result<Vec<u8>, String> {
    proteger(|| docx::escribir(&html::html_a_doc(bytes)))
}

/// Markdown (CommonMark con tablas) a Word, pasando por HTML.
pub fn markdown_a_docx(md: &str) -> Result<Vec<u8>, String> {
    proteger(|| docx::escribir(&html::html_a_doc(html::markdown_a_html(md).as_bytes())))
}

/// Ejecuta un lector atrapando cualquier pánico imprevisto (un error, nunca una caída).
pub(crate) fn proteger<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => Err("el archivo está dañado o no se pudo leer".into()),
    }
}

/// OpenDocument de texto (`.odt`, también `.fodt`) a Word.
pub fn odt_a_docx(bytes: &[u8]) -> Result<Vec<u8>, String> {
    proteger(|| docx::escribir(&odt::odt_a_doc(bytes)?))
}

/// RTF a Word.
pub fn rtf_a_docx(bytes: &[u8]) -> Result<Vec<u8>, String> {
    proteger(|| docx::escribir(&rtf::rtf_a_doc(bytes)?))
}

/// OpenDocument de presentación (`.odp`, también `.fodp`) a PowerPoint (lo mejor posible).
pub fn odp_a_pptx(bytes: &[u8]) -> Result<Vec<u8>, String> {
    proteger(|| pptx::escribir(&odp::odp_a_presentacion(bytes)?))
}
/// Word 97-2003 (`.doc`) a Word.
pub fn doc_a_docx(bytes: &[u8]) -> Result<Vec<u8>, String> {
    proteger(|| docx::escribir(&doc::doc_a_doc(bytes)?))
}
/// PowerPoint 97-2003 (`.ppt`) a PowerPoint (lo mejor posible: texto con su formato, formas
/// e imágenes de cada diapositiva).
pub fn ppt_a_pptx(bytes: &[u8]) -> Result<Vec<u8>, String> {
    proteger(|| pptx::escribir(&ppt::ppt_a_presentacion(bytes)?))
}

/// OpenDocument de hoja de cálculo (`.ods`, también `.fods`) a Excel.
#[cfg(feature = "xlsx")]
pub fn ods_a_xlsx(bytes: &[u8]) -> Result<Vec<u8>, String> {
    proteger(|| ucx_ooxml::libro_a_xlsx(&ods::ods_a_libro(bytes)?))
}
