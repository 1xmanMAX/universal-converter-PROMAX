//! **OCR en Rust puro** para Universal Converter PROMAX: escaneos e imágenes a texto que se puede
//! buscar y editar.
//!
//! Usa [`ocrs`](https://github.com/robertknight/ocrs) (MIT/Apache-2.0) sobre el motor de redes
//! [`rten`]: sin bibliotecas de C, compila para Windows, macOS, Linux, Android, iOS y WebAssembly.
//! Los modelos (~12 MB, CC-BY-SA 4.0) se bajan aparte: ver [`modelos`] y `tools/ocr/README.md`.
//!
//! ```text
//!  PNG/JPEG/TIFF ── imagen_a_hojas ──┐
//!                                    ├─► ocr_hojas_con(Capa::Invisible) ─► PDF buscable
//!  PDF escaneado ── pdf_a_hojas ─────┘   ocr_hojas_con(Capa::Visible)   ─► analizar ─► DOCX/TXT…
//! ```
//!
//! * [`reconocer_imagen`]: una imagen → renglones con su texto, caja, palabras y confianza.
//! * [`ocr_hojas`] / [`ocr_hojas_con`]: pone el texto reconocido en las hojas que son escaneos.
//! * [`imagen_a_hojas`]: una imagen suelta → una hoja con la imagen de fondo.
//! * [`descifrar()`]: qué letra es cada glifo de las fuentes que no lo dicen, leyendo la página.
//! * [`espanol`]: el modelo no conoce «á é í ó ú ñ ¿ ¡»; se devuelven donde no hay ambigüedad.

pub mod descifrar;
pub mod espanol;
pub mod hojas;
pub mod maqueta;
pub mod medida;
pub mod modelos;
pub mod reconocer;

pub use descifrar::descifrar;
pub use hojas::{Capa, capa_invisible_a_editable, hojas_con_capa_invisible, OpcionesOcr, es_escaneo, hojas_escaneadas, imagen_a_hojas, lineas_a_textos, lineas_a_textos_con, reconocer_editable, ocr_hojas, ocr_hojas_con, ppp_declarados};
pub use modelos::{buscar_modelos, hay_modelos};
pub use reconocer::{CajaPx, LineaOcr, PaginaOcr, PalabraOcr, reconocer_gris, reconocer_gris_con, reconocer_imagen, reconocer_pagina};
