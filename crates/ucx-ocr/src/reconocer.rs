//! **Imagen → renglones reconocidos**, con `ocrs`.
//!
//! El camino es el de `ocrs` (detección de palabras → renglones → reconocimiento), con tres cosas
//! más: la probabilidad de la detección se guarda por palabra (para dar una confianza), la página
//! se endereza si está torcida (se mide la pendiente de los renglones y, si pasa de medio grado, se
//! gira la imagen y se vuelve a detectar), y de cada renglón se mide en la tinta su línea base y
//! la altura de las mayúsculas, que es lo que hace falta para poner el texto encima en su sitio.

use image::GrayImage;
use ocrs::{ImageSource, OcrEngine, TextItem};
use rten_imageproc::{BoundingRect, RetrievalMode, RotatedRect, find_contours, min_area_rect, simplify_polygon};
use rten_tensor::prelude::*;
use rten_tensor::NdTensor;

use crate::modelos::motor;

/// Una caja en píxeles de la imagen (origen arriba a la izquierda).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CajaPx {
    pub x: f32,
    pub y: f32,
    pub ancho: f32,
    pub alto: f32,
}

impl CajaPx {
    pub fn derecha(&self) -> f32 {
        self.x + self.ancho
    }
    pub fn abajo(&self) -> f32 {
        self.y + self.alto
    }
}

/// Una palabra reconocida.
#[derive(Debug, Clone, PartialEq)]
pub struct PalabraOcr {
    pub texto: String,
    pub caja: CajaPx,
    /// 0..1: probabilidad media de la detección en la palabra por lo verosímil de lo leído
    /// (`ocrs` no da la probabilidad del reconocimiento; ver [`LineaOcr::confianza`]).
    pub confianza: f32,
}

/// Un renglón reconocido.
///
/// Si la página estaba torcida (`angulo` ≠ 0), las cajas son las del renglón **enderezado**
/// (ancho y alto reales) puestas con su centro donde está el renglón en la imagen original.
#[derive(Debug, Clone, PartialEq)]
pub struct LineaOcr {
    pub texto: String,
    pub caja: CajaPx,
    /// La línea base medida en la tinta (y en píxeles, en el marco de `caja`).
    pub base: f32,
    /// De la línea base a lo alto de la tinta (mayúsculas, astas y tildes), en píxeles.
    pub altura_tinta: f32,
    pub palabras: Vec<PalabraOcr>,
    /// Media de las confianzas de las palabras, pesada por su número de letras. Es una
    /// estimación: la detección casi nunca falla en texto impreso, lo que puede fallar es la
    /// lectura, y esa parte solo se juzga por lo verosímil de los caracteres.
    pub confianza: f32,
    /// Giro de la página en grados (positivo = los renglones bajan hacia la derecha).
    pub angulo: f32,
}

/// Reconoce el texto de una imagen (PNG, JPEG, TIFF, BMP, GIF o WebP).
pub fn reconocer_imagen(bytes: &[u8]) -> Result<Vec<LineaOcr>, String> {
    let img = image::load_from_memory(bytes).map_err(|e| format!("Imagen no válida para OCR: {e}"))?;
    reconocer_gris(&img.into_luma8())
}

/// Reconoce el texto de una imagen en grises ya decodificada (con tildes devueltas si es
/// castellano).
pub fn reconocer_gris(img: &GrayImage) -> Result<Vec<LineaOcr>, String> {
    reconocer_gris_con(img, true)
}

/// Altura de palabra detectada (px, la caja del detector antes de ampliarla) con la que mejor lee
/// el modelo: entrenado con texto de pantalla y fotos, con letras grandes pierde letras finales
/// («wil», «Tota»): a 300 ppp un cuerpo 11 da cajas de ~31 px y lee mucho mejor reducido a la
/// mitad (medido: CER 3,5 % → 0,3 % en inglés).
const ALTURA_IDEAL: f32 = 18.0;

/// Los renglones con menos confianza que esto son ruido (motas, bordes del escaneo).
pub(crate) const CONFIANZA_RUIDO: f32 = 0.35;

/// Una página reconocida en su marco **enderezado**: si estaba torcida, `enderezada` es la imagen
/// girada (mismo tamaño que la original) y las cajas de `lineas` son las de esa imagen.
pub struct PaginaOcr {
    pub lineas: Vec<LineaOcr>,
    /// Giro medido de la página, en grados (positivo = los renglones bajaban hacia la derecha).
    pub angulo: f32,
    /// La imagen enderezada (`None` si no hizo falta girarla: vale la original).
    pub enderezada: Option<GrayImage>,
    /// Cuartos de vuelta (en el sentido del reloj) que hubo que dar a la imagen para que el texto
    /// quedara derecho: 1 y 3, una página escaneada de lado; 2, boca abajo. `enderezada` ya los
    /// lleva dados (con 1 y 3 su ancho es el alto de la original).
    pub cuartos: u8,
}

impl PaginaOcr {
    /// Lleva las cajas del marco enderezado al de la imagen original (solo se mueven los centros
    /// de las cajas: el texto de cada renglón sigue horizontal).
    pub fn al_marco_original(mut self, ancho: u32, alto: u32) -> Vec<LineaOcr> {
        if self.cuartos % 4 != 0 {
            let cuartos = std::mem::take(&mut self.cuartos) % 4;
            let (aw, ah) = if cuartos % 2 == 1 { (alto, ancho) } else { (ancho, alto) };
            let mut lineas = self.al_marco_original(aw, ah);
            for l in &mut lineas {
                let (x, y) = (l.caja.x + l.caja.ancho / 2.0, l.caja.y + l.caja.alto / 2.0);
                let (w, h) = (ancho as f32, alto as f32);
                let (ox, oy) = match cuartos {
                    1 => (y, h - x),
                    2 => (w - x, h - y),
                    _ => (w - y, x),
                };
                desplazar(l, ox - x, oy - y);
            }
            return lineas;
        }
        if self.angulo == 0.0 || self.enderezada.is_none() {
            return self.lineas;
        }
        let (s, c) = self.angulo.to_radians().sin_cos();
        let (cx, cy) = (ancho as f32 / 2.0, alto as f32 / 2.0);
        for l in &mut self.lineas {
            let (mx, my) = (l.caja.x + l.caja.ancho / 2.0 - cx, l.caja.y + l.caja.alto / 2.0 - cy);
            let dx = c * mx - s * my + cx - (l.caja.x + l.caja.ancho / 2.0);
            let dy = s * mx + c * my + cy - (l.caja.y + l.caja.alto / 2.0);
            l.caja.x += dx;
            l.caja.y += dy;
            l.base += dy;
            for p in &mut l.palabras {
                p.caja.x += dx;
                p.caja.y += dy;
            }
        }
        self.lineas
    }
}

/// Como [`reconocer_gris`]; `idioma` = `false` deja el texto tal cual sale del modelo (con «?»
/// donde había una letra que el modelo no conoce). Las cajas van en el marco de la imagen dada.
pub fn reconocer_gris_con(img: &GrayImage, idioma: bool) -> Result<Vec<LineaOcr>, String> {
    let (w, h) = img.dimensions();
    Ok(reconocer_pagina(img, idioma)?.al_marco_original(w, h))
}

/// Por debajo de este giro (grados) la página no se endereza: los renglones de una tabla de 18 cm
/// se desplazan menos de 0,6 mm de un lado a otro.
const GIRO_MINIMO: f32 = 0.2;

/// Reconoce una página y la devuelve en su marco enderezado (ver [`PaginaOcr`]).
pub fn reconocer_pagina(img: &GrayImage, idioma: bool) -> Result<PaginaOcr, String> {
    reconocer_orientando(img, idioma, CONFIANZA_RUIDO, true)
}

/// Como [`reconocer_pagina`], descartando como ruido los renglones con menos confianza que `ruido`
/// (para releer un recorte pequeño donde se sabe que hay algo: una cifra suelta da poca confianza).
pub(crate) fn reconocer_pagina_ruido(img: &GrayImage, idioma: bool, ruido: f32) -> Result<PaginaOcr, String> {
    reconocer_orientando(img, idioma, ruido, false)
}

/// Lo que hace [`reconocer_pagina`]; con `orientar`, una página escaneada de lado o boca abajo se
/// pone derecha antes de leerla (ver [`PaginaOcr::cuartos`]).
fn reconocer_orientando(img: &GrayImage, idioma: bool, ruido: f32, orientar: bool) -> Result<PaginaOcr, String> {
    let m = motor()?;
    let (w, h) = img.dimensions();
    if w < 8 || h < 8 {
        return Ok(PaginaOcr { lineas: Vec::new(), angulo: 0.0, enderezada: None, cuartos: 0 });
    }
    // 1. Sonda: una imagen grande se mide ya reducida a la mitad (detectar cuesta en proporción a
    //    los píxeles). De ella salen la altura de las palabras (la escala) y el giro.
    let f_sonda = if w.max(h) > 2000 { 0.5 } else { 1.0 };
    let sonda: std::borrow::Cow<GrayImage> = if f_sonda < 1.0 { std::borrow::Cow::Owned(redimensionar(img, f_sonda)) } else { std::borrow::Cow::Borrowed(img) };
    let (palabras, renglones) = detectar(m, &sonda)?;
    if orientar {
        let cuartos = orientacion(m, &sonda, &palabras, &renglones)?;
        if cuartos != 0 {
            depurar(|| format!("página girada: {cuartos} cuartos de vuelta"));
            drop(sonda);
            let derecha = girar_cuartos(img, cuartos);
            let mut p = reconocer_orientando(&derecha, idioma, ruido, false)?;
            p.cuartos = cuartos;
            p.enderezada.get_or_insert(derecha);
            return Ok(p);
        }
    }
    let escala = escala_lectura(&palabras, f_sonda);
    // 2. El giro: la página entera se endereza (a su resolución) y todo sigue en ese marco, así
    //    las celdas de una fila de tabla y las columnas quedan alineadas de verdad.
    let angulo = inclinacion(&renglones);
    let enderezada = (angulo.abs() > GIRO_MINIMO && angulo.abs() < 15.0).then(|| girar(img, angulo));
    let base: &GrayImage = enderezada.as_ref().unwrap_or(img);
    let (palabras, renglones, actual) = if enderezada.is_none() && escala == f_sonda {
        (palabras, renglones, sonda)
    } else {
        // El detector siempre mira la imagen reducida a su entrada fija (800×600): si la página no
        // se ha girado y es mayor que eso a las dos escalas, volver a detectar daría lo mismo.
        let reutilizar = enderezada.is_none() && [f_sonda, escala].iter().all(|f| w as f32 * f >= ENTRADA_DETECTOR.0 && h as f32 * f >= ENTRADA_DETECTOR.1);
        drop(sonda);
        let actual: std::borrow::Cow<GrayImage> = if escala == 1.0 { std::borrow::Cow::Borrowed(base) } else { std::borrow::Cow::Owned(redimensionar(base, escala)) };
        if reutilizar {
            let p = reescalar(&palabras, escala / f_sonda);
            let r = ocrs_renglones(m, &p.iter().map(|p| p.rect).collect::<Vec<_>>());
            (p, r, actual)
        } else {
            let (p, r) = detectar(m, &actual)?;
            (p, r, actual)
        }
    };
    let (renglones, canales) = partir_en_canales(partir_saltos(renglones));
    let lineas = leer(m, &actual, &palabras, &renglones, 0.0, (0.0, 0.0))?;
    drop(actual);
    let girada = enderezada.is_some();
    let lineas = rematar(lineas, enderezada.as_ref().unwrap_or(img), escala, if girada { angulo } else { 0.0 }, idioma, ruido, &canales);
    Ok(PaginaOcr { lineas, angulo: if girada { angulo } else { 0.0 }, enderezada, cuartos: 0 })
}

