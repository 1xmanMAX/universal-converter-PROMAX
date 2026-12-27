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
        Docx => vec![Pdf, Html, Png, Svg, Pptx, Xlsx, Markdown, Texto],
        Pptx => vec![Pdf, Html, Png, Svg, Docx, Markdown, Texto],
        Xlsx | Xls => vec![Pdf, Html, Csv, Xlsx, Png, Svg, Docx, Markdown, Texto],
        Doc | Rtf | Odt => vec![Pdf, Html, Png, Svg, Docx, Pptx, Xlsx, Markdown, Texto],
        Ods => vec![Pdf, Html, Csv, Xlsx, Png, Svg, Docx, Markdown, Texto],
        Odp | Ppt => vec![Pdf, Html, Png, Svg, Pptx, Docx, Markdown, Texto],
        Html => vec![Docx, Pdf, Png],
        Png | Jpeg | Tiff | Bmp | Gif | Webp => vec![Pdf, Docx, Texto, Markdown, Html, Xlsx, Pptx],
        Markdown => vec![Html, Docx, Pdf, Png],
        Epub => vec![Html],
        Csv => vec![Html, Xlsx],
        Texto => vec![Html],
        Json => vec![Html],
        Pixpin => vec![Html],
        Excalidraw => vec![Svg, Html],
        Dwg => vec![Pdf, Html, Svg, Png, Dxf],
        Dxf => vec![Pdf, Html, Svg, Png],
        Mpp | Mpx | Mspdi | Xer => vec![Pdf, Html, Xlsx, Csv, Png, Mspdi],
        Bc3 => vec![Pdf, Html, Xlsx, Csv, Png],
        Ecw => vec![Png, Pdf, Html, Tiff],
        _ => vec![],
    }
}

/// Las hojas maquetadas de cualquier formato que las tenga.
pub fn hojas_de(bytes: &[u8], f: Formato, op: &Opciones, lib: &Libreria) -> Result<Hojas, Error> {
    if let Some(r) = a_ooxml(bytes, f, Formato::Pdf) {
        let (b, g) = r?;
        return hojas_de(&b, g, op, lib);
    }
    let mut h = match f {
        Formato::Docx => crate::office::maquetar(bytes, pixpin_office::Tipo::Word, lib)?,
        Formato::Pptx => crate::office::maquetar(bytes, pixpin_office::Tipo::PowerPoint, lib)?,
        Formato::Xlsx | Formato::Xls => crate::hojas_calculo::maquetar(bytes, lib)?,
        Formato::Mpp | Formato::Mpx | Formato::Mspdi | Formato::Xer => ucx_proyecto::a_hojas(&leer_cronograma(bytes, None)?),
        Formato::Png | Formato::Jpeg | Formato::Tiff | Formato::Bmp | Formato::Gif | Formato::Webp => ucx_ocr::imagen_a_hojas(bytes).map_err(Error::Lectura)?,
        Formato::Dwg | Formato::Dxf => ucx_cad::a_hojas(&ucx_cad::leer(bytes, None).map_err(Error::Lectura)?, &ucx_cad::OpcionesPlano::default()),
        Formato::Ecw => crate::ecw::a_hojas(bytes, None)?,
        Formato::Bc3 => ucx_proyecto::bc3::obra_a_hojas(&ucx_proyecto::bc3::leer_bc3(bytes).map_err(Error::Lectura)?),
        Formato::Pdf => {
            let lo = ucx_pdf::OpcionesLectura {
                contrasena: op.contrasena.clone(),
                paginas: op.paginas.iter().map(|p| p.saturating_sub(1)).collect(),
                sin_imagenes: false,
            };
            let (mut h, cifras) = ucx_pdf::pdf_a_hojas_cifradas(bytes, &lo).map_err(Error::Lectura)?;
            ucx_ocr::descifrar(&mut h, &cifras, |numero, ppp| {
                ucx_pdf::pdf_a_png_con(bytes, &[numero as usize - 1], ppp, false, op.contrasena.as_deref()).ok()?.pop()
            });
            return Ok(h);
        }
        otro => return Err(Error::SinCamino(otro, Formato::Pdf)),
    };
    if !op.paginas.is_empty() {
        h.paginas = op.paginas.iter().filter_map(|&n| h.paginas.get(n.wrapping_sub(1)).cloned()).collect();
    }
    Ok(h)
}

