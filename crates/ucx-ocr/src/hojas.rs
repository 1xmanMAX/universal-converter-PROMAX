//! **OCR sobre las hojas**: las páginas escaneadas reciben su texto, colocado encima de la imagen.
//!
//! Una página se trata como escaneo si casi no tiene texto (menos de `min_letras` letras, contando
//! también el texto invisible: una página que ya pasó por un OCR no se repite) y una imagen cubre
//! la mayor parte de ella. Su imagen se decodifica tal cual (si es la única cosa de la hoja y no va
//! girada ni recortada) o, si no, la hoja se rasteriza a `ppp` con `hojas_a_pdf` + `pdf_a_png`.
//!
//! **La capa de texto** ([`Capa`]) depende del destino:
//!
//! * [`Capa::Invisible`] (la de [`ocr_hojas`]): la imagen se queda y el texto va encima con
//!   transparencia total. Es un **PDF buscable**: se ve el escaneo original y el texto se puede
//!   buscar, seleccionar y copiar. Ojo: el análisis para Word conserva el texto invisible tal cual
//!   (y Word lo pinta en negro sobre la imagen), así que para DOCX no sirve esta capa.
//! * [`Capa::Visible`]: el texto se pinta en negro y **la imagen del escaneo se quita**: es lo que
//!   hay que analizar para Word, PowerPoint, Excel, HTML o texto, donde se quiere texto editable y
//!   no una foto de la página con el texto repetido encima.
//! * [`Capa::VisibleConFondo`]: texto negro encima de la imagen (para revisar la colocación).
//!
//! Cada renglón es un [`Elemento::Texto`] en «Arial», con su línea base y su ancho medidos en la
//! tinta: el escritor de PDF reparte los avances para que mida justo lo que mide en el escaneo.

use std::sync::Arc;

use image::GrayImage;
use rayon::prelude::*;
use ucx_modelo::{Color, Elemento, Hojas, Letra, Meta, Origen, Pagina, Rect, Recursos, Texto};

use crate::reconocer::{LineaOcr, reconocer_gris_con};

/// Cómo se añade el texto reconocido. Ver el módulo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Capa {
    #[default]
    Invisible,
    Visible,
    VisibleConFondo,
}

#[derive(Debug, Clone)]
pub struct OpcionesOcr {
    /// Resolución a la que se rasteriza una hoja que no es solo una imagen; y la máxima a la
    /// que se lee una imagen de escaneo (una más fina se reduce: no mejora y tarda más).
    pub ppp: f32,
    pub capa: Capa,
    /// Devolver tildes, eñes y «¿ ¡» si el texto de la página parece castellano.
    pub acentos: bool,
    /// Por debajo de cuántas letras de texto real una hoja se considera sin texto.
    pub min_letras: usize,
    /// Fracción de la hoja que tiene que cubrir la imagen para que sea un escaneo.
    pub cobertura: f32,
    /// Hojas a la vez (0 = según los núcleos, como mucho 4: cada una ocupa ~100 MB a 300 ppp).
    pub hilos: usize,
    /// Los renglones con menos confianza se descartan (0 = ninguno).
    pub confianza_minima: f32,
}

impl Default for OpcionesOcr {
    fn default() -> Self {
        OpcionesOcr { ppp: 300.0, capa: Capa::Invisible, acentos: true, min_letras: 20, cobertura: 0.5, hilos: 0, confianza_minima: 0.0 }
    }
}

/// OCR de las hojas escaneadas con texto invisible encima (PDF buscable). Devuelve cuántas hojas
/// se reconocieron. Para Word u otro destino editable use [`ocr_hojas_con`] con [`Capa::Visible`].
pub fn ocr_hojas(h: &mut Hojas, ppp: f32) -> Result<usize, String> {
    ocr_hojas_con(h, &OpcionesOcr { ppp, ..Default::default() })
}

/// Las hojas (desde 0) que parecen escaneos: sin texto y con una imagen que las cubre.
pub fn hojas_escaneadas(h: &Hojas, op: &OpcionesOcr) -> Vec<usize> {
    h.paginas.iter().enumerate().filter(|(_, p)| es_escaneo(p, op)).map(|(i, _)| i).collect()
}

/// `true` si la hoja casi no tiene texto y una imagen cubre la mayor parte.
pub fn es_escaneo(p: &Pagina, op: &OpcionesOcr) -> bool {
    letras(&p.elementos) < op.min_letras && cobertura_imagenes(&p.elementos, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], p) >= op.cobertura
}

fn letras(els: &[Elemento]) -> usize {
    els.iter()
        .map(|e| match e {
            Elemento::Texto(t) => t.texto.chars().filter(|c| c.is_alphanumeric()).count(),
            Elemento::Grupo { elementos, .. } | Elemento::Efecto { elementos, .. } => letras(elementos),
            _ => 0,
        })
        .sum()
}