/// Una imagen girada `cuartos` cuartos de vuelta en el sentido del reloj.
pub fn girar_cuartos<P: image::Pixel + 'static>(img: &image::ImageBuffer<P, Vec<P::Subpixel>>, cuartos: u8) -> image::ImageBuffer<P, Vec<P::Subpixel>> {
    match cuartos % 4 {
        1 => image::imageops::rotate90(img),
        2 => image::imageops::rotate180(img),
        3 => image::imageops::rotate270(img),
        _ => img.clone(),
    }
}

/// Los cuartos de vuelta que hay que dar a la página para que el texto quede derecho.
///
/// De lado o no: las palabras detectadas son más altas que anchas. Derecha o boca abajo: en las
/// letras latinas sobresale mucha más tinta por arriba (mayúsculas, b, d, h, l, t, tildes) que por
/// abajo (g, p, q, y); si eso no lo deja claro, se leen unos pocos renglones de las dos maneras y
/// gana la que da palabras.
fn orientacion(m: &OcrEngine, sonda: &GrayImage, palabras: &[Detectada], renglones: &Renglones) -> Result<u8, String> {
    let (mut horizontales, mut verticales) = (0usize, 0usize);
    for p in palabras.iter().filter(|p| p.prob > 0.4) {
        let c = caja_de(&p.rect);
        let (w, h) = (c.x1 - c.x0, c.y1 - c.y0);
        if w > h * 1.8 {
            horizontales += 1;
        } else if h > w * 1.8 {
            verticales += 1;
        }
    }
    let de_lado = verticales >= 12 && verticales > horizontales * 3;
    if !de_lado && horizontales < 12 {
        return Ok(0);
    }
    if !de_lado {
        return Ok(if boca_abajo(m, sonda, palabras, renglones)? { 2 } else { 0 });
    }
    let girada = girar_cuartos(sonda, 1);
    let (p, r) = detectar(m, &girada)?;
    Ok(if boca_abajo(m, &girada, &p, &r)? { 3 } else { 1 })
}

/// `true` si los renglones (horizontales) de `img` están boca abajo. Ver [`orientacion`].
fn boca_abajo(m: &OcrEngine, img: &GrayImage, palabras: &[Detectada], renglones: &Renglones) -> Result<bool, String> {
    let (arriba, abajo) = tinta_que_sobresale(img, palabras);
    depurar(|| format!("tinta que sobresale: {arriba} por arriba, {abajo} por abajo"));
    if arriba as f32 > abajo as f32 * 1.4 {
        return Ok(false);
    }
    // Unos renglones ni cortos ni larguísimos, repartidos por la página.
    let ancho = |r: &Vec<RotatedRect>| r.iter().map(|w| w.width().max(w.height())).sum::<f32>();
    let mut cuales: Vec<&Vec<RotatedRect>> = renglones.iter().filter(|r| (3..=14).contains(&r.len())).collect();
    cuales.sort_by(|a, b| ancho(b).total_cmp(&ancho(a)));
    cuales.truncate(cuales.len().div_ceil(2));
    let paso = cuales.len().div_ceil(6).max(1);
    let elegidos: Renglones = cuales.into_iter().step_by(paso).cloned().collect();
    if elegidos.is_empty() {
        return Ok(false);
    }
    let (w, h) = (img.width() as f32, img.height() as f32);
    let al_reves: Renglones = elegidos
        .iter()
        .map(|r| {
            r.iter()
                .rev()
                .map(|p| {
                    let c = p.center();
                    RotatedRect::new(rten_imageproc::Point::from_yx(h - c.y, w - c.x), p.up_axis(), p.width(), p.height())
                })
                .collect()
        })
        .collect();
    let nota = |img: &GrayImage, r: &Renglones| -> Result<f32, String> {
        let textos = reconocer_renglones(m, img, r)?;
        Ok(textos.iter().flatten().map(|t| crate::espanol::legibilidad(&t.to_string())).sum())
    };
    let (derecho, reves) = (nota(img, &elegidos)?, nota(&girar_cuartos(img, 2), &al_reves)?);
    depurar(|| format!("legibilidad: {derecho:.1} como está, {reves:.1} boca abajo"));
    Ok(reves > derecho * 1.5 + 5.0)
}

/// La tinta (en píxeles) que sobresale por arriba y por abajo de la franja de las minúsculas en
/// las palabras detectadas.
fn tinta_que_sobresale(img: &GrayImage, palabras: &[Detectada]) -> (u64, u64) {
    let (w, h) = img.dimensions();
    let (mut arriba, mut abajo) = (0u64, 0u64);
    let buenas = palabras.iter().filter(|p| p.prob > 0.4).map(|p| caja_de(&p.rect)).filter(|c| c.x1 - c.x0 > (c.y1 - c.y0) * 1.8 && c.y1 - c.y0 >= 6.0);
    for c in buenas.take(400) {
        let m = (c.y1 - c.y0) * 0.25;
        let (x0, x1) = (c.x0.max(0.0) as u32, (c.x1.ceil().max(0.0) as u32).min(w));
        let (y0, y1) = ((c.y0 - m).max(0.0) as u32, ((c.y1 + m).ceil().max(0.0) as u32).min(h));
        if x1 <= x0 + 4 || y1 <= y0 + 6 {
            continue;
        }
        let px = |x: u32, y: u32| img.get_pixel(x, y).0[0];
        let (mut min, mut max) = (255u8, 0u8);
        for y in y0..y1 {
            for x in x0..x1 {
                min = min.min(px(x, y));
                max = max.max(px(x, y));
            }
        }
        if max < min.saturating_add(60) {
            continue;
        }
        let u = (min as u16 + max as u16) / 2;
        let perfil: Vec<u32> = (y0..y1).map(|y| (x0..x1).filter(|&x| (px(x, y) as u16) < u).count() as u32).collect();
        let pico = *perfil.iter().max().unwrap_or(&0);
        let Some(i) = perfil.iter().position(|&n| n == pico) else { continue };
        let denso = (pico as f32 * 0.4) as u32;
        let (mut a, mut b) = (i, i);
        while a > 0 && perfil[a - 1] >= denso {
            a -= 1;
        }
        while b + 1 < perfil.len() && perfil[b + 1] >= denso {
            b += 1;
        }
        // Hasta el primer renglón de píxeles vacío (lo de más allá es de otro renglón).
        let suma = |v: &mut dyn Iterator<Item = &u32>| v.take_while(|&&n| n > 0).map(|&n| n as u64).sum::<u64>();
        arriba += suma(&mut perfil[..a].iter().rev());
        abajo += suma(&mut perfil[b + 1..].iter());
    }
    (arriba, abajo)
}

/// Ancho y alto de la entrada fija del detector.
const ENTRADA_DETECTOR: (f32, f32) = (600.0, 800.0);
/// Lo que se amplía por cada lado la caja que da el detector (igual que `ocrs`), y el área mínima.
const AMPLIACION: f32 = 3.0;
const AREA_MINIMA: f32 = 100.0;

/// Las palabras detectadas en una imagen, en el marco de la misma imagen a `f` veces su tamaño (la
/// ampliación de las cajas es siempre la misma en píxeles).
fn reescalar(palabras: &[Detectada], f: f32) -> Vec<Detectada> {
    palabras
        .iter()
        .map(|p| {
            let c = p.rect.center();
            let lado = |l: f32| ((l - 2.0 * AMPLIACION) * f).max(1.0) + 2.0 * AMPLIACION;
            let rect = RotatedRect::new(rten_imageproc::Point::from_yx(c.y * f, c.x * f), p.rect.up_axis(), lado(p.rect.width()), lado(p.rect.height()));
            Detectada { rect, prob: p.prob }
        })
        .filter(|p| p.rect.area() >= AREA_MINIMA)
        .collect()
}

/// Una franja vertical de papel entre dos columnas de texto, en píxeles.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Canal {
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
}