/// Los formatos «de los demás» (Word/PowerPoint 97, ODF, RTF, HTML, Markdown) pasan primero a
/// OOXML fiel (ucx-legado) y siguen por el camino de Office, que es el de más fidelidad.
fn a_ooxml(bytes: &[u8], origen: Formato, destino: Formato) -> Option<Result<(Vec<u8>, Formato), Error>> {
    use Formato::*;
    let r = match (origen, destino) {
        (Odt, _) => ucx_legado::odt_a_docx(bytes).map(|b| (b, Docx)),
        (Rtf, _) => ucx_legado::rtf_a_docx(bytes).map(|b| (b, Docx)),
        (Doc, _) => ucx_legado::doc_a_docx(bytes).map(|b| (b, Docx)),
        (Ods, _) => ucx_legado::ods_a_xlsx(bytes).map(|b| (b, Xlsx)),
        (Odp, _) => ucx_legado::odp_a_pptx(bytes).map(|b| (b, Pptx)),
        (Ppt, _) => ucx_legado::ppt_a_pptx(bytes).map(|b| (b, Pptx)),
        (Html, Docx | Pdf | Png | Svg) => ucx_legado::html_a_docx(bytes).map(|b| (b, Docx)),
        (Markdown, Docx | Pdf | Png | Svg) => ucx_legado::markdown_a_docx(&String::from_utf8_lossy(bytes)).map(|b| (b, Docx)),
        _ => return None,
    };
    Some(r.map_err(Error::Lectura))
}

/// Reconoce el texto de las páginas escaneadas (OCR). Para un PDF el texto va invisible sobre la
/// imagen (PDF buscable); para lo editable va visible y sin la imagen escaneada. Sin los modelos
/// de OCR, un PDF se convierte igual (sin texto reconocido) y una imagen a texto da un error claro.
fn con_ocr(h: &mut Hojas, origen: Formato, destino: Formato) -> Result<(), Error> {
    let capa = if destino == Formato::Pdf { ucx_ocr::Capa::Invisible } else { ucx_ocr::Capa::Visible };
    let op = ucx_ocr::OpcionesOcr { capa, ..Default::default() };
    // Un escaneo que ya trae su capa de OCR invisible: para lo editable, como si fuera nuestro OCR
    // (texto visible, sin el escaneo de fondo); para PDF se queda como está.
    if destino != Formato::Pdf {
        ucx_ocr::capa_invisible_a_editable(h, &op).map_err(Error::Lectura)?;
    }
    if ucx_ocr::hojas_escaneadas(h, &op).is_empty() {
        return Ok(());
    }
    let es_imagen = matches!(origen, Formato::Png | Formato::Jpeg | Formato::Tiff | Formato::Bmp | Formato::Gif | Formato::Webp);
    if !ucx_ocr::hay_modelos() && !(es_imagen && destino != Formato::Pdf) {
        return Ok(());
    }
    ucx_ocr::ocr_hojas_con(h, &op).map(|_| ()).map_err(Error::Falta)
}

/// Las hojas, con OCR si hay páginas escaneadas.
fn hojas_ocr(bytes: &[u8], f: Formato, destino: Formato, op: &Opciones, lib: &Libreria) -> Result<Hojas, Error> {
    let mut h = hojas_de(bytes, f, op, lib)?;
    if matches!(f, Formato::Pdf | Formato::Png | Formato::Jpeg | Formato::Tiff | Formato::Bmp | Formato::Gif | Formato::Webp) {
        con_ocr(&mut h, f, destino)?;
    }
    Ok(h)
}

/// El documento editable (análisis de maquetación de las hojas).
pub fn documento_de(bytes: &[u8], f: Formato, op: &Opciones, lib: &Libreria) -> Result<ucx_modelo::Documento, Error> {
    Ok(ucx_pdf::analizar(&hojas_ocr(bytes, f, Formato::Docx, op, lib)?))
}

fn leer_cronograma(bytes: &[u8], nombre: Option<&str>) -> Result<ucx_proyecto::Proyecto, Error> {
    ucx_proyecto::leer(bytes, nombre).map_err(|e| if e.contains("MPXJ") { Error::Falta(e) } else { Error::Lectura(e) })
}

