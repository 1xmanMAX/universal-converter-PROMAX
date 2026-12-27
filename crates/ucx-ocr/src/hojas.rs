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

use image::{GrayImage, RgbImage};
use rayon::prelude::*;
use ucx_modelo::{Color, Elemento, Figura as FiguraTrayecto, Hojas, Letra, Meta, Origen, Pagina, Rect, Recursos, Relleno, Texto, TramoTrayecto, Trazo};

use crate::maqueta::{self, Maqueta, Tinta};
use crate::reconocer::{LineaOcr, reconocer_pagina};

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
            // (Un degradado o una trama a toda página, pintados como imagen, no son un escaneo.)
            Elemento::Imagen { id, .. } if id.starts_with(ucx_modelo::PREFIJO_PINTADO) => {}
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

/// La imagen de una hoja en grises (y en color si se pide) y cómo pasar de sus píxeles a puntos:
/// `(img, color, escala_x, escala_y, origen_x, origen_y)`, con `pt = origen + px · escala`.
type Lienzo = (GrayImage, Option<RgbImage>, f32, f32, f32, f32);

fn lienzo(p: &Arc<Pagina>, recursos: &Arc<Recursos>, ppp: f32, con_color: bool) -> Result<Lienzo, String> {
    // ¿La hoja es solo una imagen sin girar ni recortar? Entonces se lee la imagen tal cual.
    let solo: Vec<&Elemento> = p.elementos.iter().filter(|e| !matches!(e, Elemento::Texto(t) if t.texto.trim().is_empty())).collect();
    if let [Elemento::Imagen { id, rect, recorte, opacidad }] = solo.as_slice()
        && recorte.is_none_or(|r| r.iter().all(|v| v.abs() < 1e-4))
        && *opacidad > 0.99
        && let Some(b) = recursos.bytes(id)
        && let Ok(img) = image::load_from_memory(&b)
    {
        let mut c = con_color.then(|| img.to_rgb8());
        let mut g = img.into_luma8();
        let ppp_img = g.width() as f32 / (rect.ancho / 72.0).max(1e-3);
        if ppp_img > ppp * 1.3 {
            let f = ppp / ppp_img;
            let (nw, nh) = (((g.width() as f32 * f) as u32).max(1), ((g.height() as f32 * f) as u32).max(1));
            g = image::imageops::resize(&g, nw, nh, image::imageops::FilterType::Triangle);
            c = c.map(|c| image::imageops::resize(&c, nw, nh, image::imageops::FilterType::Triangle));
        }
        let (w, h) = g.dimensions();
        return Ok((g, c, rect.ancho / w as f32, rect.alto / h as f32, rect.x, rect.y));
    }
    let hoja = Hojas { paginas: vec![p.clone()], recursos: recursos.clone(), meta: Meta::default(), origen: Origen::Otro };
    let pdf = ucx_pdf::hojas_a_pdf(&hoja, ucx_fuentes::Libreria::global())?;
    let png = ucx_pdf::pdf_a_png(&pdf, &[0], ppp, false)?.into_iter().next().ok_or("La hoja no se pudo rasterizar")?;
    let d = image::load_from_memory(&png).map_err(|e| e.to_string())?;
    let c = con_color.then(|| d.to_rgb8());
    Ok((d.into_luma8(), c, 72.0 / ppp, 72.0 / ppp, 0.0, 0.0))
}

/// `true` si la hoja no tiene más que una imagen (y textos vacíos).
fn solo_una_imagen(p: &Pagina) -> bool {
    let mut n = 0;
    for e in &p.elementos {
        match e {
            Elemento::Texto(t) if t.texto.trim().is_empty() => {}
            Elemento::Imagen { .. } => n += 1,
            Elemento::Grupo { elementos, .. } | Elemento::Efecto { elementos, .. } if elementos.iter().all(|e| matches!(e, Elemento::Imagen { .. })) => n += elementos.len(),
            _ => return false,
        }
    }
    n == 1
}

/// La altura de la tinta (de la línea base a lo alto de mayúsculas, astas y tildes) respecto al
/// cuerpo de la letra: medida en Liberation Serif y Sans (cuerpos 11 y 16 a 150–300 ppp: 0,70–0,72).
const TINTA_POR_CUERPO: f32 = 0.71;

/// Los renglones reconocidos como textos de la hoja.
pub fn lineas_a_textos(lineas: &[LineaOcr], escala: (f32, f32), origen: (f32, f32), capa: Capa) -> Vec<Elemento> {
    lineas_a_textos_con(lineas, escala, origen, capa, &[])
}