/// Los canales entre columnas: franjas verticales sin ninguna palabra, de al menos 1,2 veces la
/// altura de las palabras (los «ríos» de un texto en una columna son más estrechos) y seguidas
/// durante cinco renglones o más, con texto de verdad (no una
/// numeración ni unas viñetas) a los dos lados. `ocrs` solo separa columnas si el canal es ancho;
/// con uno estrecho junta en un renglón los de las dos columnas.
fn canales(renglones: &[Vec<Caja>]) -> Vec<Canal> {
    let mut altos: Vec<f32> = renglones.iter().flatten().map(|c| c.y1 - c.y0).collect();
    if altos.len() < 20 {
        return Vec::new();
    }
    altos.sort_by(f32::total_cmp);
    let alto = altos[altos.len() / 2];
    // (Y más del doble de un espacio corriente: en una lista de renglones casi iguales, «Producto de
    // catálogo 23074», los espacios caen unos debajo de otros.)
    let mut espacios: Vec<f32> = renglones.iter().flat_map(|r| r.windows(2)).map(|p| p[1].x0 - p[0].x1).filter(|h| *h > 0.0).collect();
    espacios.sort_by(f32::total_cmp);
    let espacio = espacios.get(espacios.len() / 2).copied().unwrap_or(0.0);
    let (hueco_min, min_filas) = ((alto * 1.2).max(espacio * 2.2), 5);
    let cajas: Vec<Caja> = renglones.iter().flatten().copied().collect();
    let mut out: Vec<Canal> = Vec::new();
    // Cada hueco entre una palabra y la siguiente a su derecha (sean o no del mismo renglón: `ocrs`
    // puede haberlas separado ya) es una semilla: se alarga hacia arriba y hacia abajo hasta la
    // primera palabra que lo pisa.
    for a in &cajas {
        let ya = (a.y0 + a.y1) / 2.0;
        let sig = cajas.iter().filter(|b| b.x0 > a.x0 && (b.x0 + b.x1) / 2.0 > a.x1 && b.y0 < ya && ya < b.y1).min_by(|b, c| b.x0.total_cmp(&c.x0));
        if let Some(b) = sig {
            let p = [*a, *b];
            let (mut x0, mut x1) = (p[0].x1, p[1].x0);
            if x1 - x0 < hueco_min {
                continue;
            }
            let yc = (p[0].y0 + p[0].y1 + p[1].y0 + p[1].y1) / 4.0;
            if out.iter().any(|c| c.x0 < x1 && x0 < c.x1 && c.y0 < yc && yc < c.y1) {
                continue;
            }
            // Las palabras que se asoman al hueco, de la más cercana a la más lejana en vertical:
            // el hueco se estrecha con ellas mientras siga siendo ancho; si no, ahí se acaba.
            let (mut y0, mut y1) = (f32::MIN, f32::MAX);
            let mut cerca: Vec<&Caja> = cajas.iter().filter(|c| c.x0 < x1 && c.x1 > x0).collect();
            let dist = |c: &Caja| (c.y0 - yc).max(yc - c.y1).max(0.0);
            cerca.sort_by(|a, b| dist(a).total_cmp(&dist(b)));
            for c in cerca {
                if c.y1 <= y0 || c.y0 >= y1 {
                    continue;
                }
                let (n0, n1) = if (c.x0 + c.x1) / 2.0 < (x0 + x1) / 2.0 { (x0.max(c.x1), x1) } else { (x0, x1.min(c.x0)) };
                if n1 - n0 >= hueco_min {
                    (x0, x1) = (n0, n1);
                } else if (c.y0 + c.y1) / 2.0 < yc {
                    y0 = y0.max(c.y1);
                } else {
                    y1 = y1.min(c.y0);
                }
            }
            // El texto de cada lado pegado al canal: cuántas filas y lo ancho que es.
            let lado = |izquierda: bool| -> (usize, f32) {
                let mut filas: Vec<(f32, f32)> = Vec::new(); // (centro y, ancho)
                for t in renglones {
                    let suyas: Vec<&Caja> = t.iter().filter(|c| c.y1 > y0 && c.y0 < y1 && if izquierda { c.x1 <= x0 + 1.0 } else { c.x0 >= x1 - 1.0 }).collect();
                    let (Some(a), Some(b)) = (suyas.first(), suyas.last()) else { continue };
                    let dentro = (b.y0 + b.y1) / 2.0;
                    if dentro <= y0 || dentro >= y1 {
                        continue;
                    }
                    let separa = if izquierda { x0 - b.x1 } else { a.x0 - x1 };
                    if separa < alto * 12.0 && !filas.iter().any(|f| (f.0 - dentro).abs() < alto * 0.5) {
                        filas.push((dentro, b.x1 - a.x0));
                    }
                }
                let mut anchos: Vec<f32> = filas.iter().map(|f| f.1).collect();
                anchos.sort_by(f32::total_cmp);
                (filas.len(), anchos.get(anchos.len() / 2).copied().unwrap_or(0.0))
            };
            let (ni, ai) = lado(true);
            let (nd, ad) = lado(false);
            if ni >= min_filas && nd >= min_filas && ai >= alto * 8.0 && ad >= alto * 8.0 {
                out.push(Canal { x0, x1, y0, y1 });
            }
        }
    }
    out
}

/// Una caja alineada con los ejes, sin la ampliación del detector.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Caja {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

fn caja_de(r: &RotatedRect) -> Caja {
    let b = r.bounding_rect();
    Caja { x0: b.left() + AMPLIACION, y0: b.top() + AMPLIACION, x1: (b.right() - AMPLIACION).max(b.left() + AMPLIACION), y1: (b.bottom() - AMPLIACION).max(b.top() + AMPLIACION) }
}

/// Parte los renglones en los que una palabra lejana está a otra altura: al agrupar, `ocrs` se
/// conforma con que dos palabras se solapen 5 px en vertical, y el final de un renglón corto salta a
/// una palabra del de encima (que se queda sin ella). Suelta, vuelve luego con los suyos.
fn partir_saltos(renglones: Renglones) -> Renglones {
    let mut out = Vec::with_capacity(renglones.len());
    for r in renglones {
        let mut trozo: Vec<RotatedRect> = Vec::new();
        for w in r {
            if let Some(a) = trozo.last().map(caja_de) {
                let b = caja_de(&w);
                let alto = (a.y1 - a.y0).min(b.y1 - b.y0);
                let salto = ((a.y0 + a.y1) - (b.y0 + b.y1)).abs() / 2.0;
                if b.x0 - a.x1 > alto * 2.5 && salto > alto * 0.4 {
                    out.push(std::mem::take(&mut trozo));
                }
            }
            trozo.push(w);
        }
        out.push(trozo);
    }
    out
}

/// Parte los renglones que cruzan un canal entre columnas (antes de leerlos: cada trozo tiene su
/// línea base, y leído junto con el otro el texto sale mal).
fn partir_en_canales(renglones: Renglones) -> (Renglones, Vec<Canal>) {
    let cajas: Vec<Vec<Caja>> = renglones.iter().map(|r| r.iter().map(caja_de).collect()).collect();
    let canales = canales(&cajas);
    if canales.is_empty() {
        return (renglones, canales);
    }
    depurar(|| format!("canales: {canales:?}"));
    let mut out = Vec::with_capacity(renglones.len() + 8);
    for (r, cs) in renglones.into_iter().zip(cajas) {
        let mut trozo: Vec<RotatedRect> = Vec::new();
        for (k, w) in r.into_iter().enumerate() {
            if k > 0 {
                let (a, b) = (cs[k - 1], cs[k]);
                let y = (a.y0 + a.y1 + b.y0 + b.y1) / 4.0;
                let xm = |c: &Canal| (c.x0 + c.x1) / 2.0;
                if canales.iter().any(|c| c.y0 < y && y < c.y1 && a.x1 <= xm(c) && xm(c) <= b.x0) {
                    out.push(std::mem::take(&mut trozo));
                }
            }
            trozo.push(w);
        }
        out.push(trozo);
    }
    (out, canales)
}

/// `img` a `f` veces su tamaño (al menos 8 px por lado).
fn redimensionar(img: &GrayImage, f: f32) -> GrayImage {
    let (w, h) = img.dimensions();
    let (nw, nh) = (((w as f32 * f).round() as u32).max(8), ((h as f32 * f).round() as u32).max(8));
    let filtro = if f < 1.0 { image::imageops::FilterType::Triangle } else { image::imageops::FilterType::CatmullRom };
    image::imageops::resize(img, nw, nh, filtro)
}

/// La escala a la que se lee una imagen, por la altura de las palabras que se detectaron en ella
/// a `f_sonda` veces su tamaño (ver [`ALTURA_IDEAL`]); `f_sonda` si no hace falta cambiarla.
fn escala_lectura(palabras: &[Detectada], f_sonda: f32) -> f32 {
    let mut alturas: Vec<f32> = palabras.iter().filter(|p| p.prob > 0.4).map(|p| p.rect.width().min(p.rect.height()) / f_sonda).collect();
    alturas.sort_by(f32::total_cmp);
    let mediana = alturas.get(alturas.len() / 2).copied().unwrap_or(ALTURA_IDEAL);
    depurar(|| format!("{} palabras, altura mediana {mediana:.1} px", alturas.len()));
    let escala = if alturas.len() >= 3 && mediana > ALTURA_IDEAL * 1.3 {
        ALTURA_IDEAL / mediana
    } else if alturas.len() >= 3 && mediana < ALTURA_IDEAL * 0.6 {
        (ALTURA_IDEAL * 0.8 / mediana).min(2.5)
    } else {
        1.0
    };
    if alturas.len() < 3 || (escala / f_sonda - 1.0).abs() <= 0.2 { f_sonda } else { escala }
}

/// Lado de los mosaicos en que se juntan los recortes: cabe en la entrada fija del detector
/// (800×600) en cualquier orientación, así que no se reduce ni se deforma.
const LADO_MOSAICO: u32 = 600;
/// Papel entre dos recortes de un mosaico.
const HUECO_MOSAICO: u32 = 24;

/// Coloca las imágenes de tamaños `tams` en estantes dentro de mosaicos de [`LADO_MOSAICO`]:
/// `(mosaico, x, y)` de cada una, o `None` si no cabe en uno.
fn empaquetar(tams: &[(u32, u32)]) -> Vec<Option<(usize, u32, u32)>> {
    let mut orden: Vec<usize> = (0..tams.len()).collect();
    orden.sort_by_key(|&i| std::cmp::Reverse(tams[i].1));
    let mut out = vec![None; tams.len()];
    let (mut mosaico, mut x, mut y, mut alto_fila) = (0usize, 0u32, 0u32, 0u32);
    for i in orden {
        let (w, h) = tams[i];
        if w > LADO_MOSAICO || h > LADO_MOSAICO {
            continue;
        }
        if x + w > LADO_MOSAICO {
            (x, y, alto_fila) = (0, y + alto_fila + HUECO_MOSAICO, 0);
        }
        if y + h > LADO_MOSAICO {
            (mosaico, x, y, alto_fila) = (mosaico + 1, 0, 0, 0);
        }
        out[i] = Some((mosaico, x, y));
        x += w + HUECO_MOSAICO;
        alto_fila = alto_fila.max(h);
    }
    out
}

/// Los mosaicos con las imágenes puestas donde dice `sitios` (fondo blanco).
fn montar(imgs: &[&GrayImage], sitios: &[Option<(usize, u32, u32)>]) -> Vec<GrayImage> {
    let n = sitios.iter().flatten().map(|s| s.0 + 1).max().unwrap_or(0);
    let mut mosaicos: Vec<GrayImage> = (0..n).map(|_| GrayImage::from_pixel(LADO_MOSAICO, LADO_MOSAICO, image::Luma([255]))).collect();
    for (img, sitio) in imgs.iter().zip(sitios) {
        if let Some((k, x, y)) = *sitio {
            image::imageops::replace(&mut mosaicos[k], *img, x as i64, y as i64);
        }
    }
    mosaicos
}

fn mover_rect(r: &RotatedRect, dx: f32, dy: f32) -> RotatedRect {
    let c = r.center();
    RotatedRect::new(c.translate(dy, dx), r.up_axis(), r.width(), r.height())
}

