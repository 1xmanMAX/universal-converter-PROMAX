//! **PDF** en las dos direcciones.
//!
//! * [`escribir`]: hojas maquetadas → PDF vectorial con las letras incrustadas (subconjunto),
//!   enlaces y metadatos. Es la salida de Word, PowerPoint, Excel y cronogramas a PDF.
//! * [`leer`]: PDF → hojas maquetadas, con `hayro` (Rust puro: todas las fuentes, filtros,
//!   espacios de color, JPEG 2000, JBIG2, CCITT, cifrado).
//! * [`analisis`]: hojas → documento editable (renglones, párrafos, columnas, tablas, listas,
//!   títulos), la base de PDF → Word / Excel / PowerPoint / HTML que refluye.
//! * [`rasterizar`]: una página de PDF a PNG (vistas previas y comprobaciones visuales).

pub mod analisis;
pub mod cifrado;
pub mod consenso;
pub mod escribir;
pub mod formulas;
pub mod leer;
mod pintado;
pub mod perfil;
pub mod rasterizar;

pub use escribir::hojas_a_pdf;
pub use cifrado::{Cifras, es_cifra};
pub use leer::{OpcionesLectura, pdf_a_hojas, pdf_a_hojas_cifradas};
pub use analisis::analizar;
pub use rasterizar::{elementos_a_png, pdf_a_png, pdf_a_png_con};