/// Como [`lineas_a_textos`], con la tinta medida de cada renglón (negrita y color; ver
/// [`maqueta`]). `tintas` puede estar vacío.
pub fn lineas_a_textos_con(lineas: &[LineaOcr], escala: (f32, f32), origen: (f32, f32), capa: Capa, tintas: &[Tinta]) -> Vec<Elemento> {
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
    let paso = paso_fijo(lineas, escala.0, tam);
    let familias = familias(lineas, escala.0, tam_final, |k| tintas.get(k).is_some_and(|t| t.negrita));
    let mut out = Vec::new();
    for (k, l) in lineas.iter().enumerate() {
        let t = tam_final(l);
        let tinta = tintas.get(k);
        let negrita = tinta.is_some_and(|t| t.negrita);
        // Escrito a máquina: su letra y su cuerpo son los del paso (10 letras por pulgada = 12 pt).
        let (familia, t) = match paso {
            Some(p) if paso_de(l, escala.0).is_some_and(|q| (q / p - 1.0).abs() < 0.08) => ("Courier New", (p / ANCHO_COURIER * 2.0).round() / 2.0),
            _ => (familias[k], t),
        };
        let color = match tinta {
            // Texto claro sobre un fondo oscuro: su gris (o blanco); el oscuro, negro salvo que
            // sea un gris claramente más claro (texto gris).
            Some(ti) if capa != Capa::Invisible && ti.claro_sobre_oscuro => {
                let g = if ti.gris > 200 { 255 } else { ti.gris };
                Color { r: g, g, b: g, a: 255 }
            }
            Some(ti) if capa != Capa::Invisible && ti.gris > 120 => Color { r: ti.gris, g: ti.gris, b: ti.gris, a: 255 },
            _ => color,
        };
        let mut letra = Letra::nueva(familia, t);
        letra.negrita = negrita;
        let texto = |x: f32, ancho: f32, texto: String| {
            Elemento::Texto(Texto {
                x: origen.0 + x * escala.0,
                y: origen.1 + l.base * escala.1,
                letra: letra.clone(),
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

/// Lo que avanza cada carácter de Courier New, respecto al cuerpo.
const ANCHO_COURIER: f32 = 0.6;

/// Puntos por carácter de un renglón (de cuatro o más caracteres).
fn paso_de(l: &LineaOcr, escala_x: f32) -> Option<f32> {
    let n = l.texto.chars().count();
    (n >= 4 && l.caja.ancho > 0.0).then(|| l.caja.ancho * escala_x / n as f32)
}

/// El paso (puntos por carácter) si la página está escrita a máquina o con una letra de paso fijo:
/// los renglones largos de un mismo tamaño dan todos el mismo, que además es ancho para su altura.
/// Con una letra proporcional varía de un renglón a otro según lo que diga.
fn paso_fijo(lineas: &[LineaOcr], escala_x: f32, tam: impl Fn(&LineaOcr) -> f32) -> Option<f32> {
    let mediana = |mut v: Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied()
    };
    let largos: Vec<(f32, f32)> = lineas.iter().filter(|l| l.texto.chars().count() >= 25).filter_map(|l| Some((paso_de(l, escala_x)?, tam(l)))).collect();
    if largos.len() < 6 {
        return None;
    }
    let paso = mediana(largos.iter().map(|x| x.0).collect())?;
    let desvio = mediana(largos.iter().map(|x| (x.0 / paso - 1.0).abs()).collect())?;
    let alto = mediana(largos.iter().map(|x| x.1).collect())?;
    (desvio < 0.015 && (0.58..0.85).contains(&(paso / alto))).then_some(paso)
}

/// La letra de cada renglón, «Arial» o «Times New Roman»: la que, al tamaño medido, ocupa lo más
/// parecido al ancho que ocupa en el escaneo (una letra de palo seco donde había una con remates sale un 15 %
/// más ancha, y comprimirla tanto descoloca los glifos y el texto sale partido al copiarlo).
///
/// El tamaño se mide renglón a renglón con algo de error, y una página no cambia de letra en cada uno:
/// decide el conjunto de los renglones, y solo se aparta el que encaja bastante mejor con la otra.
fn familias(lineas: &[LineaOcr], escala_x: f32, tam: impl Fn(&LineaOcr) -> f32, negrita: impl Fn(usize) -> bool) -> Vec<&'static str> {
    use ucx_fuentes::Medidor;
    let lib = ucx_fuentes::Libreria::global();
    const NOMBRES: [&str; 2] = ["Arial", "Times New Roman"];
    let errores: Vec<Option<[f32; 2]>> = lineas
        .iter()
        .enumerate()
        .map(|(k, l)| {
            let medido = l.caja.ancho * escala_x;
            (medido > 0.0).then(|| {
                NOMBRES.map(|f| {
                    let mut letra = Letra::nueva(f, tam(l));
                    letra.negrita = negrita(k);
                    (lib.ancho(&l.texto, &letra) / medido).max(1e-3).ln().abs()
                })
            })
        })
        .collect();
    let suma = |f: usize| lineas.iter().zip(&errores).filter_map(|(l, e)| e.map(|e| e[f].min(0.3) * l.texto.chars().count() as f32)).sum::<f32>();
    let comun = usize::from(suma(1) < suma(0));
    errores
        .iter()
        .map(|e| match e {
            Some(e) if e[1 - comun] + 0.09 < e[comun] => NOMBRES[1 - comun],
            _ => NOMBRES[comun],
        })
        .collect()
}

/// Las hojas (desde 0) que son un escaneo **con su capa de OCR oculta** (la de otro programa):
/// una imagen las cubre y casi todo su texto no se ve, porque es invisible (modo 3) o porque va
/// debajo de la imagen (los escáneres que ponen el texto y luego la imagen opaca encima). El texto
/// tiene que ir suelto en la hoja (no dentro de grupos girados).
pub fn hojas_con_capa_invisible(h: &Hojas, op: &OpcionesOcr) -> Vec<usize> {
    h.paginas.iter().enumerate().filter(|(_, p)| capa_oculta(p, op).is_some()).map(|(i, _)| i).collect()
}

/// Si la hoja es un escaneo con capa de texto oculta: el índice de la imagen que la cubre.
fn capa_oculta(p: &Pagina, op: &OpcionesOcr) -> Option<usize> {
    let area = (p.ancho * p.alto).max(1.0);
    let fondo = p.elementos.iter().position(|e| matches!(e, Elemento::Imagen { rect, opacidad, .. } if *opacidad > 0.99 && rect.ancho * rect.alto >= area * op.cobertura))?;
    let (mut vis, mut ocultas) = (0usize, 0usize);
    for (k, e) in p.elementos.iter().enumerate() {
        if let Elemento::Texto(t) = e {
            let n = t.texto.chars().filter(|c| c.is_alphanumeric()).count();
            if t.color.a == 0 || k < fondo { ocultas += n } else { vis += n }
        }
    }
    let en_grupos = letras(&p.elementos) > vis + ocultas;
    (ocultas >= op.min_letras && vis * 10 < ocultas && !en_grupos).then_some(fondo)
}

/// Para lo editable (Word, PowerPoint, HTML…): las hojas escaneadas que ya traen su capa de OCR
/// invisible se tratan como si el OCR fuera nuestro: el texto pasa a verse (negro, o el color y la
/// negrita medidos en la imagen), el escaneo de fondo se quita y lo que no es texto (fotos,
/// logotipos, firmas, rayas de tablas, viñetas) sale recortado o como dibujo. Nunca queda el texto
/// invisible pintado encima de la imagen. Devuelve cuántas hojas se cambiaron.
pub fn capa_invisible_a_editable(h: &mut Hojas, op: &OpcionesOcr) -> Result<usize, String> {
    let mut hechas = 0;
    for i in 0..h.paginas.len() {
        let Some(fondo) = capa_oculta(&h.paginas[i], op) else { continue };
        // La imagen sola (sin el texto) para medir.
        // Lo que va debajo de la imagen no se ve: fuera (el texto oculto se recoge aparte).
        let mut sin_texto = (*h.paginas[i]).clone();
        sin_texto.elementos = sin_texto.elementos.split_off(fondo);
        sin_texto.elementos.retain(|e| !matches!(e, Elemento::Texto(t) if t.color.a == 0));
        let (gris, color, sx, sy, ox, oy) = lienzo(&Arc::new(sin_texto), &h.recursos, op.ppp, true)?;
        let lib = ucx_fuentes::Libreria::global();
        let textos: Vec<Texto> = h.paginas[i]
            .elementos
            .iter()
            .enumerate()
            .filter_map(|(k, e)| if let Elemento::Texto(t) = e && (k < fondo || t.color.a == 0) { Some(t.clone()) } else { None })
            .filter(|t| !t.texto.trim().is_empty())
            .collect();
        // Cada texto como un renglón en píxeles de la imagen.
        let lineas: Vec<LineaOcr> = textos
            .iter()
            .map(|t| {
                use ucx_fuentes::Medidor;
                let ancho = if t.ancho > 0.0 { t.ancho } else { lib.ancho(&t.texto, &t.letra) };
                let (x, base, tam) = ((t.x - ox) / sx, (t.y - oy) / sy, t.letra.tam / sy);
                let caja = crate::reconocer::CajaPx { x, y: base - tam * 0.95, ancho: ancho / sx, alto: tam * 1.2 };
                LineaOcr {
                    texto: t.texto.clone(),
                    caja,
                    base,
                    altura_tinta: tam * TINTA_POR_CUERPO,
                    palabras: vec![crate::reconocer::PalabraOcr { texto: t.texto.clone(), caja, confianza: 1.0 }],
                    confianza: 1.0,
                    angulo: 0.0,
                }
            })
            .collect();
        // Para ver qué es texto en el escaneo, las cajas se ajustan a su tinta; salvo si la capa es
        // ilegible (el OCR de otro programa sobre un escaneo malo: «G8i':Fig:::+::!gii»): entonces
        // vale más lo que se ve del escaneo que su texto.
        let mut lineas = lineas;
        if capa_legible(&textos) {
            ajustar_a_tinta(&gris, &mut lineas);
        }
        let maq = maqueta::analizar(&gris, &lineas);
        let color = color.unwrap_or_else(|| image::DynamicImage::ImageLuma8(gris).into_rgb8());
        let mut nuevos = no_texto(&maq, &lineas, &color, (sx, sy), (ox, oy), &h.recursos, i);
        for (t, ti) in textos.into_iter().zip(maq.tintas.iter().map(Some).chain(std::iter::repeat(None))) {
            let mut t = t;
            t.color = match ti {
                Some(ti) if ti.claro_sobre_oscuro => {
                    let g = if ti.gris > 200 { 255 } else { ti.gris };
                    Color { r: g, g, b: g, a: 255 }
                }
                _ => Color::NEGRO,
            };
            t.letra.negrita |= ti.is_some_and(|ti| ti.negrita);
            nuevos.push(Elemento::Texto(t));
        }
        let p = Arc::make_mut(&mut h.paginas[i]);
        // Queda lo que se veía encima del escaneo (sin el escaneo ni el texto oculto).
        let mut encima = p.elementos.split_off(fondo + 1);
        encima.retain(|e| !matches!(e, Elemento::Texto(t) if t.color.a == 0));
        p.elementos = nuevos;
        p.elementos.extend(encima);
        hechas += 1;
    }
    Ok(hechas)
}

/// `true` si al menos la mitad de lo escrito en la capa son palabras verosímiles (letras y cifras,
/// con alguna vocal), no la basura que deja un OCR sobre un escaneo malo.
fn capa_legible(textos: &[Texto]) -> bool {
    let (mut total, mut buenas) = (0usize, 0usize);
    for w in textos.iter().flat_map(|t| t.texto.split_whitespace()) {
        let n = w.chars().count();
        let alnum = w.chars().filter(|c| c.is_alphanumeric()).count();
        let letras: Vec<char> = w.chars().filter(|c| c.is_alphabetic()).collect();
        let vocal = letras.iter().any(|c| "aeiouyáéíóúàèìòùäëïöüâêîôûAEIOUYÁÉÍÓÚÀÈÌÒÙÄËÏÖÜÂÊÎÔÛ".contains(*c));
        let ok = if n < 2 { alnum == n } else { alnum * 10 >= n * 7 && (letras.len() < 3 || vocal || !letras.iter().all(|c| c.is_ascii())) };
        total += n;
        if ok {
            buenas += n;
        }
    }
    total == 0 || buenas * 2 >= total
}

/// Ajusta las cajas de los textos de una capa de OCR oculta a la tinta del escaneo. La capa de otro
/// programa casi nunca ocupa lo mismo que la tinta (otra letra, otro cuerpo): si la caja se quedara
/// corta, el final de cada renglón del escaneo se tomaría por una figura y saldría recortado como
/// imagen, duplicando el texto. Cada caja crece a derecha e izquierda mientras siga la tinta de su
/// renglón (huecos de menos de un cuerpo), sin meterse en la de otro texto.
fn ajustar_a_tinta(gris: &GrayImage, lineas: &mut [LineaOcr]) {
    use crate::reconocer::CajaPx;
    let (w, h) = (gris.width() as usize, gris.height() as usize);
    let umbral = maqueta::umbral_otsu(gris);
    let pxs = gris.as_raw();
    let cajas: Vec<CajaPx> = lineas.iter().map(|l| l.caja).collect();
    for (k, l) in lineas.iter_mut().enumerate() {
        let tam = l.caja.alto / 1.2;
        let (y0, y1) = ((l.base - tam * 0.75).max(0.0) as usize, ((l.base + tam * 0.15) as usize).min(h));
        if y1 <= y0 + 2 {
            continue;
        }
        let alto_banda = y1 - y0;
        let n_tinta = |x: usize| (y0..y1).filter(|&y| pxs[y * w + x] <= umbral).count();
        // Sobre un fondo oscuro (una banda de color) no se ajusta: todo sería «tinta».
        let (bx0, bx1) = ((l.caja.x.max(0.0) as usize).min(w), (l.caja.derecha().max(0.0) as usize).min(w));
        let llenas: usize = (bx0..bx1).map(n_tinta).sum();
        if bx1 <= bx0 || llenas * 2 > (bx1 - bx0) * alto_banda {
            continue;
        }
        // Una columna de letra: algo de tinta; varias columnas seguidas con la banda llena (un
        // dibujo, una raya gruesa, un fondo oscuro) paran el ajuste (un palo de letra es fino).
        let llena_max = (tam * 0.4).max(3.0) as usize;
        let tinta = |x: usize, seguidas: &mut usize| {
            let n = n_tinta(x);
            if n * 10 > alto_banda * 9 {
                *seguidas += 1;
            } else {
                *seguidas = 0;
            }
            if *seguidas > llena_max { None } else { Some(n > 0) }
        };
        let mut llenas_seguidas = 0usize;
        // Como mucho lo que mide el texto otra vez (un mapa con rayas no se lo traga).
        let crecer = (l.caja.ancho * 0.8 + tam * 2.0) as usize;
        let misma_banda = |c: &CajaPx| c.y < y1 as f32 && c.abajo() > y0 as f32;
        let tope_der = cajas.iter().enumerate().filter(|(j, c)| *j != k && misma_banda(c) && c.x >= l.caja.derecha() - 1.0).map(|(_, c)| c.x).fold(w as f32, f32::min);
        let tope_izq = cajas.iter().enumerate().filter(|(j, c)| *j != k && misma_banda(c) && c.derecha() <= l.caja.x + 1.0).map(|(_, c)| c.derecha()).fold(0.0f32, f32::max);
        let hueco_max = tam.max(4.0) as usize;
        let (mut der, mut x, mut vacio) = (l.caja.derecha().max(0.0) as usize, l.caja.derecha().max(0.0) as usize, 0usize);
        let limite = (tope_der as usize).min(w).min(x + crecer);
        while x < limite && vacio <= hueco_max {
            match tinta(x, &mut llenas_seguidas) {
                None => break,
                Some(true) => {
                    der = x + 1;
                    vacio = 0;
                }
                Some(false) => vacio += 1,
            }
            x += 1;
        }
        llenas_seguidas = 0;
        let (mut izq, mut vacio) = ((l.caja.x.max(0.0) as usize).min(w), 0usize);
        let mut x = izq;
        let limite = (tope_izq as usize).max(x.saturating_sub(crecer));
        while x > limite && vacio <= hueco_max {
            x -= 1;
            match tinta(x, &mut llenas_seguidas) {
                None => break,
                Some(true) => {
                    izq = x;
                    vacio = 0;
                }
                Some(false) => vacio += 1,
            }
        }
        let (izq, der) = (izq as f32, der as f32);
        if der > l.caja.derecha() {
            if let Some(p) = l.palabras.last_mut() {
                p.caja.ancho = der - p.caja.x;
            }
            l.caja.ancho = der - l.caja.x;
        }
        if izq < l.caja.x {
            if let Some(p) = l.palabras.first_mut() {
                p.caja.ancho += p.caja.x - izq;
                p.caja.x = izq;
            }
            l.caja.ancho += l.caja.x - izq;
            l.caja.x = izq;
        }
    }
}

/// OCR de las hojas escaneadas con las opciones dadas. Devuelve cuántas hojas se reconocieron.
pub fn ocr_hojas_con(h: &mut Hojas, op: &OpcionesOcr) -> Result<usize, String> {
    let mut cuales = hojas_escaneadas(h, op);
    // Para lo editable solo las hojas que son un escaneo y nada más: en una hoja compuesta (una
    // diapositiva con fotos de documentos, un fondo con imágenes encima) quitar el fondo y poner el
    // texto reconocido encima de las demás imágenes lo duplicaría; esas hojas se quedan como están.
    if op.capa == Capa::Visible {
        cuales.retain(|&i| solo_una_imagen(&h.paginas[i]));
    }
    if cuales.is_empty() {
        return Ok(0);
    }
    crate::modelos::motor()?;
    let hilos = if op.hilos > 0 { op.hilos } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 4) };
    let mut hechas = 0;
    // Por tandas de `hilos` hojas: la memoria queda acotada aunque el PDF tenga 500 páginas.
    for tanda in cuales.chunks(hilos) {
        let resultados: Vec<(usize, Result<(Vec<Elemento>, u8), String>)> = tanda
            .par_iter()
            .map(|&i| {
                let editable = op.capa == Capa::Visible;
                let r = lienzo(&h.paginas[i], &h.recursos, op.ppp, editable).and_then(|(img, color, sx, sy, ox, oy)| {
                    let (w, alto) = img.dimensions();
                    if !editable {
                        let mut pag = reconocer_pagina(&img, op.acentos)?;
                        pag.lineas.retain(|l| l.confianza >= op.confianza_minima);
                        drop(img);
                        // Una página de lado o boca abajo: el texto se coloca en el marco derecho y
                        // un grupo lo gira encima del escaneo (que se queda como está).
                        let cuartos = std::mem::take(&mut pag.cuartos);
                        if cuartos == 0 {
                            return Ok((lineas_a_textos(&pag.al_marco_original(w, alto), (sx, sy), (ox, oy), op.capa), 0));
                        }
                        let (iw, ih) = (w as f32 * sx, alto as f32 * sy);
                        let (aw, ah, esc) = if cuartos % 2 == 1 { (alto, w, (sy, sx)) } else { (w, alto, (sx, sy)) };
                        let textos = lineas_a_textos(&pag.al_marco_original(aw, ah), esc, (0.0, 0.0), op.capa);
                        let transformada = match cuartos {
                            1 => [0.0, -1.0, 1.0, 0.0, ox, oy + ih],
                            2 => [-1.0, 0.0, 0.0, -1.0, ox + iw, oy + ih],
                            _ => [0.0, 1.0, -1.0, 0.0, ox + iw, oy],
                        };
                        return Ok((vec![Elemento::Grupo { transformada, recorte: None, elementos: textos }], 0));
                    }
                    let marco = (h.paginas[i].ancho, h.paginas[i].alto);
                    ocr_editable(img, color, (sx, sy), (ox, oy), marco, &h.recursos, i, op)
                });
                (i, r)
            })
            .collect();
        for (i, r) in resultados {
            let (textos, cuartos) = r.map_err(|e| format!("OCR de la página {}: {e}", i + 1))?;
            // Una foto a toda página, sin nada escrito: se queda como está.
            if !textos.iter().any(|e| matches!(e, Elemento::Texto(_) | Elemento::Grupo { .. })) {
                continue;
            }
            let p = Arc::make_mut(&mut h.paginas[i]);
            if cuartos % 2 == 1 {
                std::mem::swap(&mut p.ancho, &mut p.alto);
            }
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

/// El escaneo de una hoja reconocido para lo editable: lo que no es texto (figuras, rayas, viñetas)
/// y el texto, todo en el marco enderezado (la imagen de fondo se quita). `marco` es el tamaño de la
/// hoja; devuelve también los cuartos de vuelta que se le han dado (ver `PaginaOcr::cuartos`).
fn ocr_editable(img: GrayImage, color: Option<RgbImage>, escala: (f32, f32), origen: (f32, f32), marco: (f32, f32), recursos: &Arc<Recursos>, hoja: usize, op: &OpcionesOcr) -> Result<(Vec<Elemento>, u8), String> {
    let (iw, ih) = (img.width() as f32 * escala.0, img.height() as f32 * escala.1);
    let (mut pag, maq) = reconocer_editable(img, op.acentos, op.confianza_minima)?;
    // De lado o boca abajo: la hoja entera sale derecha.
    let (ox, oy) = origen;
    let (escala, origen) = match pag.cuartos {
        1 => ((escala.1, escala.0), (marco.1 - oy - ih, ox)),
        2 => (escala, (marco.0 - ox - iw, marco.1 - oy - ih)),
        3 => ((escala.1, escala.0), (oy, marco.0 - ox - iw)),
        _ => (escala, origen),
    };
    let color = color.map(|c| if pag.cuartos != 0 { crate::reconocer::girar_cuartos(&c, pag.cuartos) } else { c });
    let gris = pag.enderezada.take().expect("reconocer_editable devuelve la imagen");
    let color = color.map(|c| if pag.angulo != 0.0 { maqueta::girar_rgb(&c, pag.angulo) } else { c });
    let color = color.unwrap_or_else(|| image::DynamicImage::ImageLuma8(gris).into_rgb8());
    let mut els = no_texto(&maq, &pag.lineas, &color, escala, origen, recursos, hoja);
    els.extend(lineas_a_textos_con(&pag.lineas, escala, origen, Capa::Visible, &maq.tintas));
    Ok((els, pag.cuartos))
}

/// Reconocimiento para lo editable: el texto de la página (enderezada) y lo que no es texto
/// ([`Maqueta`]), con el texto claro de las zonas oscuras leído en negativo y las viñetas que el
/// modelo leyó como letra quitadas del texto. `enderezada` del resultado siempre trae la imagen
/// (la original si no hubo que girarla).
pub fn reconocer_editable(img: GrayImage, acentos: bool, confianza_minima: f32) -> Result<(crate::reconocer::PaginaOcr, Maqueta), String> {
    let mut pag = reconocer_pagina(&img, acentos)?;
    pag.lineas.retain(|l| l.confianza >= confianza_minima);
    let gris = pag.enderezada.take().unwrap_or(img);
    let t = std::time::Instant::now();
    let mut maq = maqueta::analizar(&gris, &pag.lineas);
    crate::reconocer::depurar(|| format!("maqueta: {:?}", t.elapsed()));
    // Texto claro en zonas oscuras que el modelo no vio (cabeceras de tabla, bandas): se lee en
    // negativo y se vuelve a analizar con él.
    let t = std::time::Instant::now();
    let claros = ocr_en_negativo(&gris, &maq, &pag.lineas, acentos);
    crate::reconocer::depurar(|| format!("negativo: {:?}", t.elapsed()));
    if !claros.is_empty() {
        pag.lineas.extend(claros);
        maq = maqueta::analizar(&gris, &pag.lineas);
    }
    // Cifras y palabras sueltas de las filas de una tabla que la primera pasada no vio o dio por
    // ruido (la cantidad «2» de una factura, el «1» de «Región 1»): se releen solas.
    let t = std::time::Instant::now();
    let sueltas = tinta_suelta(&gris, &maq, &mut pag.lineas, acentos);
    crate::reconocer::depurar(|| format!("tinta suelta: {:?}", t.elapsed()));
    if sueltas {
        maq = maqueta::analizar(&gris, &pag.lineas);
    }
    // Un renglón que cruza una raya vertical son dos celdas: se parte por la raya.
    let antes = pag.lineas.len();
    let mut verticales: Vec<maqueta::Raya> = maq.rayas.iter().filter(|r| !r.horizontal).copied().collect();
    // Los lados de los recuadros también separan (el texto de fuera no sigue dentro).
    for q in &maq.recuadros {
        for x in [q.caja.x, q.caja.derecha()] {
            verticales.push(maqueta::Raya { horizontal: false, pos: x, desde: q.caja.y, hasta: q.caja.abajo(), grosor: q.grosor, gris: q.gris });
        }
    }
    // La propia raya leída como un signo («Lima | RUC») no es texto.
    for l in &mut pag.lineas {
        let n = l.palabras.len();
        let (arriba, base) = (l.base - l.altura_tinta, l.base);
        let raya = |p: &crate::PalabraOcr| p.texto == "|" && verticales.iter().any(|r| r.pos > p.caja.x - 3.0 && r.pos < p.caja.derecha() + 3.0 && r.desde < base && r.hasta > arriba);
        if n > 1 && l.palabras.iter().any(raya) && !l.palabras.iter().all(raya) {
            l.palabras.retain(|p| !raya(p));
            l.texto = l.palabras.iter().map(|p| p.texto.as_str()).collect::<Vec<_>>().join(" ");
            let (x0, x1) = (l.palabras[0].caja.x, l.palabras[l.palabras.len() - 1].caja.derecha());
            (l.caja.x, l.caja.ancho) = (x0, x1 - x0);
        }
    }
    partir_palabras_en_rayas(&gris, &mut pag.lineas, &verticales);
    crate::reconocer::partir_renglones_por(&mut pag.lineas, |l, k| {
        let (a, b) = (l.palabras[k - 1].caja.derecha(), l.palabras[k].caja.x);
        verticales.iter().any(|r| r.pos > a - 2.0 && r.pos < b + 2.0 && r.desde < l.base && r.hasta > l.base - l.altura_tinta)
    });
    if pag.lineas.len() != antes {
        crate::reconocer::medir_tintas(&gris, &mut pag.lineas);
        maq = maqueta::analizar(&gris, &pag.lineas);
    }
    if quitar_logotipos(&mut pag.lineas, &maq) {
        maq = maqueta::analizar(&gris, &pag.lineas);
    }
    quitar_vinetas_leidas(&mut pag.lineas, &mut maq);
    for l in &pag.lineas {
        crate::reconocer::depurar(|| format!("renglón {:.0},{:.0} {:.0}x{:.0} base {:.0}: {}", l.caja.x, l.caja.y, l.caja.ancho, l.caja.alto, l.base, l.palabras.iter().map(|p| format!("[{:.0}-{:.0}]{}", p.caja.x, p.caja.derecha(), p.texto)).collect::<Vec<_>>().join(" ")));
    }
    pag.enderezada = Some(gris);
    Ok((pag, maq))
}

/// Un logotipo leído como texto: unas pocas letras enormes que son parte de una figura (sus trazos se
/// salen de la caja del renglón), quizá partidas en dos por uno de ellos («l» + «inn»). Se queda como
/// figura: si no, el recorte saldría con las letras borradas y encima un texto que no se le parece.
fn quitar_logotipos(lineas: &mut Vec<LineaOcr>, maq: &Maqueta) -> bool {
    let mut altos: Vec<f32> = lineas.iter().map(|l| l.altura_tinta).collect();
    altos.sort_by(f32::total_cmp);
    let Some(&mediana) = altos.get(altos.len() / 2) else { return false };
    let antes = lineas.len();
    lineas.retain(|l| {
        let k = l.caja;
        let en_figura = maq.figuras.iter().any(|f| {
            let (w, h) = (k.derecha().min(f.caja.derecha()) - k.x.max(f.caja.x), k.abajo().min(f.caja.abajo()) - k.y.max(f.caja.y));
            w > 0.0 && h > 0.0 && w * h > 0.6 * k.ancho * k.alto
        });
        l.altura_tinta < mediana * 2.2 || l.palabras.len() > 1 || l.texto.chars().count() > 6 || !en_figura
    });
    lineas.len() != antes
}

/// Una «palabra» que cruza una raya vertical son dos palabras que el reconocimiento juntó (el
/// texto de dentro de un recuadro y el de fuera, sin espacio). Se parte por el hueco de tinta en
/// el que cae la raya; los caracteres se reparten según el ancho de tinta de cada lado, ajustando
/// el corte a un cambio de clase cercano (minúscula → mayúscula, letra ↔ cifra, tras un punto).
fn partir_palabras_en_rayas(img: &GrayImage, lineas: &mut [LineaOcr], verticales: &[maqueta::Raya]) {
    let (w, h) = img.dimensions();
    for l in lineas.iter_mut() {
        let mut k = 0;
        let mut cambiado = false;
        while k < l.palabras.len() {
            let p = &l.palabras[k];
            let n = p.texto.chars().count();
            let margen = l.altura_tinta.max(4.0);
            let raya = verticales.iter().find(|r| {
                r.pos > p.caja.x + margen && r.pos < p.caja.derecha() - margen && r.desde < l.base && r.hasta > l.base - l.altura_tinta
            });
            let Some(r) = raya.filter(|_| n >= 4) else {
                k += 1;
                continue;
            };
            // Perfil de tinta por columnas en la banda de las letras (sin la raya).
            let (x0, x1) = (p.caja.x.max(0.0) as u32, (p.caja.derecha() as u32).min(w));
            let (y0, y1) = ((l.base - l.altura_tinta).max(0.0) as u32, (l.base as u32).min(h));
            let umbral = 140u8;
            let tinta: Vec<bool> = (x0..x1)
                .map(|x| (x as f32 - r.pos).abs() > r.grosor / 2.0 + 2.0 && (y0..y1).filter(|&y| img.get_pixel(x, y).0[0] < umbral).count() >= 2)
                .collect();
            let i_raya = (r.pos as u32).saturating_sub(x0) as usize;
            let (mut a, mut b) = (i_raya.min(tinta.len().saturating_sub(1)), i_raya);
            while a > 0 && !tinta[a] {
                a -= 1;
            }
            while b < tinta.len() && !tinta[b] {
                b += 1;
            }
            let izq = tinta[..=a].iter().filter(|&&t| t).count() as f32;
            let der = tinta[b.min(tinta.len())..].iter().filter(|&&t| t).count() as f32;
            if izq < 2.0 || der < 2.0 {
                k += 1;
                continue;
            }
            let cs: Vec<char> = p.texto.chars().collect();
            let ideal = ((n as f32 * izq / (izq + der)).round() as usize).clamp(1, n - 1);
            let fuerte = |i: usize| {
                let (x, y) = (cs[i - 1], cs[i]);
                (x.is_lowercase() && y.is_uppercase()) || (x.is_alphabetic() && y.is_ascii_digit()) || (x.is_ascii_digit() && y.is_alphabetic())
            };
            let debil = |i: usize| matches!(cs[i - 1], '.' | ':' | ';' | ',');
            let cerca = |f: &dyn Fn(usize) -> bool| (0..=5usize).flat_map(|d| [ideal.checked_sub(d), Some(ideal + d)]).flatten().find(|&i| i >= 1 && i < n && f(i));
            let corte = cerca(&fuerte).or_else(|| cerca(&debil)).unwrap_or(ideal);
            let (t1, t2): (String, String) = (cs[..corte].iter().collect(), cs[corte..].iter().collect());
            let caja1 = crate::CajaPx { x: p.caja.x, ancho: (x0 as usize + a + 1) as f32 - p.caja.x, ..p.caja };
            let x2 = (x0 as usize + b) as f32;
            let caja2 = crate::CajaPx { x: x2, ancho: p.caja.derecha() - x2, ..p.caja };
            let conf = p.confianza;
            l.palabras[k] = crate::reconocer::PalabraOcr { texto: t1, caja: caja1, confianza: conf };
            l.palabras.insert(k + 1, crate::reconocer::PalabraOcr { texto: t2, caja: caja2, confianza: conf });
            cambiado = true;
            k += 2;
        }
        if cambiado {
            l.texto = l.palabras.iter().map(|p| p.texto.as_str()).collect::<Vec<_>>().join(" ");
        }
    }
}

/// Tinta de tamaño de letra que no es de ningún renglón, ni raya, ni figura, ni viñeta, puesta en la
/// fila de un renglón (asentada en su línea base) y junto a él o en la columna de otro renglón:
/// suele ser una celda de tabla que el reconocimiento de la página se saltó (las cifras sueltas
/// dan poca confianza y se toman por motas). Se relee cada trozo solo, recortado y sin lo que ya
/// es de otros renglones, y se queda si es una cifra o algo que se lee con confianza.
fn tinta_suelta(gris: &GrayImage, maq: &Maqueta, lineas: &mut Vec<LineaOcr>, acentos: bool) -> bool {
    let (w, h) = (gris.width() as usize, gris.height() as usize);
    let a = {
        let mut v: Vec<f32> = lineas.iter().map(|l| l.altura_tinta).filter(|t| *t > 3.0).collect();
        v.sort_by(f32::total_cmp);
        match v.get(v.len() / 2) {
            Some(&m) if v.len() >= 3 => m,
            _ => return false,
        }
    };
    let umbral = maqueta::umbral_otsu(gris);
    let px = gris.as_raw();
    // Lo que ya es de algo.
    let mut cubierto = vec![false; w * h];
    let mut tapar = |x0: f32, y0: f32, x1: f32, y1: f32| {
        let (x0, y0) = (x0.max(0.0) as usize, y0.max(0.0) as usize);
        let (x1, y1) = ((x1.max(0.0).ceil() as usize).min(w), (y1.max(0.0).ceil() as usize).min(h));
        for y in y0..y1 {
            cubierto[y * w + x0.min(x1)..y * w + x1].iter_mut().for_each(|c| *c = true);
        }
    };
    for l in lineas.iter() {
        let m = l.altura_tinta * 0.2;
        tapar(l.caja.x - m, l.caja.y - m * 0.5, l.caja.derecha() + m, l.caja.abajo() + m * 0.5);
    }
    for r in &maq.rayas {
        let g = r.grosor / 2.0 + 2.0;
        if r.horizontal {
            tapar(r.desde - 2.0, r.pos - g, r.hasta + 2.0, r.pos + g);
        } else {
            tapar(r.pos - g, r.desde - 2.0, r.pos + g, r.hasta + 2.0);
        }
    }
    for f in &maq.figuras {
        tapar(f.caja.x, f.caja.y, f.caja.derecha(), f.caja.abajo());
    }
    for q in &maq.recuadros {
        let (k, g) = (q.caja, q.grosor + q.radio + 3.0);
        tapar(k.x - g, k.y - g, k.derecha() + g, k.y + g);
        tapar(k.x - g, k.abajo() - g, k.derecha() + g, k.abajo() + g);
        tapar(k.x - g, k.y - g, k.x + g, k.abajo() + g);
        tapar(k.derecha() - g, k.y - g, k.derecha() + g, k.abajo() + g);
    }
    for v in &maq.vinetas {
        tapar(v.caja.x - 2.0, v.caja.y - 2.0, v.caja.derecha() + 2.0, v.caja.abajo() + 2.0);
    }
    let oscuro = |x: usize, y: usize| px[y * w + x] <= umbral && !cubierto[y * w + x];
    // Los trozos candidatos: (x0, x1, y0, y1, base del renglón de su fila, índice del renglón).
    let mut trozos: Vec<(usize, usize, usize, usize, f32, usize)> = Vec::new();
    for (k, l) in lineas.iter().enumerate() {
        let t = l.altura_tinta;
        if t < a * 0.6 || t > a * 1.6 || l.palabras.is_empty() {
            continue;
        }
        let (y0, y1) = ((l.base - t * 1.3).max(0.0) as usize, ((l.base + t * 0.4) as usize).min(h));
        if y1 <= y0 + 3 {
            continue;
        }
        let col: Vec<usize> = (0..w).map(|x| (y0..y1).filter(|&y| oscuro(x, y)).count()).collect();
        let hueco = (t * 0.6) as usize + 1;
        let mut x = 0;
        while x < w {
            if col[x] < 2 {
                x += 1;
                continue;
            }
            let ini = x;
            let mut fin = x;
            let mut vacio = 0;
            while x < w && vacio <= hueco {
                if col[x] >= 2 {
                    fin = x;
                    vacio = 0;
                } else {
                    vacio += 1;
                }
                x += 1;
            }
            let ancho = (fin + 1 - ini) as f32;
            if ancho < t * 0.2 || ancho > t * 8.0 {
                continue;
            }
            // La caja de la tinta del trozo.
            let (mut ty0, mut ty1, mut n) = (usize::MAX, 0usize, 0usize);
            for y in y0..y1 {
                for xx in ini..=fin {
                    if oscuro(xx, y) {
                        ty0 = ty0.min(y);
                        ty1 = ty1.max(y);
                        n += 1;
                    }
                }
            }
            if ty0 > ty1 {
                continue;
            }
            let alto = (ty1 + 1 - ty0) as f32;
            let asentado = (ty1 as f32 + 1.0 - l.base).abs() <= t * 0.3;
            if alto < t * 0.55 || alto > t * 1.5 || !asentado || (n as f32) < ancho * alto * 0.12 {
                continue;
            }
            if trozos.iter().any(|q| q.0 <= fin && ini <= q.1 && q.2 <= ty1 && ty0 <= q.3) {
                continue;
            }
            trozos.push((ini, fin + 1, ty0, ty1 + 1, l.base, k));
        }
    }
    // Los recortes de los trozos que valen, para releerlos todos juntos.
    let mut recortes: Vec<(usize, usize, usize, usize, f32, usize, usize, usize, usize)> = Vec::new();
    let mut lienzos: Vec<GrayImage> = Vec::new();
    for &(x0, x1, y0, y1, base, k) in &trozos {
        let l = &lineas[k];
        let t = l.altura_tinta;
        // Junto a su renglón, o en la columna de otro renglón (una celda de la misma columna).
        let junto = (x0 as f32 - l.caja.derecha()).abs() <= t * 3.0 || (l.caja.x - x1 as f32).abs() <= t * 3.0;
        let columna = lineas.iter().any(|o| (o.base - base).abs() > t && o.caja.x < x1 as f32 && x0 as f32 <= o.caja.derecha());
        // Entre dos renglones de su misma fila (una celda en medio de una fila de tabla).
        let fila = |o: &&LineaOcr| (o.base - base).abs() <= t * 0.4;
        let entre = lineas.iter().filter(fila).any(|o| o.caja.derecha() <= x0 as f32) && lineas.iter().filter(fila).any(|o| o.caja.x >= x1 as f32);
        if !junto && !columna && !entre {
            continue;
        }
        // El recorte, sin lo que es de otros, con papel alrededor.
        let mg = (t as usize).max(8);
        let (cx0, cx1) = (x0.saturating_sub(mg / 2), (x1 + mg / 2).min(w));
        let (cy0, cy1) = (y0.saturating_sub(mg / 2), (y1 + mg / 2).min(h));
        let (cw, ch) = ((cx1 - cx0) as u32, (cy1 - cy0) as u32);
        let mut lienzo = GrayImage::from_pixel(cw + 2 * mg as u32, ch + 2 * mg as u32, image::Luma([255]));
        for y in cy0..cy1 {
            for x in cx0..cx1 {
                let v = if cubierto[y * w + x] { 255 } else { px[y * w + x] };
                lienzo.put_pixel((x - cx0 + mg) as u32, (y - cy0 + mg) as u32, image::Luma([v]));
            }
        }
        recortes.push((x0, x1, y0, y1, base, k, cx0, cy0, mg));
        lienzos.push(lienzo);
    }
    let leidos = crate::reconocer::reconocer_recortes(&lienzos, acentos, 0.1);
    let mut out: Vec<(usize, LineaOcr)> = Vec::new();
    for ((&(x0, x1, y0, y1, base, k, cx0, cy0, mg), lienzo), p) in recortes.iter().zip(&lienzos).zip(leidos) {
        let l = &lineas[k];
        let t = l.altura_tinta;
        let fila = |o: &&LineaOcr| (o.base - base).abs() <= t * 0.4;
        let entre = lineas.iter().filter(fila).any(|o| o.caja.derecha() <= x0 as f32) && lineas.iter().filter(fila).any(|o| o.caja.x >= x1 as f32);
        let Ok(p) = p else { continue };
        crate::reconocer::depurar(|| format!("trozo {x0}..{x1} × {y0}..{y1}: {:?}", p.lineas.iter().map(|r| (r.texto.clone(), r.confianza)).collect::<Vec<_>>()));
        if p.lineas.is_empty() {
            // El detector no ve un «1» solo (un palo): en una columna de cifras, lo es.
            let (aw, ah) = ((x1 - x0) as f32, (y1 - y0) as f32);
            let tinta = (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).filter(|&(x, y)| oscuro(x, y)).count() as f32;
            let numero = |o: &LineaOcr| !o.texto.is_empty() && o.texto.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',');
            let cifras_en_columna = lineas.iter().any(|o| (o.base - base).abs() > t && o.caja.x < x1 as f32 + t && x0 as f32 <= o.caja.derecha() + t && numero(o))
                || (entre && lineas.iter().filter(fila).any(|o| o.caja.x >= x1 as f32 && numero(o)));
            if cifras_en_columna && aw <= ah * 0.55 && (t * 0.65..=t * 1.2).contains(&ah) && tinta >= aw * ah * 0.4 {
                let caja = crate::CajaPx { x: x0 as f32, y: l.caja.y, ancho: aw, alto: l.caja.alto };
                out.push((k, LineaOcr { texto: "1".into(), caja, base: y1 as f32, altura_tinta: ah, palabras: vec![crate::reconocer::PalabraOcr { texto: "1".into(), caja, confianza: 0.3 }], confianza: 0.3, angulo: l.angulo }));
                crate::reconocer::depurar(|| format!("suelta (palo) en {x0},{y0}: «1»"));
            }
            continue;
        }
        for mut r in p.al_marco_original(lienzo.width(), lienzo.height()) {
            let alnum = r.texto.chars().filter(|c| c.is_alphanumeric()).count();
            let cifras = r.texto.chars().filter(|c| c.is_ascii_digit()).count();
            if alnum == 0 || !(r.confianza >= 0.5 || (cifras * 2 > alnum && r.confianza >= 0.2)) {
                continue;
            }
            let (dx, dy) = (cx0 as f32 - mg as f32, cy0 as f32 - mg as f32);
            r.caja.x += dx;
            r.caja.y += dy;
            r.base += dy;
            for q in &mut r.palabras {
                q.caja.x += dx;
                q.caja.y += dy;
            }
            // Que caiga donde estaba la tinta (no en el margen añadido).
            if r.caja.derecha() < x0 as f32 - 2.0 || r.caja.x > x1 as f32 + 2.0 {
                continue;
            }
            crate::reconocer::depurar(|| format!("suelta ({:.2}) en {:.0},{:.0}: «{}»", r.confianza, r.caja.x, r.caja.y, r.texto));
            out.push((k, r));
        }
    }
    // Cada trozo leído va con la línea base y la altura de su fila (una cifra es más baja que las
    // astas y tildes del renglón: saldría en letra más pequeña); pegado a un renglón de la fila
    // (a menos de una altura y media), se le une: «Región» + «4».
    let cambia = !out.is_empty();
    for (k, mut r) in out {
        let (base, t) = (lineas[k].base, lineas[k].altura_tinta);
        // (El trozo está asentado en la línea base de la fila: la medida en el recorte es peor.)
        let dy = base - r.base;
        r.base = base;
        r.caja.y += dy;
        r.palabras.iter_mut().for_each(|p| p.caja.y += dy);
        r.altura_tinta = r.altura_tinta.max(t);
        let vecino = lineas.iter().position(|o| {
            (o.base - r.base).abs() <= t * 0.4 && (r.caja.x - o.caja.derecha()).max(o.caja.x - r.caja.derecha()) < t * 1.5 && (r.caja.x - o.caja.derecha()).max(o.caja.x - r.caja.derecha()) > -2.0
        });
        match vecino {
            Some(j) => {
                let o = &mut lineas[j];
                o.palabras.extend(r.palabras);
                o.palabras.sort_by(|a, b| a.caja.x.total_cmp(&b.caja.x));
                o.texto = o.palabras.iter().map(|p| p.texto.as_str()).collect::<Vec<_>>().join(" ");
                let x1 = o.caja.derecha().max(r.caja.derecha());
                o.caja.x = o.caja.x.min(r.caja.x);
                o.caja.ancho = x1 - o.caja.x;
            }
            None => lineas.push(r),
        }
    }
    cambia
}

/// Segunda pasada sobre las figuras: las oscuras (fondo más oscuro que el papel) se leen en
/// negativo, porque el modelo apenas detecta el texto blanco sobre fondo oscuro; las pequeñas y
/// claras se vuelven a leer solas (palabras sueltas que la detección de la página se saltó). Devuelve los renglones nuevos, en el marco de la
/// página, que no se solapan con los que ya había.
fn ocr_en_negativo(gris: &GrayImage, maq: &Maqueta, lineas: &[LineaOcr], acentos: bool) -> Vec<LineaOcr> {
    let mut out = Vec::new();
    let alto = {
        let mut a: Vec<f32> = lineas.iter().map(|l| l.altura_tinta).collect();
        a.sort_by(f32::total_cmp);
        a.get(a.len() / 2).copied().unwrap_or(10.0)
    };
    let mut recortes: Vec<(u32, u32, u32, bool)> = Vec::new();
    let mut lienzos: Vec<GrayImage> = Vec::new();
    for f in &maq.figuras {
        let (x0, y0) = (f.caja.x.max(0.0) as u32, f.caja.y.max(0.0) as u32);
        let (w, h) = ((f.caja.ancho as u32).min(gris.width().saturating_sub(x0)), (f.caja.alto as u32).min(gris.height().saturating_sub(y0)));
        if w < 8 || h < 8 || (h as f32) > alto * 12.0 {
            continue;
        }
        let recorte = image::imageops::crop_imm(gris, x0, y0, w, h).to_image();
        let mut v: Vec<u8> = recorte.as_raw().clone();
        v.sort_unstable();
        // Oscura (la mediana por debajo de 140, con algo claro dentro: el texto) se lee en negativo;
        // una clara y pequeña (un número o una palabra que la primera pasada se saltó), tal cual.
        let oscura = v[v.len() / 2] <= 140 && v[v.len() * 97 / 100] >= v[v.len() / 2].saturating_add(60);
        if !oscura && (h as f32) > alto * 4.0 {
            continue;
        }
        let mut neg = recorte;
        if oscura {
            image::imageops::invert(&mut neg);
        }
        // Con margen de papel alrededor (el detector no ve el texto pegado al borde).
        let m = (alto as u32).max(8);
        let mut lienzo = GrayImage::from_pixel(w + 2 * m, h + 2 * m, image::Luma([255]));
        image::imageops::replace(&mut lienzo, &neg, m as i64, m as i64);
        recortes.push((x0, y0, m, oscura));
        lienzos.push(lienzo);
    }
    // Todos los recortes se leen juntos (ver `reconocer_recortes`).
    let leidos = crate::reconocer::reconocer_recortes(&lienzos, acentos, crate::reconocer::CONFIANZA_RUIDO);
    for (&(x0, y0, m, oscura), p) in recortes.iter().zip(leidos) {
        let Ok(p) = p else { continue };
        for mut l in p.lineas.into_iter().filter(|l| l.confianza >= if oscura { 0.5 } else { 0.6 }) {
            let (dx, dy) = (x0 as f32 - m as f32, y0 as f32 - m as f32);
            l.caja.x += dx;
            l.caja.y += dy;
            l.base += dy;
            for q in &mut l.palabras {
                q.caja.x += dx;
                q.caja.y += dy;
            }
            let repetido = lineas.iter().chain(out.iter()).any(|o: &LineaOcr| {
                let ix = o.caja.derecha().min(l.caja.derecha()) - o.caja.x.max(l.caja.x);
                let iy = o.caja.abajo().min(l.caja.abajo()) - o.caja.y.max(l.caja.y);
                ix > 0.0 && iy > 0.0 && ix * iy > 0.3 * l.caja.ancho * l.caja.alto
            });
            if !repetido {
                out.push(l);
            }
        }
    }
    out
}

/// Si el modelo leyó la viñeta como una letra suelta («e», «o», «.») al principio del renglón,
/// esa palabra se quita (la viñeta va como figura).
fn quitar_vinetas_leidas(lineas: &mut [LineaOcr], maq: &mut Maqueta) {
    for v in &maq.vinetas {
        let Some(l) = lineas.get_mut(v.linea) else { continue };
        let Some(p) = l.palabras.first() else { continue };
        let solapa = p.caja.x < v.caja.derecha() + 1.0 && p.caja.ancho < l.altura_tinta * 1.2;
        if solapa && p.texto.chars().count() <= 2 && l.palabras.len() > 1 {
            l.palabras.remove(0);
            let x = l.palabras[0].caja.x;
            l.caja.ancho -= x - l.caja.x;
            l.caja.x = x;
            l.texto = l.palabras.iter().map(|p| p.texto.as_str()).collect::<Vec<_>>().join(" ");
        }
    }
    // Un «?» suelto al empezar un renglón es un signo que el modelo no conoce: la viñeta de una lista
    // (que no se ha podido medir como tal).
    for l in lineas.iter_mut() {
        // (O pegado a la primera palabra: «?Exclusive».)
        let pegado = l.palabras.first().is_some_and(|p| p.texto.len() > 3 && p.texto.strip_prefix('?').is_some_and(|r| r.starts_with(char::is_uppercase) && !r.contains('?')));
        if pegado {
            let p = &mut l.palabras[0];
            p.texto.remove(0);
            let mut v = p.clone();
            v.texto = "•".into();
            v.caja.ancho = (l.altura_tinta * 0.5).min(p.caja.ancho * 0.2);
            let x1 = p.caja.derecha();
            p.caja.x += v.caja.ancho * 1.6;
            p.caja.ancho = x1 - p.caja.x;
            l.palabras.insert(0, v);
        }
        if pegado || (l.palabras.len() > 1 && l.palabras[0].texto == "?") {
            l.palabras[0].texto = "•".into();
            l.texto = l.palabras.iter().map(|p| p.texto.as_str()).collect::<Vec<_>>().join(" ");
        }
    }
}

/// Lo que no es texto (ver [`maqueta`]) como elementos de la hoja: figuras recortadas (o
/// rectángulos de color si son lisas), rayas y viñetas.
fn no_texto(maq: &Maqueta, lineas: &[LineaOcr], color: &RgbImage, escala: (f32, f32), origen: (f32, f32), recursos: &Arc<Recursos>, hoja: usize) -> Vec<Elemento> {
    let pt = |x: f32, y: f32| (origen.0 + x * escala.0, origen.1 + y * escala.1);
    let gris = |g: u8| Color { r: g, g, b: g, a: 255 };
    let mut out = Vec::new();
    for (k, f) in maq.figuras.iter().enumerate() {
        let (recorte, liso) = maqueta::recortar(color, f.caja, lineas, &maq.vinetas);
        crate::reconocer::depurar(|| format!("figura {:.0},{:.0} {:.0}x{:.0} lisa {:?}", f.caja.x, f.caja.y, f.caja.ancho, f.caja.alto, liso));
        let (x, y) = pt(f.caja.x, f.caja.y);
        let rect = Rect::nuevo(x, y, recorte.width() as f32 * escala.0, recorte.height() as f32 * escala.1);
        if let Some([r, g, b]) = liso {
            let c = Color { r, g, b, a: 255 };
            // Una celda lisa entre rayas de la rejilla llega hasta ellas (el escaneo deja un filo
            // claro junto a la raya): así la celda entera sale sombreada.
            let k = f.caja;
            let cerca = |v: f32, borde: f32, hacia: f32| (v - borde) * hacia >= -2.0 && (v - borde) * hacia <= 14.0;
            let vert = |borde: f32, hacia: f32| maq.rayas.iter().filter(|v| !v.horizontal && cerca(v.pos, borde, hacia) && v.desde <= k.y + 6.0 && v.hasta >= k.abajo() - 6.0).map(|v| v.pos).min_by(|a, b| (a - borde).abs().total_cmp(&(b - borde).abs()));
            let hor = |borde: f32, hacia: f32| maq.rayas.iter().filter(|v| v.horizontal && cerca(v.pos, borde, hacia) && v.desde <= k.x + 6.0 && v.hasta >= k.derecha() - 6.0).map(|v| v.pos).min_by(|a, b| (a - borde).abs().total_cmp(&(b - borde).abs()));
            let (x0, x1) = (vert(k.x, -1.0).unwrap_or(k.x), vert(k.derecha(), 1.0).unwrap_or(k.derecha()));
            let (y0, y1) = (hor(k.y, -1.0).unwrap_or(k.y), hor(k.abajo(), 1.0).unwrap_or(k.abajo()));
            let (px0, py0) = pt(x0, y0);
            let (px1, py1) = pt(x1, y1);
            let rect = if (x0, x1, y0, y1) != (k.x, k.derecha(), k.y, k.abajo()) { Rect::nuevo(px0, py0, px1 - px0, py1 - py0) } else { rect };
            out.push(Elemento::Rect { rect, relleno: Some(Relleno::Solido(c)), borde: None });
            // Una celda oscura de una tabla (una raya vertical de la rejilla nace o acaba en su
            // borde): sus bordes de arriba y abajo son rayas de la rejilla, que el escaneo no deja
            // ver porque se funden con la banda.
            let k = f.caja;
            let en_rejilla = maq.rayas.iter().any(|v| !v.horizontal && v.pos >= k.x - 4.0 && v.pos <= k.derecha() + 4.0 && ((v.desde - k.y).abs() < 8.0 || (v.hasta - k.abajo()).abs() < 8.0));
            if en_rejilla {
                for y in [k.y, k.abajo()] {
                    out.push(Elemento::Linea { desde: pt(k.x, y), hasta: pt(k.derecha(), y), trazo: Trazo::solido(c, (escala.1).max(0.25)) });
                }
            }
            continue;
        }
        let mut bytes = Vec::new();
        // Las grandes en JPEG (fotos), las pequeñas en PNG (logotipos, firmas: bordes nítidos).
        let grande = recorte.width() * recorte.height() > 250_000;
        let fmt = if grande { image::ImageFormat::Jpeg } else { image::ImageFormat::Png };
        if image::DynamicImage::ImageRgb8(recorte).write_to(&mut std::io::Cursor::new(&mut bytes), fmt).is_err() {
            continue;
        }
        let id: Arc<str> = Arc::from(format!("ocr-h{}-f{}", hoja + 1, k + 1));
        recursos.poner(id.clone(), Arc::from(bytes));
        out.push(Elemento::Imagen { id, rect, recorte: None, opacidad: 1.0 });
    }
    for r in &maq.rayas {
        let (desde, hasta) = if r.horizontal { (pt(r.desde, r.pos), pt(r.hasta, r.pos)) } else { (pt(r.pos, r.desde), pt(r.pos, r.hasta)) };
        let grosor = r.grosor * if r.horizontal { escala.1 } else { escala.0 };
        let g = if r.gris < 90 { 0 } else { r.gris };
        out.push(Elemento::Linea { desde, hasta, trazo: Trazo::solido(gris(g), grosor.max(0.25)) });
    }
    for r in &maq.recuadros {
        let (x0, y0) = pt(r.caja.x, r.caja.y);
        let (x1, y1) = pt(r.caja.derecha(), r.caja.abajo());
        let borde = Some(Trazo::solido(gris(if r.gris < 90 { 0 } else { r.gris }), (r.grosor * escala.0).max(0.25)));
        if r.radio > 0.0 {
            out.push(Elemento::Trayecto { figuras: vec![rect_redondeado(x0, y0, x1, y1, r.radio * escala.0)], relleno: None, borde });
        } else {
            out.push(Elemento::Rect { rect: Rect::nuevo(x0, y0, x1 - x0, y1 - y0), relleno: None, borde });
        }
    }
    for v in &maq.vinetas {
        let (x0, y0) = pt(v.caja.x, v.caja.y);
        let (x1, y1) = pt(v.caja.derecha(), v.caja.abajo());
        let c = gris(if v.gris < 90 { 0 } else { v.gris });
        if v.cuadrada {
            out.push(Elemento::Rect { rect: Rect::nuevo(x0, y0, x1 - x0, y1 - y0), relleno: Some(Relleno::Solido(c)), borde: None });
        } else {
            out.push(Elemento::Trayecto { figuras: vec![elipse(x0, y0, x1, y1)], relleno: Some(Relleno::Solido(c)), borde: None });
        }
    }
    out
}

/// Un rectángulo de esquinas redondeadas (radio `r`).
fn rect_redondeado(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> FiguraTrayecto {
    let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0);
    let k = r * (1.0 - 0.552_284_8);
    use TramoTrayecto::{Bezier as B, Linea as L};
    FiguraTrayecto {
        inicio: (x0 + r, y0),
        tramos: vec![
            L(x1 - r, y0),
            B((x1 - k, y0), (x1, y0 + k), (x1, y0 + r)),
            L(x1, y1 - r),
            B((x1, y1 - k), (x1 - k, y1), (x1 - r, y1)),
            L(x0 + r, y1),
            B((x0 + k, y1), (x0, y1 - k), (x0, y1 - r)),
            L(x0, y0 + r),
            B((x0, y0 + k), (x0 + k, y0), (x0 + r, y0)),
        ],
        cerrada: true,
        rellenar: false,
        trazar: true,
        ..Default::default()
    }
}

/// Una elipse inscrita en la caja, con cuatro Bézier.
fn elipse(x0: f32, y0: f32, x1: f32, y1: f32) -> FiguraTrayecto {
    let (cx, cy, rx, ry) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, (x1 - x0) / 2.0, (y1 - y0) / 2.0);
    let k = 0.552_284_8;
    FiguraTrayecto {
        inicio: (cx + rx, cy),
        tramos: vec![
            TramoTrayecto::Bezier((cx + rx, cy + k * ry), (cx + k * rx, cy + ry), (cx, cy + ry)),
            TramoTrayecto::Bezier((cx - k * rx, cy + ry), (cx - rx, cy + k * ry), (cx - rx, cy)),
            TramoTrayecto::Bezier((cx - rx, cy - k * ry), (cx - k * rx, cy - ry), (cx, cy - ry)),
            TramoTrayecto::Bezier((cx + k * rx, cy - ry), (cx + rx, cy - k * ry), (cx + rx, cy)),
        ],
        cerrada: true,
        rellenar: true,
        trazar: false,
        ..Default::default()
    }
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

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::reconocer::{CajaPx, PalabraOcr};

    fn texto(t: &str) -> Texto {
        Texto { x: 0.0, y: 0.0, letra: Letra::nueva("Arial", 10.0), color: Color { r: 0, g: 0, b: 0, a: 0 }, texto: t.into(), subrayado: None, tachado: false, espaciado: 0.0, extra_espacio: 0.0, ancho: 0.0, campo: None, enlace: None }
    }

    fn renglon(x: f32, ancho: f32, base: f32, tam: f32) -> LineaOcr {
        let caja = CajaPx { x, y: base - tam * 0.95, ancho, alto: tam * 1.2 };
        LineaOcr { texto: "x".into(), caja, base, altura_tinta: tam * TINTA_POR_CUERPO, palabras: vec![PalabraOcr { texto: "x".into(), caja, confianza: 1.0 }], confianza: 1.0, angulo: 0.0 }
    }

    #[test]
    fn un_logotipo_leido_como_texto_sigue_siendo_figura() {
        let mut lineas: Vec<LineaOcr> = (0..5).map(|k| renglon(10.0, 200.0, 100.0 + k as f32 * 20.0, 10.0)).collect();
        let tam = lineas[0].altura_tinta;
        let mut logo = renglon(10.0, 80.0, 300.0, 10.0 * 40.0 / tam.max(1.0));
        logo.texto = "linn".into();
        logo.altura_tinta = tam * 4.0;
        lineas.push(logo.clone());
        let mut maq = Maqueta::default();
        assert!(!quitar_logotipos(&mut lineas, &maq));
        maq.figuras.push(maqueta::Figura { caja: crate::CajaPx { x: logo.caja.x - 5.0, y: logo.caja.y - 5.0, ancho: logo.caja.ancho + 10.0, alto: logo.caja.alto + 10.0 } });
        assert!(quitar_logotipos(&mut lineas, &maq));
        assert_eq!(lineas.len(), 5);
    }

    #[test]
    fn capa_legible_distingue_la_basura() {
        let buena = [texto("The Struggle Within. Here in the house"), texto("where Clara Barton spent the last 15 years")];
        assert!(capa_legible(&buena));
        let mala = [texto("G8i':Fig:::+::!gii-\"i"), texto("`'  `f,S,-+1;w-t`i#?tr .I.#P\\Jn.i +`a"), texto("Declassified")];
        assert!(!capa_legible(&mala));
    }

    /// La capa de otro programa ocupa menos que la tinta del escaneo: la caja crece hasta el final
    /// del renglón (con sus huecos entre palabras), pero no se mete en el texto siguiente ni en un
    /// dibujo macizo.
    #[test]
    fn la_caja_de_la_capa_se_ajusta_a_la_tinta() {
        let mut img = GrayImage::from_pixel(600, 100, image::Luma([240]));
        let mut pintar = |x0: u32, x1: u32, y0: u32, y1: u32| {
            for y in y0..y1 {
                for x in x0..x1 {
                    img.put_pixel(x, y, image::Luma([20]));
                }
            }
        };
        // «Palabras» de 17 px separadas 11 px, de x = 50 a x = 319; base y = 50, letras de 14 px.
        for k in 0..10 {
            let x = 50 + k * 28;
            for s in 0..4 {
                pintar(x + s * 5, x + s * 5 + 2, 36, 50);
            }
        }
        // Un bloque macizo (una foto) a la derecha, separado por menos de un cuerpo.
        pintar(345, 600, 20, 80);
        let mut lineas = vec![renglon(50.0, 150.0, 50.0, 20.0)];
        ajustar_a_tinta(&img, &mut lineas);
        let k = lineas[0].caja;
        assert!(k.derecha() >= 315.0 && k.derecha() <= 345.0, "derecha {}", k.derecha());
        // Con otro texto en el mismo renglón, no se pasa de él.
        let mut lineas = vec![renglon(50.0, 100.0, 50.0, 20.0), renglon(218.0, 100.0, 50.0, 20.0)];
        ajustar_a_tinta(&img, &mut lineas);
        assert!(lineas[0].caja.derecha() <= 218.0, "derecha {}", lineas[0].caja.derecha());
    }
}
