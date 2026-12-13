//! # Universal Converter PROMAX
//!
//! Convierte documentos entre formatos con la mayor fidelidad posible. Toda conversión pasa por
//! uno de los dos modelos de [`ucx_modelo`]: **hojas maquetadas** (para salidas que se ven igual:
//! PDF, HTML exacto, PNG) o **documento en flujo** (para salidas que se editan: Word, Excel,
//! PowerPoint, HTML que refluye, Markdown).
//!
//! ```no_run
//! let pdf = std::fs::read("informe.pdf").unwrap();
//! let docx = ucx::convertir(&pdf, Some("informe.pdf"), ucx::Formato::Docx, &ucx::Opciones::default()).unwrap();
//! std::fs::write("informe.docx", docx).unwrap();
//! ```

pub mod convertir;
pub mod ecw;
pub mod formato;
pub mod hojas_calculo;
pub mod office;

pub use convertir::{Opciones, ModoDocx, convertir, destinos_de, hojas_de};
pub use formato::Formato;

#[derive(Debug)]
pub enum Error {
    /// No se sabe qué es el archivo.
    Desconocido,
    /// No hay camino de este formato a ese.
    SinCamino(Formato, Formato),
    Lectura(String),
    Escritura(String),
    /// Hace falta algo que no hay (Java para MPXJ...).
    Falta(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Desconocido => write!(f, "no se reconoce el formato del archivo"),
            Error::SinCamino(a, b) => write!(f, "no se puede convertir de {} a {}", a.extension(), b.extension()),
            Error::Lectura(e) => write!(f, "no se pudo leer: {e}"),
            Error::Escritura(e) => write!(f, "no se pudo escribir: {e}"),
            Error::Falta(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}