/// Una tabla de texto a un libro de Excel (una hoja, la primera fila en negrita).
fn tabla_a_xlsx(t: &[Vec<String>], nombre: &str) -> Result<Vec<u8>, Error> {
    use ucx_ooxml::xlsx::{CeldaXlsx, HojaXlsx, Libro, interpretar};
    let mut h = HojaXlsx { nombre: nombre.chars().take(31).collect(), ..Default::default() };
    for (f, fila) in t.iter().enumerate() {
        for (c, v) in fila.iter().enumerate() {
            let (valor, formato) = interpretar(v);
            let mut celda = CeldaXlsx::nueva(f as u32, c as u32, valor);
            celda.estilo.formato_numero = formato;
            celda.estilo.negrita = f == 0;
            h.celdas.push(celda);
        }
    }
    for c in 0..t.first().map(|f| f.len()).unwrap_or(0) {
        let ancho = t.iter().map(|f| f.get(c).map(|v| v.chars().count()).unwrap_or(0)).max().unwrap_or(8).clamp(6, 60);
        h.anchos.push((c as u32, ancho as f32 + 2.0));
    }
    ucx_ooxml::libro_a_xlsx(&Libro { hojas: vec![h] }).map_err(Error::Escritura)
}

/// Un renglón de CSV a campos (con comillas a la RFC 4180).
fn partir_csv(l: &str, sep: char) -> Vec<String> {
    let mut v = Vec::new();
    let mut c = String::new();
    let mut comillas = false;
    let mut it = l.chars().peekable();
    while let Some(ch) = it.next() {
        match ch {
            '"' if comillas && it.peek() == Some(&'"') => {
                c.push('"');
                it.next();
            }
            '"' => comillas = !comillas,
            x if x == sep && !comillas => v.push(std::mem::take(&mut c)),
            x => c.push(x),
        }
    }
    v.push(c);
    v
}