/// Detecta las palabras y renglones de varias imágenes con una sola pasada del detector por
/// mosaico (el detector rellena su entrada hasta un tamaño fijo: un recorte de 40 px cuesta lo
/// mismo que una página entera). Cada resultado va en el marco de su imagen; `None` para las que
/// no caben en un mosaico.
fn detectar_juntas(m: &OcrEngine, imgs: &[&GrayImage]) -> Result<Vec<Option<(Vec<Detectada>, Renglones)>>, String> {
    let sitios = empaquetar(&imgs.iter().map(|i| i.dimensions()).collect::<Vec<_>>());
    let mosaicos = montar(imgs, &sitios);
    let mut out: Vec<Option<(Vec<Detectada>, Renglones)>> = sitios.iter().map(|s| s.map(|_| (Vec::new(), Vec::new()))).collect();
    for (k, mosaico) in mosaicos.iter().enumerate() {
        let palabras = detectar_sin_renglones(m, mosaico)?;
        for p in palabras {
            let c = p.rect.center();
            let dentro = sitios.iter().zip(imgs).position(|(s, img)| {
                matches!(*s, Some((j, x, y)) if j == k && c.x >= x as f32 && c.y >= y as f32 && c.x < (x + img.width()) as f32 && c.y < (y + img.height()) as f32)
            });
            if let Some(i) = dentro {
                let (_, x, y) = sitios[i].expect("puesta");
                out[i].as_mut().expect("puesta").0.push(Detectada { rect: mover_rect(&p.rect, -(x as f32), -(y as f32)), prob: p.prob });
            }
        }
    }
    for o in out.iter_mut().flatten() {
        let rects: Vec<RotatedRect> = o.0.iter().map(|p| p.rect).collect();
        o.1 = ocrs_renglones(m, &rects);
    }
    Ok(out)
}

/// Lee varias imágenes, cada una con sus palabras y renglones detectados (en su marco), con una
/// sola pasada del reconocimiento por mosaico. Devuelve los renglones de cada una en su marco
/// (`None` si no cupo en un mosaico).
fn leer_juntas(m: &OcrEngine, items: &[(&GrayImage, &[Detectada], &Renglones)]) -> Result<Vec<Option<Vec<LineaOcr>>>, String> {
    let imgs: Vec<&GrayImage> = items.iter().map(|i| i.0).collect();
    let sitios = empaquetar(&imgs.iter().map(|i| i.dimensions()).collect::<Vec<_>>());
    let mosaicos = montar(&imgs, &sitios);
    let mut out: Vec<Option<Vec<LineaOcr>>> = vec![None; items.len()];
    for (k, mosaico) in mosaicos.iter().enumerate() {
        let cuales: Vec<usize> = (0..items.len()).filter(|&i| matches!(sitios[i], Some((j, _, _)) if j == k)).collect();
        let mut todos: Renglones = Vec::new();
        let mut movidas: Vec<(Vec<Detectada>, Renglones)> = Vec::new();
        for &i in &cuales {
            let (_, x, y) = sitios[i].expect("puesta");
            let (dx, dy) = (x as f32, y as f32);
            let pal: Vec<Detectada> = items[i].1.iter().map(|p| Detectada { rect: mover_rect(&p.rect, dx, dy), prob: p.prob }).collect();
            let ren: Renglones = items[i].2.iter().map(|r| r.iter().map(|w| mover_rect(w, dx, dy)).collect()).collect();
            todos.extend(ren.iter().cloned());
            movidas.push((pal, ren));
        }
        let t = std::time::Instant::now();
        let mut textos = reconocer_renglones(m, mosaico, &todos)?.into_iter();
        depurar(|| format!("reconocimiento de {} renglones de {} recortes juntos: {:?}", todos.len(), cuales.len(), t.elapsed()));
        for (&i, (pal, ren)) in cuales.iter().zip(&movidas) {
            let suyos: Vec<Option<ocrs::TextLine>> = textos.by_ref().take(ren.len()).collect();
            let (_, x, y) = sitios[i].expect("puesta");
            let mut lineas = armar(mosaico, pal, ren, suyos, 0.0, (0.0, 0.0));
            for l in &mut lineas {
                desplazar(l, -(x as f32), -(y as f32));
            }
            out[i] = Some(lineas);
        }
    }
    Ok(out)
}

fn desplazar(l: &mut LineaOcr, dx: f32, dy: f32) {
    l.caja.x += dx;
    l.caja.y += dy;
    l.base += dy;
    for p in &mut l.palabras {
        p.caja.x += dx;
        p.caja.y += dy;
    }
}

/// [`reconocer_pagina_ruido`] de muchas imágenes pequeñas (recortes para releer) a la vez: lo
/// mismo, imagen por imagen, pero las detecciones y lecturas se hacen juntas en mosaicos (dos
/// pasadas del detector en total en vez de una o dos por recorte). Las que no caben en un mosaico
/// se reconocen solas.
pub(crate) fn reconocer_recortes(imgs: &[GrayImage], idioma: bool, ruido: f32) -> Vec<Result<PaginaOcr, String>> {
    if imgs.len() <= 1 {
        return imgs.iter().map(|i| reconocer_pagina_ruido(i, idioma, ruido)).collect();
    }
    let m = match motor() {
        Ok(m) => m,
        Err(e) => return imgs.iter().map(|_| Err(e.clone())).collect(),
    };
    match reconocer_recortes_con(m, imgs, idioma, ruido) {
        Ok(v) => v,
        Err(e) => imgs.iter().map(|_| Err(e.clone())).collect(),
    }
}

fn reconocer_recortes_con(m: &OcrEngine, imgs: &[GrayImage], idioma: bool, ruido: f32) -> Result<Vec<Result<PaginaOcr, String>>, String> {
    let n = imgs.len();
    let mut out: Vec<Option<Result<PaginaOcr, String>>> = (0..n).map(|_| None).collect();
    // 1. La sonda, todas juntas a su tamaño (caben en un mosaico: menos de 2000 px, sin reducir).
    let pequenas: Vec<&GrayImage> = imgs.iter().collect();
    let sondas = detectar_juntas(m, &pequenas)?;
    // Las que se leen tal cual (sin escala ni giro) y las que hay que preparar y volver a detectar.
    let mut directas: Vec<(usize, Vec<Detectada>, Renglones)> = Vec::new();
    let mut otras: Vec<(usize, f32, f32, Option<GrayImage>, GrayImage)> = Vec::new();
    for (i, (img, sonda)) in imgs.iter().zip(sondas).enumerate() {
        let (w, h) = img.dimensions();
        if w < 8 || h < 8 {
            out[i] = Some(Ok(PaginaOcr { lineas: Vec::new(), angulo: 0.0, enderezada: None, cuartos: 0 }));
            continue;
        }
        let Some((palabras, renglones)) = sonda else { continue };
        let escala = escala_lectura(&palabras, 1.0);
        let angulo = inclinacion(&renglones);
        let girar_la = angulo.abs() > GIRO_MINIMO && angulo.abs() < 15.0;
        if !girar_la && escala == 1.0 {
            directas.push((i, palabras, renglones));
        } else {
            let enderezada = girar_la.then(|| girar(img, angulo));
            let base = enderezada.as_ref().unwrap_or(img);
            let actual = if escala == 1.0 { base.clone() } else { redimensionar(base, escala) };
            otras.push((i, escala, if girar_la { angulo } else { 0.0 }, enderezada, actual));
        }
    }
    // 2. Las otras, otra vez al detector (juntas), ya enderezadas y a su escala.
    let segundas = detectar_juntas(m, &otras.iter().map(|o| &o.4).collect::<Vec<_>>())?;
    let mut items: Vec<(&GrayImage, &[Detectada], &Renglones)> = directas.iter().map(|(i, p, r)| (&imgs[*i], p.as_slice(), r)).collect();
    // De quién es cada uno: la imagen y, si se preparó, su sitio en `otras`.
    let mut de: Vec<(usize, Option<usize>)> = directas.iter().map(|d| (d.0, None)).collect();
    for (j, (o, d)) in otras.iter().zip(&segundas).enumerate() {
        if let Some((p, r)) = d {
            items.push((&o.4, p.as_slice(), r));
            de.push((o.0, Some(j)));
        }
    }
    // 3. Todas a la vez al reconocimiento.
    let leidas = leer_juntas(m, &items)?;
    for (lineas, (i, j)) in leidas.into_iter().zip(de) {
        let Some(lineas) = lineas else { continue };
        out[i] = Some(Ok(match j {
            None => PaginaOcr { lineas: rematar(lineas, &imgs[i], 1.0, 0.0, idioma, ruido, &[]), angulo: 0.0, enderezada: None, cuartos: 0 },
            Some(j) => {
                let (_, escala, angulo, enderezada, _) = &otras[j];
                let lineas = rematar(lineas, enderezada.as_ref().unwrap_or(&imgs[i]), *escala, *angulo, idioma, ruido, &[]);
                PaginaOcr { lineas, angulo: *angulo, enderezada: enderezada.clone(), cuartos: 0 }
            }
        }));
    }
    // Lo que no cupo en un mosaico, solo.
    Ok(out.into_iter().zip(imgs).map(|(r, img)| r.unwrap_or_else(|| reconocer_pagina_ruido(img, idioma, ruido))).collect())
}

/// Lo que sigue a la lectura de una página (o de un recorte): fuera el ruido, renglones unidos y
/// partidos, de vuelta a los píxeles de `base` (la imagen, enderezada si se giró, a resolución
/// completa; `escala` es a la que se leyó), la tinta medida, las casillas, las letras enormes y
/// las letras que el modelo no tiene. `angulo`: el giro aplicado (0 si no se giró). `canales`: los
/// que hay entre columnas, a la escala de lectura (dos trozos a sus lados no se unen).
fn rematar(mut lineas: Vec<LineaOcr>, base: &GrayImage, escala: f32, angulo: f32, idioma: bool, ruido: f32, canales: &[Canal]) -> Vec<LineaOcr> {
    lineas.retain(|l| {
        let ok = l.confianza >= ruido;
        if !ok {
            depurar(|| format!("ruido ({:.2}) en {:.0},{:.0} {:.0}x{:.0}: «{}»", l.confianza, l.caja.x, l.caja.y, l.caja.ancho, l.caja.alto, l.texto));
        }
        ok
    });
    unir_renglones(&mut lineas, canales);
    partir_renglones(&mut lineas);
    // 3. De vuelta a los píxeles de la imagen (enderezada) a resolución completa.
    let f = 1.0 / escala;
    for l in &mut lineas {
        l.angulo = angulo;
        if escala != 1.0 {
            let k = |c: CajaPx| CajaPx { x: c.x * f, y: c.y * f, ancho: c.ancho * f, alto: c.alto * f };
            l.caja = k(l.caja);
            l.base *= f;
            l.altura_tinta *= f;
            for p in &mut l.palabras {
                p.caja = k(p.caja);
            }
        }
    }
    // La tinta se vuelve a medir a resolución completa (a escala reducida se pierde precisión).
    medir_tintas(base, &mut lineas);
    // Las casillas de los formularios que el modelo lee como letra («E», «O», «D», «口»): «☐».
    for l in &mut lineas {
        let mut cambio = false;
        for p in &mut l.palabras {
            if p.texto.chars().count() <= 2 && es_casilla(base, p.caja, l.base, l.altura_tinta) {
                p.texto = "☐".into();
                cambio = true;
            }
        }
        if cambio {
            l.texto = l.palabras.iter().map(|p| p.texto.as_str()).collect::<Vec<_>>().join(" ");
        }
    }
    // Letras sueltas enormes (texto vertical al margen, sellos, adornos leídos como «e», «a»): no
    // son texto; quedan en la imagen y salen como figura.
    let mut alturas: Vec<f32> = lineas.iter().map(|l| l.altura_tinta).collect();
    alturas.sort_by(f32::total_cmp);
    let mut altos: Vec<f32> = lineas.iter().map(|l| l.caja.alto).collect();
    altos.sort_by(f32::total_cmp);
    if let (Some(&med), Some(&med_alto)) = (alturas.get(alturas.len() / 2), altos.get(altos.len() / 2)) {
        lineas.retain(|l| {
            let letras = l.texto.chars().filter(|c| c.is_alphanumeric()).count();
            let media_palabra = letras as f32 / l.palabras.len().max(1) as f32;
            // Y renglones altísimos de «letras» sueltas: casillas y dibujos leídos como texto.
            !(letras <= 3 && l.altura_tinta > med * 3.0) && !(l.caja.alto > med_alto * 2.5 && media_palabra <= 2.5)
        });
    }
    // 4. Las letras que el modelo no tiene (tildes, eñes, ¿¡, apóstrofos), con toda la página.
    if idioma && !lineas.is_empty() {
        let todo = lineas.iter().map(|l| l.texto.as_str()).collect::<Vec<_>>().join("\n");
        let arreglado = if crate::espanol::parece_espanol(&todo) { crate::espanol::restaurar(&todo) } else { crate::espanol::limpiar(&todo) };
        let nuevos: Vec<&str> = arreglado.split('\n').collect();
        if nuevos.len() == lineas.len() {
            for (l, t) in lineas.iter_mut().zip(nuevos) {
                let ps: Vec<&str> = t.split_whitespace().collect();
                if ps.len() == l.palabras.len() {
                    for (p, n) in l.palabras.iter_mut().zip(&ps) {
                        p.texto = n.to_string();
                    }
                }
                l.texto = t.to_string();
            }
        }
    }
    lineas
}

