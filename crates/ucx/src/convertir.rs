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
        Pdf => vec![Docx, Xlsx, Pptx, Html, Markdown, Texto, Png, Pdf],
        Docx => vec![Pdf, Html, Png, Pptx, Xlsx, Markdown, Texto],
        Pptx => vec![Pdf, Html, Png, Docx, Markdown, Texto],
        Xlsx | Xls => vec![Pdf, Html, Csv, Xlsx, Png, Docx, Markdown, Texto],
        _ => vec![],
    }
}

/// Las hojas maquetadas de cualquier formato que las tenga.
pub fn hojas_de(bytes: &[u8], f: Formato, op: &Opciones, lib: &Libreria) -> Result<Hojas, Error> {
    let mut h = match f {
        Formato::Docx => crate::office::maquetar(bytes, pixpin_office::Tipo::Word, lib)?,
        Formato::Pptx => crate::office::maquetar(bytes, pixpin_office::Tipo::PowerPoint, lib)?,
        Formato::Xlsx | Formato::Xls => crate::hojas_calculo::maquetar(bytes, lib)?,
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

/// El documento editable (análisis de maquetación de las hojas).
pub fn documento_de(bytes: &[u8], f: Formato, op: &Opciones, lib: &Libreria) -> Result<ucx_modelo::Documento, Error> {
    Ok(ucx_pdf::analizar(&hojas_de(bytes, f, op, lib)?))
}

/// Varios archivos en un ZIP (una imagen por página).
fn zip_de(archivos: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, Error> {
    use std::io::Write;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (n, d) in archivos {
            z.start_file(n, o).map_err(|e| Error::Escritura(e.to_string()))?;
            z.write_all(&d).map_err(|e| Error::Escritura(e.to_string()))?;
        }
        z.finish().map_err(|e| Error::Escritura(e.to_string()))?;
    }
    Ok(buf.into_inner())
}

fn titulo(nombre: Option<&str>, h: Option<&ucx_modelo::Meta>) -> String {
    h.and_then(|m| m.titulo.clone())
        .or_else(|| nombre.map(|n| std::path::Path::new(n).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()))
        .unwrap_or_else(|| "Documento".into())
}

/// Convierte `bytes` (de nombre `nombre`, si se sabe) a `destino`.
pub fn convertir(bytes: &[u8], nombre: Option<&str>, destino: Formato, op: &Opciones) -> Result<Vec<u8>, Error> {
    let lib = Libreria::global();
    let origen = Formato::detectar(bytes, nombre).ok_or(Error::Desconocido)?;
    use Formato::*;
    let sin_camino = || Error::SinCamino(origen, destino);
    match (origen, destino) {
        // Caminos directos, sin pasar por las hojas.
        (Xlsx | Xls, Csv) => crate::hojas_calculo::a_csv(bytes, None),
        (Xlsx | Xls, Html) => crate::hojas_calculo::a_html(bytes, &titulo(nombre, None)).map(String::into_bytes),
        (Xlsx | Xls, Xlsx) => ucx_ooxml::libro_a_xlsx(&crate::hojas_calculo::a_libro(bytes)?).map_err(Error::Escritura),
        (o, d) if o == d && o != Pdf => Ok(bytes.to_vec()),
        (_, Pdf) => {
            let h = hojas_de(bytes, origen, op, lib)?;
            ucx_pdf::hojas_a_pdf(&h, lib).map_err(Error::Escritura)
        }
        (_, Png) => {
            let pdf = if origen == Pdf && op.paginas.is_empty() { bytes.to_vec() } else { ucx_pdf::hojas_a_pdf(&hojas_de(bytes, origen, op, lib)?, lib).map_err(Error::Escritura)? };
            let mut pngs = ucx_pdf::pdf_a_png(&pdf, &[], op.ppp, false).map_err(Error::Escritura)?;
            if pngs.len() == 1 {
                Ok(pngs.remove(0))
            } else {
                zip_de(pngs.into_iter().enumerate().map(|(i, p)| (format!("pagina-{:03}.png", i + 1), p)).collect())
            }
        }
        (_, Docx) => {
            let d = documento_de(bytes, origen, op, lib)?;
            ucx_ooxml::documento_a_docx(&d, &ucx_ooxml::OpcionesDocx { exacto: op.modo_docx == ModoDocx::Exacto }, lib).map_err(Error::Escritura)
        }
        (_, Xlsx) => ucx_ooxml::documento_a_xlsx(&documento_de(bytes, origen, op, lib)?).map_err(Error::Escritura),
        (_, Pptx) => ucx_ooxml::hojas_a_pptx(&hojas_de(bytes, origen, op, lib)?, lib).map_err(Error::Escritura),
        (_, Texto) => Ok(documento_de(bytes, origen, op, lib)?.texto().into_bytes()),
        _ => Err(sin_camino()),
    }
}