fn por(a: [f32; 6], b: [f32; 6]) -> [f32; 6] {
    [a[0] * b[0] + a[2] * b[1], a[1] * b[0] + a[3] * b[1], a[0] * b[2] + a[2] * b[3], a[1] * b[2] + a[3] * b[3], a[0] * b[4] + a[2] * b[5] + a[4], a[1] * b[4] + a[3] * b[5] + a[5]]
}

/// La mayor fracción de la hoja que cubre una sola imagen (con las transformadas de los grupos).
fn cobertura_imagenes(els: &[Elemento], m: [f32; 6], p: &Pagina) -> f32 {
    let area = (p.ancho * p.alto).max(1.0);
    let mut mejor = 0.0f32;
    for e in els {
        match e {
            Elemento::Imagen { rect, .. } => {
                let esq = [(rect.x, rect.y), (rect.derecha(), rect.y), (rect.x, rect.abajo()), (rect.derecha(), rect.abajo())].map(|(x, y)| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]));
                let x0 = esq.iter().map(|q| q.0).fold(f32::MAX, f32::min).max(0.0);
                let x1 = esq.iter().map(|q| q.0).fold(f32::MIN, f32::max).min(p.ancho);
                let y0 = esq.iter().map(|q| q.1).fold(f32::MAX, f32::min).max(0.0);
                let y1 = esq.iter().map(|q| q.1).fold(f32::MIN, f32::max).min(p.alto);
                mejor = mejor.max((x1 - x0).max(0.0) * (y1 - y0).max(0.0) / area);
            }
            Elemento::Grupo { elementos, transformada, .. } => mejor = mejor.max(cobertura_imagenes(elementos, por(m, *transformada), p)),
            Elemento::Efecto { elementos, .. } => mejor = mejor.max(cobertura_imagenes(elementos, m, p)),
            _ => {}
        }
    }
    mejor
}

/// La imagen de una hoja en grises y cómo pasar de sus píxeles a puntos: `(img, escala_x,
/// escala_y, origen_x, origen_y)`, con `pt = origen + px · escala`.
type Lienzo = (GrayImage, f32, f32, f32, f32);

fn lienzo(p: &Arc<Pagina>, recursos: &Arc<Recursos>, ppp: f32) -> Result<Lienzo, String> {
    // ¿La hoja es solo una imagen sin girar ni recortar? Entonces se lee la imagen tal cual.
    let solo: Vec<&Elemento> = p.elementos.iter().filter(|e| !matches!(e, Elemento::Texto(t) if t.texto.trim().is_empty())).collect();
    if let [Elemento::Imagen { id, rect, recorte, opacidad }] = solo.as_slice()
        && recorte.is_none_or(|r| r.iter().all(|v| v.abs() < 1e-4))
        && *opacidad > 0.99
        && let Some(b) = recursos.bytes(id)
        && let Ok(img) = image::load_from_memory(&b)
    {
        let mut g = img.into_luma8();
        let ppp_img = g.width() as f32 / (rect.ancho / 72.0).max(1e-3);
        if ppp_img > ppp * 1.3 {
            let f = ppp / ppp_img;
            g = image::imageops::resize(&g, ((g.width() as f32 * f) as u32).max(1), ((g.height() as f32 * f) as u32).max(1), image::imageops::FilterType::Triangle);
        }
        let (w, h) = g.dimensions();
        return Ok((g, rect.ancho / w as f32, rect.alto / h as f32, rect.x, rect.y));
    }
    let hoja = Hojas { paginas: vec![p.clone()], recursos: recursos.clone(), meta: Meta::default(), origen: Origen::Otro };
    let pdf = ucx_pdf::hojas_a_pdf(&hoja, ucx_fuentes::Libreria::global())?;
    let png = ucx_pdf::pdf_a_png(&pdf, &[0], ppp, false)?.into_iter().next().ok_or("La hoja no se pudo rasterizar")?;
    let g = image::load_from_memory(&png).map_err(|e| e.to_string())?.into_luma8();
    Ok((g, 72.0 / ppp, 72.0 / ppp, 0.0, 0.0))
}

/// La altura de la tinta (de la línea base a lo alto de mayúsculas, astas y tildes) respecto al
/// cuerpo de la letra: medida en Liberation Serif y Sans (cuerpos 11 y 16 a 150–300 ppp: 0,70–0,72).
const TINTA_POR_CUERPO: f32 = 0.71;