/// Con `UCX_OCR_DEPURAR` puesta, escribe por stderr los pasos y sus tiempos.
pub(crate) fn depurar(f: impl FnOnce() -> String) {
    static SI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *SI.get_or_init(|| std::env::var_os("UCX_OCR_DEPURAR").is_some()) {
        eprintln!("ocr: {}", f());
    }
}

/// Una palabra detectada y la probabilidad media de sus píxeles de texto.
struct Detectada {
    rect: RotatedRect,
    prob: f32,
}

type Renglones = Vec<Vec<RotatedRect>>;

fn entrada(m: &OcrEngine, img: &GrayImage) -> Result<ocrs::OcrInput, String> {
    let src = ImageSource::from_bytes(img.as_raw(), img.dimensions()).map_err(|e| format!("OCR: {e}"))?;
    m.prepare_input(src).map_err(|e| format!("OCR: {e}"))
}

/// Lo mismo que `OcrEngine::detect_words` (mismo umbral, ampliación y área mínima), guardando la
/// probabilidad de cada palabra; y los renglones.
fn detectar(m: &OcrEngine, img: &GrayImage) -> Result<(Vec<Detectada>, Renglones), String> {
    let (palabras, ent) = detectar_con(m, img)?;
    let rects: Vec<RotatedRect> = palabras.iter().map(|p| p.rect).collect();
    let renglones = m.find_text_lines(&ent, &rects);
    Ok((palabras, renglones))
}

/// Las palabras detectadas en `img` y la entrada preparada del motor.
fn detectar_con(m: &OcrEngine, img: &GrayImage) -> Result<(Vec<Detectada>, ocrs::OcrInput), String> {
    let t = std::time::Instant::now();
    let ent = entrada(m, img)?;
    let mapa: NdTensor<f32, 2> = m.detect_text_pixels(&ent).map_err(|e| format!("OCR (detección): {e}"))?;
    depurar(|| format!("detección {}x{}: {:?}", img.width(), img.height(), t.elapsed()));
    let umbral = m.detection_threshold();
    let mascara = mapa.map(|p| *p > umbral);
    let [alto, ancho] = mapa.shape();
    let mut palabras = Vec::new();
    for poli in find_contours(mascara.view(), RetrievalMode::External).iter() {
        let puntos: Vec<_> = poli.iter().map(|p| p.to_f32()).collect();
        if puntos.len() < 3 {
            continue;
        }
        let Some(mut r) = min_area_rect(&simplify_polygon(&puntos, 2.0)) else { continue };
        // Probabilidad media de los píxeles de texto dentro de la caja.
        let b = r.bounding_rect();
        let (x0, y0) = (b.left().max(0.0) as usize, b.top().max(0.0) as usize);
        let (x1, y1) = ((b.right().ceil() as usize).min(ancho), (b.bottom().ceil() as usize).min(alto));
        let (mut s, mut n) = (0.0f32, 0u32);
        for y in y0..y1 {
            for x in x0..x1 {
                let p = mapa[[y, x]];
                if p > umbral {
                    s += p;
                    n += 1;
                }
            }
        }
        r.resize(r.width() + 2.0 * AMPLIACION, r.height() + 2.0 * AMPLIACION);
        if r.area() >= AREA_MINIMA {
            palabras.push(Detectada { rect: r, prob: if n > 0 { s / n as f32 } else { 0.0 } });
        }
    }
    Ok((palabras, ent))
}

/// Las palabras detectadas en `img`, sin agrupar en renglones.
fn detectar_sin_renglones(m: &OcrEngine, img: &GrayImage) -> Result<Vec<Detectada>, String> {
    Ok(detectar_con(m, img)?.0)
}

/// Los renglones de unas palabras (el agrupamiento de `ocrs` solo mira las cajas).
fn ocrs_renglones(m: &OcrEngine, rects: &[RotatedRect]) -> Renglones {
    static VACIA: std::sync::OnceLock<Option<ocrs::OcrInput>> = std::sync::OnceLock::new();
    match VACIA.get_or_init(|| entrada(m, &GrayImage::new(8, 8)).ok()) {
        Some(ent) => m.find_text_lines(ent, rects),
        None => Vec::new(),
    }
}

/// La pendiente mediana de los renglones (por los centros de sus palabras), en grados.
fn inclinacion(renglones: &Renglones) -> f32 {
    let mut angulos: Vec<(f32, f32)> = Vec::new();
    for r in renglones.iter().filter(|r| r.len() >= 3) {
        let c: Vec<(f32, f32)> = r.iter().map(|w| (w.center().x, w.center().y)).collect();
        let n = c.len() as f32;
        let mx = c.iter().map(|p| p.0).sum::<f32>() / n;
        let my = c.iter().map(|p| p.1).sum::<f32>() / n;
        let sxx: f32 = c.iter().map(|p| (p.0 - mx).powi(2)).sum();
        let sxy: f32 = c.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
        if sxx > 1.0 {
            angulos.push(((sxy / sxx).atan().to_degrees(), sxx.sqrt()));
        }
    }
    if angulos.len() < 2 {
        return 0.0;
    }
    angulos.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Mediana pesada por la longitud del renglón.
    let total: f32 = angulos.iter().map(|a| a.1).sum();
    let mut acum = 0.0;
    for a in &angulos {
        acum += a.1;
        if acum >= total / 2.0 {
            return a.0;
        }
    }
    0.0
}

/// La imagen girada `-grados` alrededor de su centro (bilineal, fondo blanco): endereza unos
/// renglones que bajaban `grados` hacia la derecha.
pub fn girar(img: &GrayImage, grados: f32) -> GrayImage {
    let (w, h) = img.dimensions();
    let (s, c) = grados.to_radians().sin_cos();
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let src = img.as_raw();
    let mut out = vec![255u8; src.len()];
    for y in 0..h {
        let dy = y as f32 - cy;
        let fila = &mut out[(y * w) as usize..((y + 1) * w) as usize];
        for (x, o) in fila.iter_mut().enumerate() {
            let dx = x as f32 - cx;
            let sx = c * dx - s * dy + cx;
            let sy = s * dx + c * dy + cy;
            if sx < 0.0 || sy < 0.0 || sx >= (w - 1) as f32 || sy >= (h - 1) as f32 {
                continue;
            }
            let (x0, y0) = (sx as u32, sy as u32);
            let (fx, fy) = (sx - x0 as f32, sy - y0 as f32);
            let p = |xx: u32, yy: u32| src[(yy * w + xx) as usize] as f32;
            let a = p(x0, y0) * (1.0 - fx) + p(x0 + 1, y0) * fx;
            let b = p(x0, y0 + 1) * (1.0 - fx) + p(x0 + 1, y0 + 1) * fx;
            *o = (a * (1.0 - fy) + b * fy).round() as u8;
        }
    }
    GrayImage::from_raw(w, h, out).expect("mismo tamaño")
}

/// Lo que se estrecha la imagen para leerla. El modelo recibe cada renglón a 64 px de alto y tarda en
/// proporción a su ancho; con letra impresa le sobra la mitad de la resolución horizontal (medido:
/// de 1 a 0,6 veces el ancho, la misma tasa de error).
const ESTRECHAR: f32 = 0.65;

/// Lee los renglones (sus palabras, en el marco de `img`): el texto de cada uno, con las cajas de sus
/// caracteres.
///
/// `ocrs` recorta de la imagen solo las cajas ceñidas de las palabras: una sin astas al lado de otra
/// que las tiene pierde el rabo de la «y» o el punto de la «i», que caen justo fuera. Aquí cada
/// palabra se lee con el alto de sus vecinas de renglón.
fn reconocer_renglones(m: &OcrEngine, img: &GrayImage, renglones: &Renglones) -> Result<Vec<Option<ocrs::TextLine>>, String> {
    use rten_imageproc::{Point, Rect, Vec2};
    if renglones.is_empty() {
        return Ok(Vec::new());
    }
    let (w, h) = img.dimensions();
    let nw = ((w as f32 * ESTRECHAR).round() as u32).max(8);
    let f = nw as f32 / w as f32;
    let estrecha = image::imageops::resize(img, nw, h, image::imageops::FilterType::Triangle);
    let ent = entrada(m, &estrecha)?;
    let cajas: Renglones = renglones
        .iter()
        .map(|r| {
            let bordes = alto_comun(&r.iter().map(|p| (p.bounding_rect().top(), p.bounding_rect().bottom())).collect::<Vec<_>>());
            r.iter()
                .zip(bordes)
                .map(|(p, (y0, y1))| {
                    let b = p.bounding_rect();
                    // (Con un píxel de holgura a los lados y algo más por abajo: `ocrs` redondea el recorte hacia
                    // dentro, y ahí están los rabos de «g», «p», «y» y las comas.)
                    let (x0, x1, y1) = (b.left() * f - 1.0, b.right() * f + 1.0, y1 + 1.5);
                    RotatedRect::new(Point::from_yx((y0 + y1) / 2.0, (x0 + x1) / 2.0), Vec2::from_yx(-1.0, 0.0), x1 - x0, y1 - y0)
                })
                .collect()
        })
        .collect();
    let textos = m.recognize_text(&ent, &cajas).map_err(|e| format!("OCR (reconocimiento): {e}"))?;
    let ancho = |v: i32| (v as f32 / f).round() as i32;
    let ensanchar = |c: &ocrs::TextChar| ocrs::TextChar { char: c.char, rect: Rect::from_tlbr(c.rect.top(), ancho(c.rect.left()), c.rect.bottom(), ancho(c.rect.right())) };
    Ok(textos.into_iter().map(|t| t.map(|t| ocrs::TextLine::new(t.chars().iter().map(ensanchar).collect()))).collect())
}

