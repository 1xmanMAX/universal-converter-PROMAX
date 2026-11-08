//! **El enrutador**: de qué formato a cuál y por qué modelo intermedio.

use ucx_fuentes::Libreria;
use ucx_modelo::Hojas;

use crate::{Error, Formato};

/// Cómo se reconstruye un Word a partir de hojas fijas (un PDF).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModoDocx {
    /// Párrafos, tablas y columnas de verdad, con las medidas del original (lo editable).
    #[default]
    Flujo,
    /// Cada bloque en un cuadro anclado a su sitio exacto (lo idéntico).
    Exacto,
}

#[derive(Debug, Clone)]
pub struct Opciones {
    pub modo_docx: ModoDocx,
    /// Páginas (desde 1) a convertir; vacío = todas.
    pub paginas: Vec<usize>,
    /// HTML: hojas exactas (`true`) o texto que refluye (`false`).
    pub html_exacto: bool,
    /// Resolución de las salidas raster (PNG), en puntos por pulgada.
    pub ppp: f32,
    /// Contraseña de un PDF cifrado.
    pub contrasena: Option<String>,
}

impl Default for Opciones {
    fn default() -> Self {
        Opciones { modo_docx: ModoDocx::Flujo, paginas: Vec::new(), html_exacto: true, ppp: 150.0, contrasena: None }
    }
}

/// A qué formatos se puede convertir uno.
pub fn destinos_de(f: Formato) -> Vec<Formato> {
    use Formato::*;
    match f {
        Pdf => vec![Docx, Xlsx, Pptx, Html, Markdown, Texto, Png, Svg, Pdf],
        Docx | Pptx => vec![Pdf, Html, Png, Svg, Markdown, Texto, Docx, Pptx, Xlsx],
        Xlsx | Xls => vec![Pdf, Html, Csv, Png, Xlsx, Markdown, Texto],
        _ => vec![],
    }
}

/// Las hojas maquetadas de cualquier formato que las tenga.
pub fn hojas_de(bytes: &[u8], f: Formato, op: &Opciones, lib: &Libreria) -> Result<Hojas, Error> {
    let mut h = match f {
        Formato::Docx => crate::office::maquetar(bytes, pixpin_office::Tipo::Word, lib)?,
        Formato::Pptx => crate::office::maquetar(bytes, pixpin_office::Tipo::PowerPoint, lib)?,
        Formato::Pdf => {
            let lo = ucx_pdf::OpcionesLectura {
                contrasena: op.contrasena.clone(),
                paginas: op.paginas.iter().map(|p| p.saturating_sub(1)).collect(),
                sin_imagenes: false,
            };
            return ucx_pdf::pdf_a_hojas(bytes, &lo).map_err(Error::Lectura);
        }
        otro => return Err(Error::SinCamino(otro, Formato::Pdf)),
    };
    if !op.paginas.is_empty() {
        h.paginas = op.paginas.iter().filter_map(|&n| h.paginas.get(n.wrapping_sub(1)).cloned()).collect();
    }
    Ok(h)
}

/// Convierte `bytes` (de nombre `nombre`, si se sabe) a `destino`.
pub fn convertir(bytes: &[u8], nombre: Option<&str>, destino: Formato, op: &Opciones) -> Result<Vec<u8>, Error> {
    let lib = Libreria::global();
    let origen = Formato::detectar(bytes, nombre).ok_or(Error::Desconocido)?;
    match destino {
        Formato::Pdf => {
            let h = hojas_de(bytes, origen, op, lib)?;
            ucx_pdf::hojas_a_pdf(&h, lib).map_err(Error::Escritura)
        }
        Formato::Docx if origen != Formato::Docx => {
            let h = hojas_de(bytes, origen, op, lib)?;
            let d = ucx_pdf::analizar(&h);
            ucx_ooxml::documento_a_docx(&d, &ucx_ooxml::OpcionesDocx { exacto: op.modo_docx == ModoDocx::Exacto }, lib).map_err(Error::Escritura)
        }
        d => Err(Error::SinCamino(origen, d)),
    }
}