/// Los renglones reconocidos como textos de la hoja.
pub fn lineas_a_textos(lineas: &[LineaOcr], escala: (f32, f32), origen: (f32, f32), capa: Capa) -> Vec<Elemento> {
    let tam = |l: &LineaOcr| l.altura_tinta * escala.1 / TINTA_POR_CUERPO;
    // El cuerpo del texto con un solo tamaño: los renglones a menos de un 12 % de la mediana la
    // toman (si no, cada renglón saldría con un tamaño distinto en Word).
    let mut tams: Vec<f32> = lineas.iter().map(tam).collect();
    tams.sort_by(f32::total_cmp);
    let mediana = tams.get(tams.len() / 2).copied().unwrap_or(10.0);
    let color = if capa == Capa::Invisible { Color { r: 0, g: 0, b: 0, a: 0 } } else { Color::NEGRO };
    let tam_final = |l: &LineaOcr| {
        let t = tam(l);
        let t = if (t - mediana).abs() <= mediana * 0.12 { mediana } else { t };
        ((t * 2.0).round() / 2.0).max(1.0)
    };
    let mut out = Vec::new();
    for l in lineas {
        let t = tam_final(l);
        let familia = familia_por_ancho(l, escala.0, t);
        let texto = |x: f32, ancho: f32, texto: String| {
            Elemento::Texto(Texto {
                x: origen.0 + x * escala.0,
                y: origen.1 + l.base * escala.1,
                letra: Letra::nueva(familia, t),
                color,
                texto,
                subrayado: None,
                tachado: false,
                espaciado: 0.0,
                extra_espacio: 0.0,
                ancho: ancho * escala.0,
                campo: None,
                enlace: None,
            })
        };
        if capa == Capa::Invisible && l.palabras.len() > 1 {
            // Palabra a palabra (con su espacio detrás, que llega hasta la siguiente): al
            // seleccionar en el PDF, cada palabra se marca justo encima de la del escaneo.
            for (k, p) in l.palabras.iter().enumerate() {
                match l.palabras.get(k + 1) {
                    Some(sig) => out.push(texto(p.caja.x, (sig.caja.x - p.caja.x).max(p.caja.ancho), format!("{} ", p.texto))),
                    None => out.push(texto(p.caja.x, p.caja.ancho, p.texto.clone())),
                }
            }
        } else {
            out.push(texto(l.caja.x, l.caja.ancho, l.texto.clone()));
        }
    }
    out
}

/// «Arial» o «Times New Roman»: la que, al tamaño medido, ocupa lo más parecido al ancho que
/// ocupa el renglón en el escaneo (una letra de palo seco donde había una con remates sale un 15 %
/// más ancha, y comprimirla tanto descoloca los glifos y el texto sale partido al copiarlo).
fn familia_por_ancho(l: &LineaOcr, escala_x: f32, tam: f32) -> &'static str {
    use ucx_fuentes::Medidor;
    let lib = ucx_fuentes::Libreria::global();
    let medido = l.caja.ancho * escala_x;
    if medido <= 0.0 {
        return "Arial";
    }
    let error = |f: &str| (lib.ancho(&l.texto, &Letra::nueva(f, tam)) / medido).ln().abs();
    if error("Times New Roman") < error("Arial") { "Times New Roman" } else { "Arial" }
}

/// OCR de las hojas escaneadas con las opciones dadas. Devuelve cuántas hojas se reconocieron.
pub fn ocr_hojas_con(h: &mut Hojas, op: &OpcionesOcr) -> Result<usize, String> {
    let cuales = hojas_escaneadas(h, op);
    if cuales.is_empty() {
        return Ok(0);
    }
    crate::modelos::motor()?;
    let hilos = if op.hilos > 0 { op.hilos } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 4) };
    let mut hechas = 0;
    // Por tandas de `hilos` hojas: la memoria queda acotada aunque el PDF tenga 500 páginas.
    for tanda in cuales.chunks(hilos) {
        let resultados: Vec<(usize, Result<Vec<Elemento>, String>)> = tanda
            .par_iter()
            .map(|&i| {
                let r = lienzo(&h.paginas[i], &h.recursos, op.ppp).and_then(|(img, sx, sy, ox, oy)| {
                    let mut lineas = reconocer_gris_con(&img, op.acentos)?;
                    drop(img);
                    lineas.retain(|l| l.confianza >= op.confianza_minima);
                    Ok(lineas_a_textos(&lineas, (sx, sy), (ox, oy), op.capa))
                });
                (i, r)
            })
            .collect();
        for (i, r) in resultados {
            let textos = r.map_err(|e| format!("OCR de la página {}: {e}", i + 1))?;
            let p = Arc::make_mut(&mut h.paginas[i]);
            if op.capa == Capa::Visible {
                let area = p.ancho * p.alto;
                p.elementos.retain(|e| !matches!(e, Elemento::Imagen { rect, .. } if rect.ancho * rect.alto >= area * op.cobertura));
            }
            p.elementos.extend(textos);
            hechas += 1;
        }
    }
    Ok(hechas)
}