/// Los bordes de arriba y de abajo con los que se lee cada palabra de un renglón: los de la más alta
/// de sus tres vecinas a cada lado, sin pasarse de un tercio del alto típico (una caja que se juntó
/// con el renglón de encima no arrastra a las demás).
fn alto_comun(palabras: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mediana = |mut v: Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    };
    (0..palabras.len())
        .map(|i| {
            let v = &palabras[i.saturating_sub(3)..(i + 4).min(palabras.len())];
            let (m0, m1) = (mediana(v.iter().map(|p| p.0).collect()), mediana(v.iter().map(|p| p.1).collect()));
            let holgura = (m1 - m0).max(0.0) / 3.0;
            let y0 = v.iter().map(|p| p.0).filter(|y| *y >= m0 - holgura).fold(palabras[i].0, f32::min);
            let y1 = v.iter().map(|p| p.1).filter(|y| *y <= m1 + holgura).fold(palabras[i].1, f32::max);
            (y0, y1)
        })
        .collect()
}

/// Reconoce los renglones y mide su tinta. Si `angulo` ≠ 0, `img` es la imagen ya enderezada y
/// las cajas se devuelven con su centro llevado a la imagen original (girando alrededor de `centro`).
fn leer(m: &OcrEngine, img: &GrayImage, palabras: &[Detectada], renglones: &Renglones, angulo: f32, centro: (f32, f32)) -> Result<Vec<LineaOcr>, String> {
    let t = std::time::Instant::now();
    let textos = reconocer_renglones(m, img, renglones)?;
    depurar(|| format!("reconocimiento de {} renglones: {:?}", renglones.len(), t.elapsed()));
    Ok(armar(img, palabras, renglones, textos, angulo, centro))
}

/// Los renglones leídos (`textos`, uno por renglón de `renglones`) con sus palabras, cajas,
/// confianzas y tinta medida en `img`. Ver [`leer`].
fn armar(img: &GrayImage, palabras: &[Detectada], renglones: &Renglones, textos: Vec<Option<ocrs::TextLine>>, angulo: f32, centro: (f32, f32)) -> Vec<LineaOcr> {
    let (s, c) = angulo.to_radians().sin_cos();
    // Lleva una caja del marco enderezado al original (solo se mueve su centro).
    let al_original = |k: CajaPx| -> (f32, f32) {
        if angulo == 0.0 {
            return (0.0, 0.0);
        }
        let (mx, my) = (k.x + k.ancho / 2.0 - centro.0, k.y + k.alto / 2.0 - centro.1);
        (c * mx - s * my + centro.0 - (k.x + k.ancho / 2.0), s * mx + c * my + centro.1 - (k.y + k.alto / 2.0))
    };
    let mut out = Vec::new();
    for (rects, linea) in renglones.iter().zip(textos) {
        let Some(linea) = linea else { continue };
        let texto = linea.to_string();
        let texto = texto.trim();
        if texto.chars().count() < 2 && !texto.chars().any(|ch| ch.is_alphanumeric()) {
            continue;
        }
        // La caja: la de las palabras detectadas (más fiable en vertical que la de los caracteres).
        let mut k = union(rects.iter().map(|r| r.bounding_rect()));
        let kc = linea.bounding_rect();
        k.x = k.x.max(kc.left() as f32 - 2.0).min(k.x + k.ancho);
        k.ancho = (kc.right() as f32 + 2.0).min(k.derecha()) - k.x;
        let segmentos = palabras_del_renglon(linea.chars(), rects, k.alto);
        // A lo ancho, la caja va de la primera palabra a la última.
        if let (Some(p), Some(u)) = (segmentos.first(), segmentos.last()) {
            k.x = p.1;
            k.ancho = (u.2 - p.1).max(1.0);
        }
        let (base, tinta) = medir_tinta(img, k);
        let mut pal = Vec::new();
        for (t, x0, x1) in segmentos {
            let kw = CajaPx { x: x0, y: k.y, ancho: (x1 - x0).max(1.0), alto: k.alto };
            let prob = probabilidad(palabras, kw);
            let conf = (prob * verosimilitud(&t)).clamp(0.0, 1.0);
            pal.push(PalabraOcr { texto: t, caja: kw, confianza: conf });
        }
        if pal.is_empty() {
            continue;
        }
        let letras: usize = pal.iter().map(|p| p.texto.chars().count()).sum::<usize>().max(1);
        let confianza = pal.iter().map(|p| p.confianza * p.texto.chars().count() as f32).sum::<f32>() / letras as f32;
        let (dx, dy) = al_original(k);
        let mover = |b: CajaPx| CajaPx { x: b.x + dx, y: b.y + dy, ..b };
        let texto = pal.iter().map(|p| p.texto.as_str()).collect::<Vec<_>>().join(" ");
        out.push(LineaOcr {
            texto,
            caja: mover(k),
            base: base + dy,
            altura_tinta: tinta,
            palabras: pal.into_iter().map(|p| PalabraOcr { caja: mover(p.caja), ..p }).collect(),
            confianza,
            angulo,
        });
    }
    out
}

/// Las palabras de un renglón reconocido, con su extensión en x: `(texto, x0, x1)`.
///
/// `ocrs` da a cada carácter la caja que va desde donde lo emitió el modelo hasta donde emitió el
/// siguiente, así que la última letra de una palabra seguida de un hueco grande (las celdas de una
/// fila de tabla) se estira hasta la palabra siguiente; y si el modelo no puso espacio en el hueco,
/// las dos palabras salen pegadas («20456789123Moneda:»). Con las palabras que vio el detector
/// (`rects`, separadas por tinta) se arreglan las dos cosas: una palabra cuyos caracteres caen en
/// dos palabras detectadas separadas por un hueco claro se parte ahí, y cada palabra se recorta a
/// las palabras detectadas que ocupa.
fn palabras_del_renglon(chars: &[ocrs::TextChar], rects: &[RotatedRect], alto: f32) -> Vec<(String, f32, f32)> {
    // Las palabras detectadas, de izquierda a derecha (sin los 3 px que se les añadieron por lado).
    let mut det: Vec<(f32, f32)> = rects
        .iter()
        .map(|r| {
            let b = r.bounding_rect();
            (b.left() + 2.0, (b.right() - 2.0).max(b.left() + 2.0))
        })
        .collect();
    det.sort_by(|a, b| a.0.total_cmp(&b.0));
    // La palabra detectada de un carácter: la que más se solapa con el principio de su caja (donde
    // lo emitió el modelo y un poco más), o la más cercana.
    let cual = |l: f32, r: f32| -> Option<usize> {
        if det.is_empty() {
            return None;
        }
        let (a, b) = (l, l + (r - l).clamp(1.0, alto * 0.4));
        let solape = det.iter().enumerate().map(|(i, d)| (i, b.min(d.1) - a.max(d.0))).max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((i, s)) = solape
            && s > 0.0
        {
            return Some(i);
        }
        let x = l + 1.0;
        det.iter()
            .enumerate()
            .map(|(i, d)| (i, if x < d.0 { d.0 - x } else if x > d.1 { x - d.1 } else { 0.0 }))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    };
    // Hueco mínimo entre dos palabras detectadas para partir lo que el modelo leyó junto.
    let hueco_min = (alto * 0.35).max(3.0);
    let mut out: Vec<(String, f32, f32)> = Vec::new();
    let mut actual: Vec<(char, f32, f32, Option<usize>)> = Vec::new();
    let cerrar = |actual: &mut Vec<(char, f32, f32, Option<usize>)>, out: &mut Vec<(String, f32, f32)>| {
        if actual.is_empty() {
            return;
        }
        let t: String = actual.iter().map(|c| c.0).collect();
        let mut x0 = actual[0].1;
        let mut x1 = actual.last().map_or(x0, |c| c.2);
        if let Some(i) = actual[0].3 {
            x0 = x0.max(det[i].0 - 2.0).min(x1 - 1.0);
        }
        if let Some(j) = actual.last().and_then(|c| c.3) {
            // La caja no pasa del final de la palabra detectada en la que acaba (ni se queda antes
            // de la última letra, si el detector no la vio entera).
            let ultima = actual.last().map_or(x0, |c| c.1);
            let tope = if ultima > det[j].1 - 2.0 { ultima + alto * 0.6 } else { det[j].1 + 2.0 };
            x1 = x1.min(tope).max(x0 + 1.0);
        }
        out.push((t, x0, x1));
        actual.clear();
    };
    for c in chars {
        let (l, r) = (c.rect.left() as f32, c.rect.right() as f32);
        if c.char == ' ' {
            cerrar(&mut actual, &mut out);
            continue;
        }
        // Dónde emitió el modelo el carácter: el principio de su caja.
        let i = cual(l, r);
        if let (Some(prev), Some(i)) = (actual.last().and_then(|p| p.3), i)
            && i > prev
            && det[i].0 - det[prev].1 >= hueco_min
        {
            cerrar(&mut actual, &mut out);
        }
        actual.push((c.char, l, r, i));
    }
    cerrar(&mut actual, &mut out);
    // Un espacio que el modelo puso dentro de una cifra, sin hueco claro: «4.395 .60», «190. 92».
    let cifra = |t: &str| !t.is_empty() && t.chars().all(|ch| ch.is_ascii_digit() || ch == '.' || ch == ',') && t.chars().any(|ch| ch.is_ascii_digit());
    let mut k = 1;
    while k < out.len() {
        let (a, b) = (&out[k - 1], &out[k]);
        let hueco = b.1 - a.2;
        let decimales = |t: &str| {
            let mut cs = t.chars();
            matches!(cs.next(), Some('.' | ',')) && (1..=3).contains(&cs.clone().count()) && cs.all(|ch| ch.is_ascii_digit())
        };
        let pegar = cifra(&a.0)
            && cifra(&b.0)
            && ((decimales(&b.0) && hueco < alto * 0.5)
                || (a.0.ends_with(['.', ',']) && a.0.chars().filter(|ch| ch.is_ascii_digit()).count() >= 3 && b.0.len() == 2 && b.0.chars().all(|ch| ch.is_ascii_digit()) && hueco < alto * 0.4));
        if pegar {
            let b = out.remove(k);
            let a = &mut out[k - 1];
            a.0.push_str(&b.0);
            a.2 = b.2;
        } else {
            k += 1;
        }
    }
    // Dos signos seguidos en una cifra («2,.545.74»): el modelo leyó dos veces el mismo; queda uno.
    for p in &mut out {
        if cifra(&p.0) && p.0.contains([',', '.']) {
            let mut t = String::with_capacity(p.0.len());
            for ch in p.0.chars() {
                if matches!(ch, '.' | ',') && t.ends_with(['.', ',']) {
                    continue;
                }
                t.push(ch);
            }
            p.0 = t;
        }
    }
    out
}