fn tabla_a_csv(t: &[Vec<String>]) -> Vec<u8> {
    let mut s = String::from("\u{feff}");
    for fila in t {
        let campos: Vec<String> = fila
            .iter()
            .map(|v| if v.contains([',', '"', '\n', '\r']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.clone() })
            .collect();
        s.push_str(&campos.join(","));
        s.push_str("\r\n");
    }
    s.into_bytes()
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
    if let Some(r) = a_ooxml(bytes, origen, destino) {
        let (b, f) = r?;
        return if f == destino { Ok(b) } else { convertir(&b, None, destino, op) };
    }
    let sin_camino = || Error::SinCamino(origen, destino);
    match (origen, destino) {
        // Caminos directos, sin pasar por las hojas.
        (Xlsx | Xls, Csv) => crate::hojas_calculo::a_csv(bytes, None),
        (Xlsx | Xls, Html) => crate::hojas_calculo::a_html(bytes, &titulo(nombre, None)).map(String::into_bytes),
        (Xlsx | Xls, Xlsx) => ucx_ooxml::libro_a_xlsx(&crate::hojas_calculo::a_libro(bytes)?).map_err(Error::Escritura),
        (Mpp | Mpx | Mspdi | Xer, Html) => Ok(ucx_proyecto::a_html(&leer_cronograma(bytes, nombre)?).into_bytes()),
        (Mpp | Mpx | Mspdi | Xer, Xlsx) => tabla_a_xlsx(&ucx_proyecto::a_tabla(&leer_cronograma(bytes, nombre)?), "Cronograma"),
        (Mpp | Mpx | Mspdi | Xer, Csv) => Ok(tabla_a_csv(&ucx_proyecto::a_tabla(&leer_cronograma(bytes, nombre)?))),
        (Mpp | Mpx | Xer, Mspdi) => ucx_proyecto::a_mspdi(bytes, nombre).map_err(|e| if e.contains("MPXJ") { Error::Falta(e) } else { Error::Lectura(e) }),
        (Bc3, Html) => Ok(ucx_proyecto::bc3::obra_a_html(&ucx_proyecto::bc3::leer_bc3(bytes).map_err(Error::Lectura)?).into_bytes()),
        (Bc3, Xlsx) => tabla_a_xlsx(&ucx_proyecto::bc3::obra_a_tabla(&ucx_proyecto::bc3::leer_bc3(bytes).map_err(Error::Lectura)?), "Presupuesto"),
        (Bc3, Csv) => Ok(tabla_a_csv(&ucx_proyecto::bc3::obra_a_tabla(&ucx_proyecto::bc3::leer_bc3(bytes).map_err(Error::Lectura)?))),
        // Lo que se ve en una página web (PixPin y texto).
        (Markdown, Html) => Ok(ucx_html::markdown_a_html(&String::from_utf8_lossy(bytes), &titulo(nombre, None)).into_bytes()),
        (Epub, Html) => ucx_html::epub_a_html(bytes).map(String::into_bytes).map_err(Error::Lectura),
        (Csv, Html) => Ok(ucx_html::csv_a_html(bytes, &titulo(nombre, None)).into_bytes()),
        (Csv, Xlsx) => {
            let texto = String::from_utf8_lossy(bytes);
            let sep = [',', ';', '\t'].into_iter().max_by_key(|c| texto.lines().next().unwrap_or("").matches(*c).count()).unwrap_or(',');
            let filas: Vec<Vec<String>> = texto.trim_start_matches('\u{feff}').lines().map(|l| partir_csv(l, sep)).collect();
            tabla_a_xlsx(&filas, &titulo(nombre, None))
        }
        (Texto, Html) => Ok(ucx_html::texto_a_html(&String::from_utf8_lossy(bytes), &titulo(nombre, None)).into_bytes()),
        (Json, Html) => Ok(ucx_html::json_a_html(bytes).into_bytes()),
        (Pixpin, Html) => ucx_html::pixpin_a_html(bytes).map(String::into_bytes).map_err(Error::Lectura),
        (Excalidraw, Svg) => ucx_html::excalidraw_a_svg(bytes).map(String::into_bytes).map_err(Error::Lectura),
        (Excalidraw, Html) => {
            let svg = ucx_html::excalidraw_a_svg(bytes).map_err(Error::Lectura)?;
            Ok(format!("<!doctype html><html lang=\"es\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>{}</title><body style=\"margin:0;background:#fff\">{svg}</body></html>", ucx_html::escapar(&titulo(nombre, None))).into_bytes())
        }
        (Dwg | Dxf, Html) => Ok(ucx_cad::a_html(&ucx_cad::leer(bytes, nombre).map_err(Error::Lectura)?).into_bytes()),
        (Dwg, Dxf) => ucx_cad::a_dxf(&ucx_cad::leer(bytes, nombre).map_err(Error::Lectura)?).map(String::into_bytes).map_err(Error::Escritura),
        // ECW: la vista reducida de su pirámide (ver ecw.rs).
        (Ecw, Png) => crate::ecw::a_imagen(bytes, image::ImageFormat::Png),
        (Ecw, Tiff) => crate::ecw::a_imagen(bytes, image::ImageFormat::Tiff),
        (Ecw, Html) => crate::ecw::a_html(bytes, &titulo(nombre, None)).map(String::into_bytes),
        (Ecw, Pdf) => ucx_pdf::hojas_a_pdf(&crate::ecw::a_hojas(bytes, nombre)?, lib).map_err(Error::Escritura),
        (o, d) if o == d && o != Pdf => Ok(bytes.to_vec()),
        (_, Pdf) => {
            let h = hojas_ocr(bytes, origen, Pdf, op, lib)?;
            ucx_pdf::hojas_a_pdf(&h, lib).map_err(Error::Escritura)
        }
        (_, Png) => {
            let pdf = if origen == Pdf && op.paginas.is_empty() { bytes.to_vec() } else { ucx_pdf::hojas_a_pdf(&hojas_de(bytes, origen, op, lib)?, lib).map_err(Error::Escritura)? };
            // El PDF propio (de hojas) ya va sin cifrar; el original puede llevar contraseña.
            let clave = if origen == Pdf && op.paginas.is_empty() { op.contrasena.as_deref() } else { None };
            let mut pngs = ucx_pdf::pdf_a_png_con(&pdf, &[], op.ppp, false, clave).map_err(Error::Lectura)?;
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
        (_, Pptx) => ucx_ooxml::hojas_a_pptx(&hojas_ocr(bytes, origen, Pptx, op, lib)?, lib).map_err(Error::Escritura),
        (_, Html) => {
            let h = hojas_ocr(bytes, origen, Html, op, lib)?;
            let t = titulo(nombre, Some(&h.meta));
            if op.html_exacto { Ok(ucx_html::hojas_a_html(&h, lib, &t).into_bytes()) } else { Ok(ucx_html::documento_a_html(&ucx_pdf::analizar(&h), &t).into_bytes()) }
        }
        (_, Svg) => {
            let h = hojas_de(bytes, origen, op, lib)?;
            Ok(ucx_html::hojas_a_svg(&h, 0, lib).into_bytes())
        }
        (_, Markdown) => Ok(ucx_html::documento_a_markdown(&documento_de(bytes, origen, op, lib)?).into_bytes()),
        (_, Texto) => Ok(ucx_html::documento_a_texto(&documento_de(bytes, origen, op, lib)?).into_bytes()),
        _ => Err(sin_camino()),
    }
}