/// Una imagen (PNG, JPEG, TIFF, BMP, GIF, WebP) como una hoja del tamaño de la imagen a su
/// resolución (la que diga el archivo; 150 ppp si no dice o si la hoja saldría de más de 20
/// pulgadas, típico de las fotos que dicen 72 ppp), con la imagen de fondo, lista para el OCR.
/// La orientación EXIF de las fotos se aplica.
pub fn imagen_a_hojas(bytes: &[u8]) -> Result<Hojas, String> {
    use image::ImageDecoder;
    let lector = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let formato = lector.format().ok_or("Formato de imagen no reconocido")?;
    let mut dec = lector.into_decoder().map_err(|e| format!("Imagen no válida: {e}"))?;
    let orientacion = dec.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let (mut w, mut h) = dec.dimensions();
    let directo = matches!(formato, image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::Gif | image::ImageFormat::WebP);
    let datos: Arc<[u8]> = if directo && orientacion == image::metadata::Orientation::NoTransforms {
        Arc::from(bytes)
    } else {
        // TIFF y BMP (que Word no pinta) y las fotos giradas se pasan a PNG.
        let mut img = image::DynamicImage::from_decoder(dec).map_err(|e| format!("Imagen no válida: {e}"))?;
        img.apply_orientation(orientacion);
        (w, h) = (img.width(), img.height());
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        Arc::from(png)
    };
    let ppp = ppp_declarados(bytes).filter(|d| (30.0..=2400.0).contains(d) && w.max(h) as f32 / d <= 20.0).unwrap_or(150.0);
    let (ancho, alto) = (w as f32 * 72.0 / ppp, h as f32 * 72.0 / ppp);
    let recursos = Recursos::nuevo();
    let id: Arc<str> = Arc::from("escaneo1");
    recursos.poner(id.clone(), datos);
    let p = Pagina {
        ancho,
        alto,
        fondo: None,
        elementos: vec![Elemento::Imagen { id, rect: Rect::nuevo(0.0, 0.0, ancho, alto), recorte: None, opacidad: 1.0 }],
        numero: 1,
    };
    Ok(Hojas { paginas: vec![Arc::new(p)], recursos, meta: Meta::default(), origen: Origen::Otro })
}

/// La resolución que declara el archivo (PNG `pHYs`, JPEG JFIF, TIFF `XResolution`).
pub fn ppp_declarados(b: &[u8]) -> Option<f32> {
    let u16be = |i: usize| b.get(i..i + 2).map(|s| u16::from_be_bytes([s[0], s[1]]));
    let u32be = |i: usize| b.get(i..i + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]));
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut i = 8;
        while i + 8 <= b.len() {
            let n = u32be(i)? as usize;
            let tipo = &b[i + 4..i + 8];
            if tipo == b"pHYs" && n >= 9 {
                let x = u32be(i + 8)? as f32;
                return (b.get(i + 16) == Some(&1) && x > 0.0).then_some(x * 0.0254);
            }
            if tipo == b"IDAT" {
                return None;
            }
            i += 12 + n;
        }
        return None;
    }
    if b.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2;
        while i + 4 <= b.len() && b[i] == 0xFF {
            let marca = b[i + 1];
            let n = u16be(i + 2)? as usize;
            if marca == 0xE0 && b.get(i + 4..i + 9) == Some(b"JFIF\0") {
                let x = u16be(i + 12)? as f32;
                return match b.get(i + 11)? {
                    1 if x > 0.0 => Some(x),
                    2 if x > 0.0 => Some(x * 2.54),
                    _ => None,
                };
            }
            if marca == 0xDA {
                return None;
            }
            i += 2 + n;
        }
        return None;
    }
    if b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") {
        let le = b[0] == b'I';
        let r16 = |i: usize| b.get(i..i + 2).map(|s| if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) });
        let r32 = |i: usize| b.get(i..i + 4).map(|s| if le { u32::from_le_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) });
        let ifd = r32(4)? as usize;
        let n = r16(ifd)? as usize;
        let (mut res, mut unidad) = (None, 2u16);
        for k in 0..n {
            let e = ifd + 2 + k * 12;
            match r16(e)? {
                282 => {
                    let off = r32(e + 8)? as usize;
                    let (num, den) = (r32(off)? as f32, r32(off + 4)? as f32);
                    if den > 0.0 {
                        res = Some(num / den);
                    }
                }
                296 => unidad = r16(e + 8)?,
                _ => {}
            }
        }
        return match unidad {
            3 => res.map(|r| r * 2.54),
            1 => None,
            _ => res,
        };
    }
    None
}