/// Junta los trozos de un mismo renglón que `ocrs` dio por separado (pasa con ruido o con la
/// página algo torcida: «El niño señaló» + «señaló que la canción…», o una palabra que no se
/// detectó en medio): misma altura, y se solapan o los separa menos de 1,6 veces su alto. Las
/// palabras repetidas (solapadas más de la mitad) se quedan una vez, la de más confianza.
fn unir_renglones(lineas: &mut Vec<LineaOcr>, canales: &[Canal]) {
    let mut i = 0;
    while i < lineas.len() {
        let mut j = i + 1;
        let mut unido = false;
        while j < lineas.len() {
            let (a, b) = (&lineas[i].caja, &lineas[j].caja);
            let alto = a.alto.min(b.alto);
            let solape_v = a.abajo().min(b.abajo()) - a.y.max(b.y);
            let hueco = a.x.max(b.x) - a.derecha().min(b.derecha());
            let parecidos = a.alto.max(b.alto) <= alto * 1.6;
            let en_columnas = canales.iter().any(|c| {
                let (y, x) = (a.y + a.alto / 2.0, (c.x0 + c.x1) / 2.0);
                c.y0 < y && y < c.y1 && a.derecha().min(b.derecha()) <= c.x1 + alto * 0.3 && a.x.max(b.x) >= c.x0 - alto * 0.3 && a.x.min(b.x) < x && a.derecha().max(b.derecha()) > x
            });
            if !en_columnas && parecidos && solape_v >= alto * 0.6 && hueco < alto * 1.6 && (lineas[i].base - lineas[j].base).abs() < alto * 0.4 {
                let b = lineas.remove(j);
                let a = &mut lineas[i];
                for p in b.palabras {
                    let repetida = a.palabras.iter_mut().find(|q| {
                        let s = q.caja.derecha().min(p.caja.derecha()) - q.caja.x.max(p.caja.x);
                        s > 0.5 * q.caja.ancho.min(p.caja.ancho)
                    });
                    match repetida {
                        Some(q) if q.confianza >= p.confianza => {}
                        Some(q) => *q = p,
                        None => a.palabras.push(p),
                    }
                }
                a.palabras.sort_by(|p, q| p.caja.x.total_cmp(&q.caja.x));
                a.texto = a.palabras.iter().map(|p| p.texto.as_str()).collect::<Vec<_>>().join(" ");
                let x1 = a.caja.derecha().max(b.caja.derecha());
                let y1 = a.caja.abajo().max(b.caja.abajo());
                a.caja.x = a.caja.x.min(b.caja.x);
                a.caja.y = a.caja.y.min(b.caja.y);
                a.caja.ancho = x1 - a.caja.x;
                a.caja.alto = y1 - a.caja.y;
                let n = a.palabras.iter().map(|p| p.texto.chars().count()).sum::<usize>().max(1) as f32;
                a.confianza = a.palabras.iter().map(|p| p.confianza * p.texto.chars().count() as f32).sum::<f32>() / n;
                unido = true;
            } else {
                j += 1;
            }
        }
        if !unido {
            i += 1;
        }
    }
}

/// `true` si en la caja de la palabra hay un cuadrado hueco (una casilla): tinta en los cuatro
/// lados (filas y columnas casi llenas) y nada dentro.
pub fn es_casilla(img: &GrayImage, k: CajaPx, base: f32, alto: f32) -> bool {
    let (w, h) = img.dimensions();
    let x0 = (k.x - 2.0).max(0.0) as u32;
    let x1 = ((k.derecha() + 2.0) as u32).min(w);
    let y0 = (base - alto * 1.5).max(0.0) as u32;
    let y1 = ((base + alto * 0.4) as u32).min(h);
    if x1 <= x0 + 4 || y1 <= y0 + 4 || alto < 6.0 {
        return false;
    }
    let (mut min, mut max) = (255u8, 0u8);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = img.get_pixel(x, y).0[0];
            min = min.min(p);
            max = max.max(p);
        }
    }
    if max < min + 60 {
        return false;
    }
    let u = (min as u16 + max as u16) / 2;
    let tinta = |x: u32, y: u32| (img.get_pixel(x, y).0[0] as u16) < u;
    // Caja de la tinta.
    let (mut bx0, mut by0, mut bx1, mut by1) = (u32::MAX, u32::MAX, 0, 0);
    for y in y0..y1 {
        for x in x0..x1 {
            if tinta(x, y) {
                bx0 = bx0.min(x);
                bx1 = bx1.max(x);
                by0 = by0.min(y);
                by1 = by1.max(y);
            }
        }
    }
    if bx0 > bx1 {
        return false;
    }
    let (bw, bh) = ((bx1 - bx0 + 1) as f32, (by1 - by0 + 1) as f32);
    if !(alto * 0.6..=alto * 1.7).contains(&bw) || !(alto * 0.6..=alto * 1.7).contains(&bh) || !(0.75..=1.33).contains(&(bw / bh)) {
        return false;
    }
    let fila = |y: u32| (bx0..=bx1).filter(|&x| tinta(x, y)).count() as f32 / bw;
    let col = |x: u32| (by0..=by1).filter(|&y| tinta(x, y)).count() as f32 / bh;
    let g = ((bw.min(bh) * 0.2) as u32).max(1);
    let lado = |v: &mut dyn Iterator<Item = f32>| v.fold(0.0f32, f32::max) >= 0.8;
    let arriba = lado(&mut (by0..by0 + g).map(fila));
    let abajo = lado(&mut (by1 + 1 - g..=by1).map(fila));
    let izq = lado(&mut (bx0..bx0 + g).map(col));
    let der = lado(&mut (bx1 + 1 - g..=bx1).map(col));
    // Por dentro (el 60 % central), casi nada.
    let (ix0, ix1, iy0, iy1) = (bx0 + (bw * 0.2) as u32, bx1 - (bw * 0.2) as u32, by0 + (bh * 0.2) as u32, by1 - (bh * 0.2) as u32);
    let dentro = (iy0..=iy1).flat_map(|y| (ix0..=ix1).map(move |x| (x, y))).filter(|&(x, y)| tinta(x, y)).count() as f32;
    let area = ((ix1 - ix0 + 1) * (iy1 - iy0 + 1)) as f32;
    arriba && abajo && izq && der && dentro / area < 0.06
}

/// Parte los renglones por los huecos muy grandes entre palabras (más de 2,5 veces la altura de la
/// tinta: el espacio más ancho de un renglón justificado no llega a 1,5): `ocrs` junta a veces en un renglón las celdas de una fila de tabla o los bloques de una
/// cabecera a varias columnas, y así cada trozo queda en su sitio (y el detector de tablas ve las
/// celdas por separado).
fn partir_renglones(lineas: &mut Vec<LineaOcr>) {
    partir_renglones_por(lineas, |l, k| l.palabras[k].caja.x - l.palabras[k - 1].caja.derecha() > l.altura_tinta.max(l.caja.alto * 0.5) * 2.5);
}

/// Parte cada renglón antes de la palabra `k` cuando `cortar(renglón, k)`.
pub fn partir_renglones_por(lineas: &mut Vec<LineaOcr>, cortar: impl Fn(&LineaOcr, usize) -> bool) {
    let mut out = Vec::with_capacity(lineas.len());
    for l in lineas.drain(..) {
        let cortes: Vec<usize> = (1..l.palabras.len()).filter(|&k| cortar(&l, k)).collect();
        if cortes.is_empty() {
            out.push(l);
            continue;
        }
        let mut ini = 0;
        for fin in cortes.into_iter().chain(std::iter::once(l.palabras.len())) {
            let pal: Vec<PalabraOcr> = l.palabras[ini..fin].to_vec();
            ini = fin;
            let x0 = pal[0].caja.x;
            let x1 = pal.last().map_or(x0, |p| p.caja.derecha());
            let n = pal.iter().map(|p| p.texto.chars().count()).sum::<usize>().max(1) as f32;
            out.push(LineaOcr {
                texto: pal.iter().map(|p| p.texto.as_str()).collect::<Vec<_>>().join(" "),
                caja: CajaPx { x: x0, ancho: x1 - x0, ..l.caja },
                confianza: pal.iter().map(|p| p.confianza * p.texto.chars().count() as f32).sum::<f32>() / n,
                palabras: pal,
                ..l.clone()
            });
        }
    }
    *lineas = out;
}

fn union(rs: impl Iterator<Item = rten_imageproc::Rect<f32>>) -> CajaPx {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for r in rs {
        x0 = x0.min(r.left());
        y0 = y0.min(r.top());
        x1 = x1.max(r.right());
        y1 = y1.max(r.bottom());
    }
    if x0 > x1 {
        return CajaPx::default();
    }
    CajaPx { x: x0.max(0.0), y: y0.max(0.0), ancho: x1 - x0.max(0.0), alto: y1 - y0.max(0.0) }
}

/// La probabilidad media de las palabras detectadas que se solapan con la caja.
fn probabilidad(palabras: &[Detectada], k: CajaPx) -> f32 {
    let (mut s, mut n) = (0.0, 0.0);
    for p in palabras {
        let b = p.rect.bounding_rect();
        let ix = (b.right().min(k.derecha()) - b.left().max(k.x)).max(0.0);
        let iy = (b.bottom().min(k.abajo()) - b.top().max(k.y)).max(0.0);
        let a = ix * iy;
        if a > 0.0 {
            s += p.prob * a;
            n += a;
        }
    }
    if n > 0.0 { s / n } else { 0.5 }
}

/// 0..1: lo verosímil que es una palabra impresa (letras, cifras y la puntuación corriente valen;
/// símbolos raros, mezclas de mayúsculas y minúsculas y palabras sin vocales restan).
fn verosimilitud(t: &str) -> f32 {
    let n = t.chars().count().max(1) as f32;
    let raros = t.chars().filter(|c| matches!(c, '^' | '_' | '`' | '{' | '}' | '|' | '~' | '\\' | '<' | '>' | '[' | ']' | '#' | '*' | '=' | '+')).count() as f32;
    let letras: Vec<char> = t.chars().filter(|c| c.is_alphabetic()).collect();
    let mut v = 1.0 - (raros / n).min(1.0) * 0.8;
    if letras.len() >= 4 {
        let vocales = letras.iter().filter(|c| "aeiouyáéíóúAEIOUYÁÉÍÓÚ".contains(**c)).count();
        if vocales == 0 {
            v *= 0.6;
        }
        let cambios = letras.windows(2).filter(|p| p[0].is_lowercase() && p[1].is_uppercase()).count();
        if cambios > 0 {
            v *= 0.75;
        }
    }
    v
}

/// Mide la línea base y la altura de la tinta de cada renglón en `img` (que debe estar en el
/// marco de sus cajas). Vuelve a llamarse cuando un renglón se parte, porque la caja entera
/// puede abarcar rayas o recuadros que no son letras.
pub(crate) fn medir_tintas(img: &GrayImage, lineas: &mut [LineaOcr]) {
    for l in lineas.iter_mut() {
        let (b, t) = medir_tinta(img, l.caja);
        if t >= 3.0 {
            l.base = b;
            l.altura_tinta = t;
        }
    }
    // La tinta de un renglón no sube más allá de la línea base del de encima (con interlineado
    // apretado las cajas se solapan y se contarían sus letras).
    let bases: Vec<(f32, f32, f32)> = lineas.iter().map(|l| (l.base, l.caja.x, l.caja.derecha())).collect();
    for l in lineas.iter_mut() {
        let encima = bases
            .iter()
            .filter(|(b, x0, x1)| *b < l.base - 2.0 && *x0 < l.caja.derecha() && *x1 > l.caja.x)
            .map(|(b, _, _)| *b)
            .fold(f32::MIN, f32::max);
        if encima > f32::MIN && l.base - l.altura_tinta < encima + 1.0 {
            l.altura_tinta = (l.base - encima - 1.0).max(3.0);
        }
    }
}


/// La línea base (y de la última fila densa de tinta) y la altura de la tinta sobre ella, de un
/// renglón; a partir del perfil horizontal de píxeles oscuros de su caja.
fn medir_tinta(img: &GrayImage, k: CajaPx) -> (f32, f32) {
    let (w, h) = img.dimensions();
    let x0 = k.x.max(0.0) as u32;
    let x1 = (k.derecha().ceil() as u32).min(w);
    let y0 = k.y.max(0.0) as u32;
    let y1 = (k.abajo().ceil() as u32).min(h);
    let por_defecto = (k.y + k.alto * 0.78, k.alto * 0.62);
    if x1 <= x0 + 2 || y1 <= y0 + 4 {
        return por_defecto;
    }
    // Umbral: a medio camino entre el papel y la tinta de la caja.
    let (mut min, mut max) = (255u8, 0u8);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = img.get_pixel(x, y).0[0];
            min = min.min(p);
            max = max.max(p);
        }
    }
    if max < min + 40 {
        return por_defecto;
    }
    let umbral = (min as u16 + max as u16) / 2;
    // La tinta es lo minoritario de la caja: texto claro sobre una banda oscura se mide igual.
    let oscuros = (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).filter(|&(x, y)| (img.get_pixel(x, y).0[0] as u16) < umbral).count();
    let claro = oscuros * 2 > ((x1 - x0) * (y1 - y0)) as usize;
    let es_tinta = |p: u8| if claro { p as u16 >= umbral } else { (p as u16) < umbral };
    let perfil: Vec<u32> = (y0..y1).map(|y| (x0..x1).filter(|&x| es_tinta(img.get_pixel(x, y).0[0])).count() as u32).collect();
    let pico = *perfil.iter().max().unwrap_or(&0);
    if pico == 0 {
        return por_defecto;
    }
    // En un titular en negrita con remates las filas de la base tienen mucha más tinta que las demás y
    // la franja densa se queda en ellas: si sale demasiado baja para la caja, con un umbral menor.
    let minimo = k.alto * 0.3;
    [0.35, 0.2, 0.1].iter().map(|f| altura_densa(&perfil, pico, *f, y0)).find(|m| m.is_some_and(|m| m.1 >= minimo)).flatten().or_else(|| altura_densa(&perfil, pico, 0.35, y0)).unwrap_or(por_defecto)
}

/// La línea base y la altura de la tinta por el perfil de un renglón (que empieza en la fila `y0`),
/// tomando por densas las filas con más de `fraccion` del pico. Ver [`medir_tinta`].
fn altura_densa(perfil: &[u32], pico: u32, fraccion: f32, y0: u32) -> Option<(f32, f32)> {
    let denso = (pico as f32 * fraccion) as u32;
    let mut ult = perfil.iter().rposition(|&n| n >= denso)?;
    // Si lo último es una franja fina pegada al borde de la caja y encima hay otra mucho mayor, lo del
    // borde es la cresta del renglón de abajo (titulares apretados): vale la mayor.
    if ult + 1 == perfil.len() {
        let franja = |fin: usize| (fin + 1) - perfil[..fin].iter().rposition(|&n| n < denso).map_or(0, |i| i + 1);
        let fina = franja(ult);
        if let Some(otra) = perfil[..ult + 1 - fina].iter().rposition(|&n| n >= denso)
            && franja(otra) > fina * 2
            && franja(otra) * 4 > perfil.len()
        {
            ult = otra;
        }
    }
    // La franja densa (la de las minúsculas) hacia arriba desde la base; luego las astas y
    // mayúsculas hasta el primer hueco, sin pasar de 0,65 veces esa franja por encima (así no se
    // cuentan los rabos del renglón de arriba cuando el interlineado es apretado).
    let mut xtop = ult;
    while xtop > 0 && perfil[xtop - 1] as f32 >= denso as f32 * 0.6 {
        xtop -= 1;
    }
    let tope = xtop.saturating_sub(((ult + 1 - xtop) as f32 * 0.65).ceil() as usize);
    // (Las astas de una letra con remates son finas y pocas: basta un 1,5 % del pico.)
    let leve_arriba = ((pico as f32 * 0.015) as u32).max(2);
    let mut pri = xtop;
    while pri > tope && perfil[pri - 1] >= leve_arriba {
        pri -= 1;
    }
    let base = (y0 as usize + ult + 1) as f32;
    let alto = base - (y0 as usize + pri) as f32;
    (alto >= 3.0).then_some((base, alto))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Un renglón de palabras de `largo` px con `hueco` entre ellas, desde `x` hasta `x1`.
    fn renglon(x: f32, x1: f32, y: f32) -> Vec<Caja> {
        let (mut v, mut a, mut k) = (Vec::new(), x, 0);
        while a < x1 {
            let b = (a + 40.0 + ((k * 13 + y as i32) % 30) as f32).min(x1);
            v.push(Caja { x0: a, y0: y, x1: b, y1: y + 14.0 });
            a = b + 6.0;
            k += 1;
        }
        v
    }

    #[test]
    fn un_canal_estrecho_separa_las_columnas() {
        // Un titular a todo lo ancho y dos columnas con un canal de 22 px, sin las líneas base a la par.
        let mut r = vec![renglon(50.0, 700.0, 20.0), renglon(50.0, 700.0, 45.0)];
        for k in 0..10 {
            r.push(renglon(50.0, 360.0 - (k % 3) as f32 * 9.0, 80.0 + k as f32 * 20.0));
            r.push(renglon(382.0, 700.0, 77.0 + k as f32 * 20.0));
        }
        let c = canales(&r);
        assert_eq!(c.len(), 1, "{c:?}");
        assert!(c[0].x0 >= 340.0 && c[0].x1 <= 382.5 && c[0].y0 >= 55.0, "{c:?}");
        // Una sola columna: ninguno. Una numeración a la izquierda, tampoco.
        let una: Vec<Vec<Caja>> = (0..12).map(|k| renglon(50.0, 700.0, 20.0 + k as f32 * 20.0)).collect();
        assert!(canales(&una).is_empty());
        let lista: Vec<Vec<Caja>> = (0..12)
            .map(|k| {
                let y = 20.0 + k as f32 * 20.0;
                let mut l = vec![Caja { x0: 50.0, y0: y, x1: 62.0, y1: y + 14.0 }];
                l.extend(renglon(90.0, 700.0, y));
                l
            })
            .collect();
        assert!(canales(&lista).is_empty());
    }

    #[test]
    fn la_cresta_del_renglon_de_abajo_no_es_la_base() {
        // Astas (filas 5–14), franja densa (15–39), hueco y la cresta del renglón siguiente (45–49).
        let mut perfil = vec![0u32; 50];
        perfil[5..15].fill(20);
        perfil[15..40].fill(100);
        perfil[45..50].fill(90);
        assert_eq!(altura_densa(&perfil, 100, 0.35, 0), Some((40.0, 35.0)));
        perfil[45..50].fill(0);
        assert_eq!(altura_densa(&perfil, 100, 0.35, 0), Some((40.0, 35.0)));
    }

    #[test]
    fn una_palabra_lejana_de_otro_renglon_se_suelta() {
        use rten_imageproc::{Point, Vec2};
        let caja = |x0: f32, x1: f32, y: f32| RotatedRect::new(Point::from_yx(y, (x0 + x1) / 2.0), Vec2::from_yx(-1.0, 0.0), x1 - x0, 20.0);
        let r = partir_saltos(vec![vec![caja(0.0, 90.0, 60.0), caja(700.0, 800.0, 48.0), caja(808.0, 900.0, 48.0)], vec![caja(0.0, 90.0, 80.0), caja(300.0, 400.0, 82.0), caja(408.0, 500.0, 75.0)]]);
        assert_eq!(r.iter().map(Vec::len).collect::<Vec<_>>(), [1, 2, 3]);
    }

    #[test]
    fn el_marco_original_deshace_los_cuartos() {
        let linea = || {
            let caja = CajaPx { x: 10.0, y: 20.0, ancho: 30.0, alto: 10.0 };
            LineaOcr { texto: "x".into(), caja, base: 28.0, altura_tinta: 7.0, palabras: vec![PalabraOcr { texto: "x".into(), caja, confianza: 1.0 }], confianza: 1.0, angulo: 0.0 }
        };
        // Una imagen de 100 × 200 (derecha mide 200 × 100 con un cuarto de vuelta).
        for (cuartos, centro) in [(0, (25.0, 25.0)), (1, (25.0, 175.0)), (2, (75.0, 175.0)), (3, (75.0, 25.0))] {
            let l = PaginaOcr { lineas: vec![linea()], angulo: 0.0, enderezada: None, cuartos }.al_marco_original(100, 200);
            assert_eq!((l[0].caja.x + 15.0, l[0].caja.y + 5.0), centro, "{cuartos}");
            assert_eq!(l[0].palabras[0].caja, l[0].caja);
        }
    }

    #[test]
    fn cada_palabra_se_lee_con_el_alto_de_sus_vecinas() {
        // «como» (sin astas) junto a palabras con ellas; una caja pegada al renglón de encima no cuenta.
        let v = alto_comun(&[(10.0, 30.0), (15.0, 26.0), (10.0, 31.0), (-20.0, 30.0), (12.0, 30.0)]);
        assert_eq!(v[1], (10.0, 31.0));
        assert_eq!(v[3], (-20.0, 31.0));
    }
}
