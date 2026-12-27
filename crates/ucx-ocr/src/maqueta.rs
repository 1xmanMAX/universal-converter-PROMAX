//! **Lo que no es texto en un escaneo**: rayas de tablas, viñetas, figuras y fondos; y cómo es la
//! tinta de cada renglón (negrita, color, claro sobre oscuro).
//!
//! El OCR solo devuelve texto. Para que Word reciba una tabla, una lista o el logotipo de la
//! página, se miran en la imagen (ya enderezada) las cosas que el análisis de maquetación sabe
//! convertir cuando vienen de un PDF nacido digital:
//!
//! * **Rayas** horizontales y verticales (bordes de tablas, filetes, subrayados): tiradas largas y
//!   finas de píxeles oscuros, sacadas por proyección sobre la imagen binarizada. Salen como líneas
//!   vectoriales y el detector de tablas arma con ellas la rejilla.
//! * **Viñetas**: una mancha rellena, redonda o cuadrada, a la izquierda del principio de un
//!   renglón. Sale como una figura rellena pequeña, que el análisis convierte en `●` de una lista.
//! * **Figuras** (fotos, logotipos, firmas, bandas de color): las zonas con tinta que no son ni
//!   texto ni rayas. Salen como imágenes recortadas del escaneo, con el texto que tengan encima
//!   borrado (va como texto editable), o como un rectángulo de color si son lisas.
//! * **La tinta de cada renglón**: el grosor del trazo respecto a la altura de las letras (la
//!   negrita lo tiene ~1,4 veces mayor) y el color del texto (blanco sobre una banda oscura).

use image::{GrayImage, RgbImage};

use crate::reconocer::{CajaPx, LineaOcr};

/// Una raya horizontal (`horizontal`) o vertical, en píxeles: de `desde` a `hasta` a lo largo,
/// centrada en `pos` a lo ancho, con su grosor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Raya {
    pub horizontal: bool,
    pub pos: f32,
    pub desde: f32,
    pub hasta: f32,
    pub grosor: f32,
    /// Nivel de gris medio de la raya.
    pub gris: u8,
}

/// Una viñeta: su caja, si es cuadrada (si no, redonda) y su gris.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vineta {
    pub caja: CajaPx,
    pub cuadrada: bool,
    pub gris: u8,
    /// El renglón al que pertenece.
    pub linea: usize,
}

/// Cómo es la tinta de un renglón.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tinta {
    /// Grosor medio del trazo / altura de la tinta.
    pub trazo: f32,
    pub negrita: bool,
    /// Gris de la tinta (0 = negro) y si es más clara que su fondo.
    pub gris: u8,
    pub claro_sobre_oscuro: bool,
}

/// Una zona que no es texto: su caja en píxeles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Figura {
    pub caja: CajaPx,
}

/// Un recuadro (cuatro rayas que cierran un rectángulo sin nada dentro que lo divida): un cuadro
/// de texto o una forma. `radio` > 0 si tiene las esquinas redondeadas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Recuadro {
    pub caja: CajaPx,
    pub radio: f32,
    pub grosor: f32,
    pub gris: u8,
}

#[derive(Debug, Clone, Default)]
pub struct Maqueta {
    pub rayas: Vec<Raya>,
    pub recuadros: Vec<Recuadro>,
    pub vinetas: Vec<Vineta>,
    pub figuras: Vec<Figura>,
    /// Una por renglón, en el orden de los renglones.
    pub tintas: Vec<Tinta>,
}

/// El umbral de Otsu del histograma de la imagen.
pub fn umbral_otsu(img: &GrayImage) -> u8 {
    let mut hist = [0u64; 256];
    for p in img.as_raw() {
        hist[*p as usize] += 1;
    }
    otsu(&hist)
}

fn otsu(hist: &[u64; 256]) -> u8 {
    let total: u64 = hist.iter().sum();
    if total == 0 {
        return 128;
    }
    let suma: f64 = hist.iter().enumerate().map(|(i, &n)| i as f64 * n as f64).sum();
    let (mut sb, mut wb, mut mejor, mut umbral) = (0.0f64, 0u64, 0.0f64, 128u8);
    for (t, &n) in hist.iter().enumerate() {
        wb += n;
        if wb == 0 {
            continue;
        }
        let wf = total - wb;
        if wf == 0 {
            break;
        }
        sb += t as f64 * n as f64;
        let mb = sb / wb as f64;
        let mf = (suma - sb) / wf as f64;
        let v = wb as f64 * wf as f64 * (mb - mf) * (mb - mf);
        if v > mejor {
            mejor = v;
            umbral = t as u8;
        }
    }
    umbral
}

/// La altura típica de la tinta de los renglones (px).
fn altura_tipica(lineas: &[LineaOcr], alto_img: u32) -> f32 {
    let mut a: Vec<f32> = lineas.iter().map(|l| l.altura_tinta).filter(|a| *a > 2.0).collect();
    a.sort_by(f32::total_cmp);
    a.get(a.len() / 2).copied().unwrap_or(alto_img as f32 / 100.0).max(4.0)
}

/// Analiza la imagen (enderezada) de una página con sus renglones ya reconocidos.
pub fn analizar(img: &GrayImage, lineas: &[LineaOcr]) -> Maqueta {
    let umbral = umbral_otsu(img);
    let alto = altura_tipica(lineas, img.height());
    // Las rayas finas de las tablas suelen ser grises (y el JPEG las aclara): umbral a medio camino
    // entre la tinta y el papel.
    let umbral_rayas = ((umbral as u16 + gris_papel(img) as u16) / 2) as u8;
    let mut rayas = rayas(img, lineas, umbral_rayas, alto);
    let recuadros = recuadros(img, &mut rayas, alto, umbral_rayas);
    let tintas = lineas.iter().map(|l| tinta(img, l)).collect::<Vec<_>>();
    let tintas = marcar_negritas(tintas, lineas);
    // Las viñetas pueden ser grises (más claras que el texto): umbral a medio camino del papel.
    let vinetas = vinetas(img, lineas, ((umbral as u16 + gris_papel(img) as u16) / 2) as u8);
    let figuras = figuras(img, lineas, &tintas, &rayas, &recuadros, &vinetas, alto);
    // Los pedazos del borde de una banda oscura no son rayas (una raya de rejilla que la bordea
    // entera, sí).
    rayas.retain(|r| {
        !(r.horizontal
            && figuras.iter().any(|f| {
                ((r.pos - f.caja.y).abs() <= 6.0 || (r.pos - f.caja.abajo()).abs() <= 6.0)
                    && r.desde >= f.caja.x - 4.0
                    && r.hasta <= f.caja.derecha() + 4.0
                    && r.hasta - r.desde < f.caja.ancho * 0.9
            }))
    });
    bordes_de_bandas(&mut rayas, &figuras, alto);
    Maqueta { rayas, recuadros, vinetas, figuras, tintas }
}

/// La cabecera oscura de una tabla con rejilla (una banda, o varias celdas oscuras en fila) sale
/// como figura, y con ella se va la raya de su borde: la fila de debajo quedaría fuera de la
/// rejilla. Si las rayas verticales de la tabla empiezan en lo alto de la banda, sus bordes de
/// arriba y de abajo se añaden como rayas horizontales.
fn bordes_de_bandas(rayas: &mut Vec<Raya>, figuras: &[Figura], alto: f32) {
    let mut usadas = vec![false; figuras.len()];
    let mut nuevas = Vec::new();
    for i in 0..figuras.len() {
        let f = figuras[i].caja;
        if usadas[i] || f.alto > alto * 4.0 {
            continue;
        }
        // Las celdas de la misma banda: mismo alto y misma altura en la página, seguidas.
        let mut banda = vec![i];
        let (mut x0, mut x1) = (f.x, f.derecha());
        loop {
            let otra = (0..figuras.len()).find(|&j| {
                let g = figuras[j].caja;
                !banda.contains(&j) && (g.y - f.y).abs() <= 4.0 && (g.alto - f.alto).abs() <= 6.0 && g.x <= x1 + alto * 1.5 && g.derecha() >= x0 - alto * 1.5
            });
            let Some(j) = otra else { break };
            banda.push(j);
            x0 = x0.min(figuras[j].caja.x);
            x1 = x1.max(figuras[j].caja.derecha());
        }
        let verticales: Vec<&Raya> = rayas.iter().filter(|r| !r.horizontal && (r.desde - f.y).abs() <= 8.0 && r.pos >= x0 - 8.0 && r.pos <= x1 + 8.0 && r.hasta - r.desde > f.alto * 2.0).collect();
        if verticales.len() < 2 {
            continue;
        }
        for &j in &banda {
            usadas[j] = true;
        }
        let grosor = verticales.iter().map(|r| r.grosor).sum::<f32>() / verticales.len() as f32;
        let gris = (verticales.iter().map(|r| r.gris as u32).sum::<u32>() / verticales.len() as u32) as u8;
        let (desde, hasta) = (x0.min(verticales.iter().map(|r| r.pos).fold(f32::MAX, f32::min)), x1.max(verticales.iter().map(|r| r.pos).fold(f32::MIN, f32::max)));
        for pos in [f.y, f.abajo()] {
            let ya = rayas.iter().chain(nuevas.iter()).any(|r: &Raya| r.horizontal && (r.pos - pos).abs() <= 6.0 && r.desde <= desde + alto && r.hasta >= hasta - alto);
            if !ya {
                nuevas.push(Raya { horizontal: true, pos, desde, hasta, grosor, gris });
            }
        }
    }
    rayas.extend(nuevas);
}

// ───────────────────────────── rayas ─────────────────────────────

/// Tiradas oscuras largas de una fila (o columna) dada como iterador de «oscuro»: (inicio, fin).
fn tiradas(oscuros: impl Iterator<Item = bool>, minimo: usize, hueco: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let (mut ini, mut ult): (Option<usize>, usize) = (None, 0);
    let mut n = 0;
    for (i, o) in oscuros.enumerate() {
        n = i + 1;
        if o {
            match ini {
                Some(_) if i - ult <= hueco + 1 => {}
                Some(a) => {
                    if ult + 1 - a >= minimo {
                        out.push((a, ult + 1));
                    }
                    ini = Some(i);
                }
                None => ini = Some(i),
            }
            ult = i;
        }
    }
    let _ = n;
    if let Some(a) = ini
        && ult + 1 - a >= minimo
    {
        out.push((a, ult + 1));
    }
    out
}

struct Tramo {
    a: usize,
    b: usize,
    p0: usize,
    p1: usize,
}

/// Junta las tiradas de filas consecutivas que se solapan en tramos (rayas con grosor).
fn juntar(por_fila: Vec<Vec<(usize, usize)>>) -> Vec<Tramo> {
    let mut hechos = Vec::new();
    let mut vivos: Vec<Tramo> = Vec::new();
    for (p, ts) in por_fila.into_iter().enumerate() {
        let mut nuevos: Vec<Tramo> = Vec::new();
        for (a, b) in ts {
            let k = vivos.iter().position(|t| {
                let s = t.b.min(b) as isize - t.a.max(a) as isize;
                // Solape de al menos la mitad de la más larga: una raya no se junta con el borde de
                // una zona oscura que la toca.
                s > 0 && s as usize * 2 >= (t.b - t.a).max(b - a)
            });
            match k {
                Some(k) => {
                    let mut t = vivos.swap_remove(k);
                    t.a = t.a.min(a);
                    t.b = t.b.max(b);
                    t.p1 = p;
                    nuevos.push(t);
                }
                None => nuevos.push(Tramo { a, b, p0: p, p1: p }),
            }
        }
        hechos.append(&mut vivos);
        vivos = nuevos;
    }
    hechos.append(&mut vivos);
    hechos
}

fn rayas(img: &GrayImage, lineas: &[LineaOcr], umbral: u8, alto: f32) -> Vec<Raya> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let px = img.as_raw();
    let osc = |x: usize, y: usize| px[y * w + x] <= umbral;
    let grosor_max = (alto * 0.35).max(2.5);
    let mut out = Vec::new();
    // Horizontales: cada fila junto con la siguiente (una raya apenas torcida no se corta).
    let min_h = (alto * 3.0).max(w as f32 * 0.03) as usize;
    let filas: Vec<Vec<(usize, usize)>> = (0..h.saturating_sub(1)).map(|y| tiradas((0..w).map(|x| osc(x, y) || osc(x, y + 1)), min_h, 2)).collect();
    for t in juntar(filas) {
        let grosor = (t.p1 - t.p0) as f32; // la OR de dos filas añade una
        // Una horizontal puede ser un filete grueso (el de los títulos de los artículos), con papel
        // a los dos lados; más gruesa es una banda (sale como figura).
        if grosor > (alto * 0.8).max(grosor_max) {
            continue;
        }
        let pos = (t.p0 + t.p1 + 1) as f32 / 2.0;
        // Dentro del cuerpo de las letras de un renglón son letras pegadas, no una raya (ni en su misma
        // línea base: los remates de un titular en negrita se tocan; un subrayado va más abajo).
        let en_letras = lineas.iter().any(|l| {
            let solape = (t.b as f32).min(l.caja.derecha()) - (t.a as f32).max(l.caja.x);
            solape > (t.b - t.a) as f32 * 0.5 && pos > l.base - l.altura_tinta * 0.9 && pos < l.base + (l.altura_tinta * 0.06).max(0.5)
        });
        // Con papel al menos a un lado (el borde de una celda oscura vale; un hueco entre letras
        // claras sobre un fondo oscuro, no).
        let (arriba, abajo) = (t.p0 >= 2 && flanco(t.a, t.b, |i| osc(i, t.p0 - 2)), t.p1 + 3 < h && flanco(t.a, t.b, |i| osc(i, t.p1 + 3)));
        let suelta = if grosor > grosor_max { arriba && abajo } else { arriba || abajo };
        if !en_letras && suelta {
            out.push(Raya { horizontal: true, pos, desde: t.a as f32, hasta: t.b as f32, grosor: grosor.max(1.0), gris: gris_medio(img, t.a, t.b, t.p0, t.p1 + 1, umbral) });
        }
    }
    // Verticales.
    let min_v = (alto * 1.6) as usize;
    let cols: Vec<Vec<(usize, usize)>> = (0..w.saturating_sub(1)).map(|x| tiradas((0..h).map(|y| osc(x, y) || osc(x + 1, y)), min_v, 2)).collect();
    for t in juntar(cols) {
        let grosor = (t.p1 - t.p0) as f32;
        if grosor > grosor_max {
            continue;
        }
        let pos = (t.p0 + t.p1 + 1) as f32 / 2.0;
        // Un asta de una letra grande queda dentro de la altura de su renglón.
        let en_letras = lineas.iter().any(|l| pos >= l.caja.x && pos <= l.caja.derecha() && t.a as f32 >= l.caja.y - 2.0 && t.b as f32 <= l.caja.abajo() + 2.0);
        let suelta = (t.p0 >= 2 && flanco(t.a, t.b, |i| osc(t.p0 - 2, i))) || (t.p1 + 3 < w && flanco(t.a, t.b, |i| osc(t.p1 + 3, i)));
        // Una vertical corta solo vale si toca una horizontal (borde de tabla o de recuadro).
        let toca = |y: f32| out.iter().any(|r: &Raya| r.horizontal && (r.pos - y).abs() <= r.grosor / 2.0 + 4.0 && pos >= r.desde - 4.0 && pos <= r.hasta + 4.0);
        let cruza = out.iter().any(|r: &Raya| r.horizontal && r.pos > t.a as f32 && r.pos < t.b as f32 && pos >= r.desde - 4.0 && pos <= r.hasta + 4.0);
        let larga = (t.b - t.a) as f32 >= alto * 4.0;
        if std::env::var_os("UCX_OCR_DEPURAR").is_some() {
            eprintln!("ocr: vertical x {pos:.0} y {}..{} grosor {grosor} letras {en_letras} suelta {suelta} larga {larga} cruza {cruza}", t.a, t.b);
        }
        if !en_letras && suelta && (larga || cruza || toca(t.a as f32) || toca(t.b as f32)) {
            out.push(Raya { horizontal: false, pos, desde: t.a as f32, hasta: t.b as f32, grosor: grosor.max(1.0), gris: gris_medio_v(img, t.a, t.b, t.p0, t.p1 + 1, umbral) });
        }
    }
    sin_duplicadas(out)
}

/// Quita los pedazos de una misma raya: al enderezar la página el suavizado deja filas claras
/// a los lados del trazo, que salen como rayas paralelas más cortas pegadas a la buena.
fn sin_duplicadas(rayas: Vec<Raya>) -> Vec<Raya> {
    let sobra = |r: &Raya| {
        rayas.iter().any(|l| {
            l.horizontal == r.horizontal
                && (l.hasta - l.desde) > (r.hasta - r.desde)
                && (l.pos - r.pos).abs() <= (l.grosor + r.grosor) / 2.0 + 3.0
                && r.desde >= l.desde - 4.0
                && r.hasta <= l.hasta + 4.0
        })
    };
    rayas.iter().filter(|r| !sobra(r)).copied().collect()
}

/// `true` si a lo largo de `a..b` hay sobre todo papel (menos de un 40 % de tinta).
fn flanco(a: usize, b: usize, osc: impl Fn(usize) -> bool) -> bool {
    let n = (a..b).filter(|&i| osc(i)).count();
    n * 10 < (b - a).max(1) * 4
}

/// Los recuadros: arriba y abajo dos horizontales de los mismos extremos, a los lados dos
/// verticales que van de una a otra (con holgura para las esquinas redondeadas), y ninguna otra
/// raya dentro (eso sería una tabla). Sus cuatro rayas salen de la lista.
fn recuadros(img: &GrayImage, rayas: &mut Vec<Raya>, alto: f32, umbral: u8) -> Vec<Recuadro> {
    let tol = alto * 1.5;
    let mut out = Vec::new();
    let mut usadas = vec![false; rayas.len()];
    let hs: Vec<usize> = (0..rayas.len()).filter(|&i| rayas[i].horizontal).collect();
    let vs: Vec<usize> = (0..rayas.len()).filter(|&i| !rayas[i].horizontal).collect();
    for &t in &hs {
        for &b in &hs {
            if usadas[t] || usadas[b] || t == b {
                continue;
            }
            let (rt, rb) = (rayas[t], rayas[b]);
            if rb.pos < rt.pos + alto || (rt.desde - rb.desde).abs() > tol * 0.5 || (rt.hasta - rb.hasta).abs() > tol * 0.5 {
                continue;
            }
            let lado = |x: f32| {
                vs.iter().copied().find(|&v| {
                    let r = rayas[v];
                    !usadas[v] && (r.pos - x).abs() < tol && (r.desde - rt.pos).abs() < tol && (r.hasta - rb.pos).abs() < tol
                })
            };
            let (Some(l), Some(r)) = (lado(rt.desde.min(rb.desde)), lado(rt.hasta.max(rb.hasta))) else { continue };
            if l == r {
                continue;
            }
            let caja = CajaPx { x: rayas[l].pos, y: rt.pos, ancho: rayas[r].pos - rayas[l].pos, alto: rb.pos - rt.pos };
            if caja.ancho < alto {
                continue;
            }
            let dentro = rayas.iter().enumerate().any(|(i, k)| {
                ![t, b, l, r].contains(&i)
                    && if k.horizontal { k.pos > caja.y + 4.0 && k.pos < caja.abajo() - 4.0 && k.hasta > caja.x + tol && k.desde < caja.derecha() - tol } else { k.pos > caja.x + 4.0 && k.pos < caja.derecha() - 4.0 && k.hasta > caja.y + tol && k.desde < caja.abajo() - tol }
            });
            if dentro {
                continue;
            }
            let grosor = (rt.grosor + rb.grosor + rayas[l].grosor + rayas[r].grosor) / 4.0;
            let radio = radio_esquinas(img, caja, grosor, umbral, tol);
            let gris = ((rt.gris as u32 + rb.gris as u32 + rayas[l].gris as u32 + rayas[r].gris as u32) / 4) as u8;
            for i in [t, b, l, r] {
                usadas[i] = true;
            }
            // Y los pedazos sueltos de sus bordes.
            for (i, k) in rayas.iter().enumerate() {
                let en_borde = if k.horizontal {
                    ((k.pos - caja.y).abs() <= 4.0 || (k.pos - caja.abajo()).abs() <= 4.0) && k.desde >= caja.x - tol && k.hasta <= caja.derecha() + tol
                } else {
                    ((k.pos - caja.x).abs() <= 4.0 || (k.pos - caja.derecha()).abs() <= 4.0) && k.desde >= caja.y - tol && k.hasta <= caja.abajo() + tol
                };
                usadas[i] |= en_borde;
            }
            out.push(Recuadro { caja, radio, grosor, gris });
        }
    }
    let mut i = 0;
    rayas.retain(|_| {
        i += 1;
        !usadas[i - 1]
    });
    out
}

/// El radio de las esquinas de un recuadro: desde cada esquina (en el centro del trazo) se avanza
/// en diagonal hasta dar con tinta; en un arco de radio r eso son r·(1 − 1/√2) en cada eje.
fn radio_esquinas(img: &GrayImage, k: CajaPx, grosor: f32, umbral: u8, tope: f32) -> f32 {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let mut pasos = Vec::new();
    for (x, y, dx, dy) in [(k.x, k.y, 1.0, 1.0), (k.derecha(), k.y, -1.0, 1.0), (k.x, k.abajo(), 1.0, -1.0), (k.derecha(), k.abajo(), -1.0, -1.0)] {
        let mut n = 0.0f32;
        while n < tope {
            let (px, py) = (x + dx * n, y + dy * n);
            if px < 0.0 || py < 0.0 || px >= w || py >= h || img.get_pixel(px as u32, py as u32).0[0] <= umbral {
                break;
            }
            n += 1.0;
        }
        pasos.push(n);
    }
    pasos.sort_by(f32::total_cmp);
    // La mediana de las cuatro (una esquina puede tocar otra cosa).
    // Primera tinta en n = r·(1 − 1/√2) − g/(2√2) (el borde interior del trazo).
    let n = (pasos[1] + pasos[2]) / 2.0;
    if n <= 1.5 { 0.0 } else { (n + grosor * std::f32::consts::FRAC_1_SQRT_2 / 2.0) / (1.0 - std::f32::consts::FRAC_1_SQRT_2) }
}

fn gris_medio(img: &GrayImage, x0: usize, x1: usize, y0: usize, y1: usize, umbral: u8) -> u8 {
    let w = img.width() as usize;
    let px = img.as_raw();
    let (mut s, mut n) = (0u64, 0u64);
    for y in y0..y1.min(img.height() as usize) {
        for x in x0..x1 {
            let p = px[y * w + x];
            if p <= umbral {
                s += p as u64;
                n += 1;
            }
        }
    }
    if n > 0 { (s / n) as u8 } else { 0 }
}

fn gris_medio_v(img: &GrayImage, y0: usize, y1: usize, x0: usize, x1: usize, umbral: u8) -> u8 {
    gris_medio(img, x0, x1.min(img.width() as usize), y0, y1, umbral)
}

// ───────────────────────────── tinta ─────────────────────────────

/// El grosor del trazo y el color de un renglón, en la franja de su tinta.
fn tinta(img: &GrayImage, l: &LineaOcr) -> Tinta {
    let (w, h) = img.dimensions();
    let x0 = l.caja.x.max(0.0) as u32;
    let x1 = (l.caja.derecha() as u32).min(w);
    let y0 = (l.base - l.altura_tinta).max(0.0) as u32;
    let y1 = (l.base.max(0.0) as u32).min(h);
    let por_defecto = Tinta { trazo: 0.0, negrita: false, gris: 0, claro_sobre_oscuro: false };
    if x1 <= x0 + 4 || y1 <= y0 + 3 {
        return por_defecto;
    }
    let mut hist = [0u64; 256];
    for y in y0..y1 {
        for x in x0..x1 {
            hist[img.get_pixel(x, y).0[0] as usize] += 1;
        }
    }
    let u = otsu(&hist);
    let (mut n_osc, mut s_osc, mut n_cla, mut s_cla) = (0u64, 0u64, 0u64, 0u64);
    for (i, &n) in hist.iter().enumerate() {
        if i as u8 <= u {
            n_osc += n;
            s_osc += n * i as u64;
        } else {
            n_cla += n;
            s_cla += n * i as u64;
        }
    }
    if n_osc == 0 || n_cla == 0 {
        return por_defecto;
    }
    let (m_osc, m_cla) = ((s_osc / n_osc) as u8, (s_cla / n_cla) as u8);
    if m_cla < m_osc.saturating_add(40) {
        return por_defecto;
    }
    // La tinta es la clase minoritaria: si es la clara, es texto claro sobre fondo oscuro.
    let claro = n_cla < n_osc;
    let es_tinta = |p: u8| if claro { p > u } else { p <= u };
    // Grosor: la longitud media de las tiradas horizontales de tinta (las astas dominan).
    let (mut tiradas, mut largo) = (0u64, 0u64);
    for y in y0..y1 {
        let mut run = 0u64;
        for x in x0..x1 {
            if es_tinta(img.get_pixel(x, y).0[0]) {
                run += 1;
            } else if run > 0 {
                // Las tiradas más largas que la altura son trazos horizontales o letras pegadas.
                if (run as f32) < l.altura_tinta * 0.5 {
                    tiradas += 1;
                    largo += run;
                }
                run = 0;
            }
        }
    }
    let trazo = if tiradas > 0 { largo as f32 / tiradas as f32 / l.altura_tinta } else { 0.0 };
    Tinta { trazo, negrita: false, gris: if claro { m_cla } else { m_osc }, claro_sobre_oscuro: claro }
}

/// Negrita: los renglones con un trazo bastante más grueso que el de la mayoría de la página.
fn marcar_negritas(mut tintas: Vec<Tinta>, lineas: &[LineaOcr]) -> Vec<Tinta> {
    // La referencia es la mediana pesada por letras (el cuerpo del texto manda).
    let mut v: Vec<(f32, usize)> = tintas.iter().zip(lineas).filter(|(t, _)| t.trazo > 0.0).map(|(t, l)| (t.trazo, l.texto.chars().count())).collect();
    if v.len() < 3 {
        return tintas;
    }
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: usize = v.iter().map(|x| x.1).sum();
    let mut acum = 0;
    let mut mediana = v[0].0;
    for (t, n) in &v {
        acum += n;
        if acum * 2 >= total {
            mediana = *t;
            break;
        }
    }
    // La tinta clara (gris) también sale más gruesa en un escaneo borroso: la negrita tiene que ser
    // al menos tan oscura como el texto corriente; y a menos de 14 px de altura no se juzga.
    let mut grises: Vec<u8> = tintas.iter().filter(|t| t.trazo > 0.0 && !t.claro_sobre_oscuro).map(|t| t.gris).collect();
    grises.sort_unstable();
    let gris_med = grises.get(grises.len() / 2).copied().unwrap_or(0);
    for (t, l) in tintas.iter_mut().zip(lineas) {
        let oscura = t.claro_sobre_oscuro || t.gris <= gris_med.saturating_add(20);
        t.negrita = l.altura_tinta >= 14.0 && oscura && t.trazo > mediana * RAZON_NEGRITA;
    }
    // Un renglón de cuerpo suelto entre dos corrientes del mismo párrafo, por poco: es el ruido de la
    // medida, no una negrita.
    let vecino = |k: usize, arriba: bool| {
        let l = &lineas[k];
        let dist = |o: &LineaOcr| if arriba { l.base - o.base } else { o.base - l.base };
        lineas
            .iter()
            .enumerate()
            .filter(|(_, o)| dist(o) > l.altura_tinta * 0.5 && dist(o) < l.altura_tinta * 2.2 && (o.altura_tinta / l.altura_tinta - 1.0).abs() < 0.2)
            // (Y tan largo como ellos: un título corto entre dos párrafos sí puede ir en negrita.)
            .filter(|(_, o)| o.caja.derecha().min(l.caja.derecha()) - o.caja.x.max(l.caja.x) > 0.8 * l.caja.ancho.max(o.caja.ancho))
            .min_by(|a, b| dist(a.1).total_cmp(&dist(b.1)))
            .map(|(j, _)| j)
    };
    let dudosas: Vec<usize> = (0..tintas.len().min(lineas.len()))
        .filter(|&k| tintas[k].negrita && tintas[k].trazo < mediana * 1.45)
        .filter(|&k| [true, false].iter().all(|&arriba| vecino(k, arriba).is_some_and(|j| !tintas[j].negrita)))
        .collect();
    for k in dudosas {
        tintas[k].negrita = false;
    }
    tintas
}

/// Cuánto más grueso tiene que ser el trazo de un renglón para que sea negrita.
pub const RAZON_NEGRITA: f32 = 1.25;

// ───────────────────────────── viñetas ─────────────────────────────

fn vinetas(img: &GrayImage, lineas: &[LineaOcr], umbral: u8) -> Vec<Vineta> {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let mut out = Vec::new();
    // Las que están muy cerca del texto (`true`): valen con más pruebas.
    let mut pegadas = Vec::new();
    for (k, l) in lineas.iter().enumerate() {
        let a = l.altura_tinta;
        if a < 4.0 {
            continue;
        }
        // Donde empieza el texto: si la primera «palabra» es una o dos letras sueltas, puede ser
        // la viñeta leída como letra («e», «o»), y el texto empieza en la segunda.
        let limite = match l.palabras.as_slice() {
            [p, q, ..] if p.texto.chars().count() <= 2 && !p.texto.chars().any(|c| c.is_ascii_digit()) => q.caja.x,
            _ => l.caja.x,
        };
        let x0 = (l.caja.x.min(limite) - 3.5 * a).max(0.0) as i64;
        let x1 = (limite + 2.0) as i64;
        let y0 = (l.base - a * 1.1).max(0.0) as i64;
        let y1 = ((l.base + a * 0.15) as i64).min(h);
        if x1 <= x0 + 2 || y1 <= y0 + 2 || x1 > w {
            continue;
        }
        let (rw, rh) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let osc: Vec<bool> = (0..rh).flat_map(|y| (0..rw).map(move |x| (x, y))).map(|(x, y)| img.get_pixel((x0 as usize + x) as u32, (y0 as usize + y) as u32).0[0] <= umbral).collect();
        // Componentes conexas de la zona.
        let mut visto = vec![false; osc.len()];
        let mut comps: Vec<(usize, usize, usize, usize, usize, bool)> = Vec::new(); // x0,y0,x1,y1,n,toca_borde
        for i in 0..osc.len() {
            if !osc[i] || visto[i] {
                continue;
            }
            let mut pila = vec![i];
            visto[i] = true;
            let (mut cx0, mut cy0, mut cx1, mut cy1, mut n, mut borde) = (usize::MAX, usize::MAX, 0, 0, 0, false);
            while let Some(j) = pila.pop() {
                let (x, y) = (j % rw, j / rw);
                n += 1;
                cx0 = cx0.min(x);
                cx1 = cx1.max(x);
                cy0 = cy0.min(y);
                cy1 = cy1.max(y);
                borde |= x == 0 || y == 0 || y + 1 == rh;
                for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx >= 0 && ny >= 0 && (nx as usize) < rw && (ny as usize) < rh {
                        let q = ny as usize * rw + nx as usize;
                        if osc[q] && !visto[q] {
                            visto[q] = true;
                            pila.push(q);
                        }
                    }
                }
            }
            if n >= 4 {
                comps.push((cx0, cy0, cx1 + 1, cy1 + 1, n, borde));
            }
        }
        // La de más a la derecha que acaba antes del principio del renglón.
        let fin_linea = (limite - x0 as f32 - 0.15 * a).max(0.0) as usize;
        let Some(c) = comps.iter().filter(|c| c.2 <= fin_linea && c.4 >= 6).max_by_key(|c| c.2) else { continue };
        let (cw, ch) = ((c.2 - c.0) as f32, (c.3 - c.1) as f32);
        let lleno = c.4 as f32 / (cw * ch).max(1.0);
        let centro_y = y0 as f32 + (c.1 + c.3) as f32 / 2.0;
        let ok = !c.5
            && (0.15 * a..=1.0 * a).contains(&cw)
            && (0.15 * a..=1.0 * a).contains(&ch)
            && (0.6..=1.6).contains(&(cw / ch))
            && lleno >= 0.55
            && centro_y > l.base - a * 0.8
            && centro_y < l.base - a * 0.1;
        // Separada del texto: una viñeta lleva su sangría (la primera letra no lo es). Con una sangría
        // mínima, solo un círculo o un cuadrado llenos que no se han leído como una letra.
        let hueco = (limite - x0 as f32) - c.2 as f32;
        let leida_letra = limite > l.caja.x && l.palabras.first().is_some_and(|p| p.texto.chars().any(char::is_alphanumeric));
        let pegada = hueco < 0.6 * a;
        let ok = ok && (!pegada || (hueco >= 0.2 * a && !leida_letra && lleno >= 0.68 && (0.8..=1.25).contains(&(cw / ch)) && cw >= 0.25 * a));
        if ok {
            pegadas.push(pegada);
            let caja = CajaPx { x: (x0 as usize + c.0) as f32, y: (y0 as usize + c.1) as f32, ancho: cw, alto: ch };
            let gris = gris_medio(img, caja.x as usize, caja.derecha() as usize, caja.y as usize, caja.abajo() as usize, umbral);
            out.push(Vineta { caja, cuadrada: lleno > 0.9, gris, linea: k });
        }
    }
    // Una viñeta suelta no es una lista: tiene que haber al menos otra en la misma columna y del
    // mismo tamaño (otras dos si va pegada al texto).
    let todas = out.clone();
    let mut pegadas = pegadas.into_iter();
    out.retain(|v| {
        let minimo = if pegadas.next().unwrap_or(false) { 3 } else { 2 };
        todas.iter().filter(|o| (o.caja.x - v.caja.x).abs() <= v.caja.ancho.max(3.0) && (o.caja.ancho - v.caja.ancho).abs() <= v.caja.ancho * 0.3 + 1.0).count() >= minimo
    });
    out
}

// ───────────────────────────── figuras ─────────────────────────────

/// El gris del papel: el percentil 90 del histograma.
fn gris_papel(img: &GrayImage) -> u8 {
    let mut hist = [0u64; 256];
    for p in img.as_raw().iter().step_by(7) {
        hist[*p as usize] += 1;
    }
    let total: u64 = hist.iter().sum();
    let mut acum = 0;
    for (i, &n) in hist.iter().enumerate().rev() {
        acum += n;
        if acum * 10 >= total {
            return i as u8;
        }
    }
    255
}

fn figuras(img: &GrayImage, lineas: &[LineaOcr], tintas: &[Tinta], rayas: &[Raya], recuadros: &[Recuadro], vinetas: &[Vineta], alto: f32) -> Vec<Figura> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let b = ((alto / 4.0).round() as usize).max(6);
    let (bw, bh) = (w.div_ceil(b), h.div_ceil(b));
    let papel = gris_papel(img);
    let tope = papel.saturating_sub(60);
    let px = img.as_raw();
    // 1. Bloques con tinta.
    let mut marca = vec![false; bw * bh];
    for by in 0..bh {
        for bx in 0..bw {
            let (mut n, mut tot) = (0usize, 0usize);
            for y in by * b..((by + 1) * b).min(h) {
                for x in bx * b..((bx + 1) * b).min(w) {
                    tot += 1;
                    n += usize::from(px[y * w + x] < tope);
                }
            }
            // Al menos un 8 % (y 3 píxeles): las motas sueltas del escáner no cuentan.
            marca[by * bw + bx] = n >= 3 && n * 100 >= tot.max(1) * 8;
        }
    }
    // 2. Fuera lo que ya es texto, raya o viñeta.
    let mut quitar = |x0: f32, y0: f32, x1: f32, y1: f32| {
        let (bx0, by0) = ((x0.max(0.0) as usize) / b, (y0.max(0.0) as usize) / b);
        let (bx1, by1) = (((x1.max(0.0) as usize) / b + 1).min(bw), ((y1.max(0.0) as usize) / b + 1).min(bh));
        for by in by0..by1 {
            for bx in bx0..bx1 {
                marca[by * bw + bx] = false;
            }
        }
    };
    // (El texto claro sobre fondo oscuro se queda: su fondo es parte de la figura.)
    for (k, l) in lineas.iter().enumerate() {
        if tintas.get(k).is_some_and(|t| t.claro_sobre_oscuro) {
            continue;
        }
        let m = l.altura_tinta * 0.15;
        quitar(l.caja.x - m, l.caja.y - m, l.caja.derecha() + m, l.caja.abajo() + m);
    }
    for r in rayas {
        let g = r.grosor / 2.0 + 2.0;
        if r.horizontal {
            quitar(r.desde, r.pos - g, r.hasta, r.pos + g);
        } else {
            quitar(r.pos - g, r.desde, r.pos + g, r.hasta);
        }
    }
    for v in vinetas {
        quitar(v.caja.x - 2.0, v.caja.y - 2.0, v.caja.derecha() + 2.0, v.caja.abajo() + 2.0);
    }
    // Los recuadros: su contorno, con las esquinas redondeadas.
    for r in recuadros {
        let g = r.radio + r.grosor + 3.0;
        let k = r.caja;
        quitar(k.x - g / 2.0, k.y - g / 2.0, k.derecha() + g / 2.0, k.y + g);
        quitar(k.x - g / 2.0, k.abajo() - g, k.derecha() + g / 2.0, k.abajo() + g / 2.0);
        quitar(k.x - g / 2.0, k.y - g / 2.0, k.x + g, k.abajo() + g / 2.0);
        quitar(k.derecha() - g, k.y - g / 2.0, k.derecha() + g / 2.0, k.abajo() + g / 2.0);
    }
    // 3. Componentes conexas (con un bloque de holgura).
    let mut visto = vec![false; bw * bh];
    let mut out = Vec::new();
    for i in 0..marca.len() {
        if !marca[i] || visto[i] {
            continue;
        }
        let mut pila = vec![i];
        visto[i] = true;
        let (mut x0, mut y0, mut x1, mut y1, mut n) = (usize::MAX, usize::MAX, 0, 0, 0);
        while let Some(j) = pila.pop() {
            let (x, y) = (j % bw, j / bw);
            n += 1;
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
            for dy in -2i64..=2 {
                for dx in -2i64..=2 {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx >= 0 && ny >= 0 && (nx as usize) < bw && (ny as usize) < bh {
                        let q = ny as usize * bw + nx as usize;
                        if marca[q] && !visto[q] {
                            visto[q] = true;
                            pila.push(q);
                        }
                    }
                }
            }
        }
        let caja = CajaPx { x: (x0 * b) as f32, y: (y0 * b) as f32, ancho: ((x1 + 1) * b).min(w) as f32 - (x0 * b) as f32, alto: ((y1 + 1) * b).min(h) as f32 - (y0 * b) as f32 };
        // Ni motas ni restos: al menos 1,5 alturas de letra de lado y algo de superficie.
        if caja.ancho >= alto * 1.5 && caja.alto >= alto * 1.5 && n >= 12 {
            // Ceñida a su tinta (los bloques dejan un margen de papel: una celda oscura de cabecera
            // dejaría de verse lisa).
            let (cx0, cy0) = (caja.x as usize, caja.y as usize);
            let (cx1, cy1) = ((caja.derecha() as usize).min(w), (caja.abajo() as usize).min(h));
            let (mut tx0, mut ty0, mut tx1, mut ty1) = (usize::MAX, usize::MAX, 0usize, 0usize);
            for y in cy0..cy1 {
                for x in cx0..cx1 {
                    if px[y * w + x] < tope {
                        tx0 = tx0.min(x);
                        tx1 = tx1.max(x);
                        ty0 = ty0.min(y);
                        ty1 = ty1.max(y);
                    }
                }
            }
            let caja = if tx0 <= tx1 { CajaPx { x: tx0 as f32, y: ty0 as f32, ancho: (tx1 + 1 - tx0) as f32, alto: (ty1 + 1 - ty0) as f32 } } else { caja };
            out.push(Figura { caja });
        }
    }
    // Las que se solapan son una sola.
    let mut i = 0;
    while i < out.len() {
        let mut unida = false;
        for j in i + 1..out.len() {
            let (a, c) = (out[i].caja, out[j].caja);
            if a.x < c.derecha() && c.x < a.derecha() && a.y < c.abajo() && c.y < a.abajo() {
                let (x0, y0) = (a.x.min(c.x), a.y.min(c.y));
                out[i].caja = CajaPx { x: x0, y: y0, ancho: a.derecha().max(c.derecha()) - x0, alto: a.abajo().max(c.abajo()) - y0 };
                out.remove(j);
                unida = true;
                break;
            }
        }
        if !unida {
            i += 1;
        }
    }
    out
}

// ───────────────────────────── recortes ─────────────────────────────

/// Recorta una figura de la imagen en color con el texto de encima borrado (pintado del color del
/// fondo de alrededor de cada renglón). Devuelve el recorte y si es liso (un solo color: mejor un
/// rectángulo relleno que una imagen), con ese color.
pub fn recortar(img: &RgbImage, caja: CajaPx, lineas: &[LineaOcr], vinetas: &[Vineta]) -> (RgbImage, Option<[u8; 3]>) {
    let (w, h) = img.dimensions();
    let x0 = caja.x.max(0.0) as u32;
    let y0 = caja.y.max(0.0) as u32;
    let x1 = (caja.derecha().ceil() as u32).min(w);
    let y1 = (caja.abajo().ceil() as u32).min(h);
    let mut r = image::imageops::crop_imm(img, x0, y0, x1.saturating_sub(x0).max(1), y1.saturating_sub(y0).max(1)).to_image();
    let (rw, rh) = r.dimensions();
    let borrar = |r: &mut RgbImage, k: CajaPx| {
        let (bx0, by0) = ((k.x - x0 as f32).max(0.0) as u32, (k.y - y0 as f32).max(0.0) as u32);
        let (bx1, by1) = (((k.derecha() - x0 as f32).ceil().max(0.0) as u32).min(rw), ((k.abajo() - y0 as f32).ceil().max(0.0) as u32).min(rh));
        if bx1 <= bx0 || by1 <= by0 {
            return;
        }
        // El color del borde de la caja (la mediana por canal).
        let mut borde: Vec<[u8; 3]> = Vec::new();
        for x in bx0..bx1 {
            borde.push(r.get_pixel(x, by0).0);
            borde.push(r.get_pixel(x, by1 - 1).0);
        }
        for y in by0..by1 {
            borde.push(r.get_pixel(bx0, y).0);
            borde.push(r.get_pixel(bx1 - 1, y).0);
        }
        let c = mediana_rgb(&mut borde);
        for y in by0..by1 {
            for x in bx0..bx1 {
                r.put_pixel(x, y, image::Rgb(c));
            }
        }
    };
    for l in lineas {
        let m = l.altura_tinta * 0.12;
        let k = CajaPx { x: l.caja.x - m, y: l.caja.y - m, ancho: l.caja.ancho + 2.0 * m, alto: l.caja.alto + 2.0 * m };
        if k.x < x1 as f32 && k.derecha() > x0 as f32 && k.y < y1 as f32 && k.abajo() > y0 as f32 {
            borrar(&mut r, k);
        }
    }
    for v in vinetas {
        let k = CajaPx { x: v.caja.x - 2.0, y: v.caja.y - 2.0, ancho: v.caja.ancho + 4.0, alto: v.caja.alto + 4.0 };
        borrar(&mut r, k);
    }
    // ¿Lisa? Casi todos sus píxeles (el 88 %) cerca de su color mediano: una banda o un fondo de
    // color, con ruido de escáner y quizá las esquinas blancas que deja el enderezado.
    let mut todos: Vec<[u8; 3]> = r.pixels().step_by(3).map(|p| p.0).collect();
    let med = mediana_rgb(&mut todos);
    let cerca = todos.iter().filter(|p| (0..3).all(|c| (p[c] as i16 - med[c] as i16).abs() <= 32)).count();
    let papel = med.iter().all(|&c| c > 235);
    let liso = !papel && cerca * 100 >= todos.len().max(1) * 88;
    (r, liso.then_some(med))
}

fn mediana_rgb(v: &mut [[u8; 3]]) -> [u8; 3] {
    let mut out = [255u8; 3];
    if v.is_empty() {
        return out;
    }
    for (c, o) in out.iter_mut().enumerate() {
        let mut canal: Vec<u8> = v.iter().map(|p| p[c]).collect();
        canal.sort_unstable();
        *o = canal[canal.len() / 2];
    }
    out
}

/// La imagen en color girada `-grados` alrededor de su centro (como [`crate::reconocer::girar`]).
pub fn girar_rgb(img: &RgbImage, grados: f32) -> RgbImage {
    let (w, h) = img.dimensions();
    let (s, c) = grados.to_radians().sin_cos();
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let mut out = RgbImage::from_pixel(w, h, image::Rgb([255, 255, 255]));
    for y in 0..h {
        let dy = y as f32 - cy;
        for x in 0..w {
            let dx = x as f32 - cx;
            let sx = c * dx - s * dy + cx;
            let sy = s * dx + c * dy + cy;
            if sx < 0.0 || sy < 0.0 || sx >= (w - 1) as f32 || sy >= (h - 1) as f32 {
                continue;
            }
            let (x0, y0) = (sx as u32, sy as u32);
            let (fx, fy) = (sx - x0 as f32, sy - y0 as f32);
            let mut v = [0u8; 3];
            for (k, o) in v.iter_mut().enumerate() {
                let p = |xx: u32, yy: u32| img.get_pixel(xx, yy).0[k] as f32;
                let a = p(x0, y0) * (1.0 - fx) + p(x0 + 1, y0) * fx;
                let b = p(x0, y0 + 1) * (1.0 - fx) + p(x0 + 1, y0 + 1) * fx;
                *o = (a * (1.0 - fy) + b * fy).round() as u8;
            }
            out.put_pixel(x, y, image::Rgb(v));
        }
    }
    out
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::reconocer::PalabraOcr;

    fn linea(x: f32, base: f32, ancho: f32, a: f32) -> LineaOcr {
        LineaOcr {
            texto: "Texto de prueba".into(),
            caja: CajaPx { x, y: base - a * 1.3, ancho, alto: a * 1.7 },
            base,
            altura_tinta: a,
            palabras: vec![PalabraOcr { texto: "Texto".into(), caja: CajaPx { x, y: base - a, ancho, alto: a }, confianza: 1.0 }],
            confianza: 1.0,
            angulo: 0.0,
        }
    }

    #[test]
    fn una_rejilla_da_rayas_horizontales_y_verticales() {
        let mut img = GrayImage::from_pixel(600, 400, image::Luma([250]));
        for y in [100u32, 150, 200] {
            for x in 50..550 {
                for g in 0..3 {
                    img.put_pixel(x, y + g, image::Luma([20]));
                }
            }
        }
        for x in [50u32, 300, 548] {
            for y in 100..203 {
                for g in 0..3 {
                    img.put_pixel(x + g, y, image::Luma([20]));
                }
            }
        }
        let lineas = vec![linea(60.0, 140.0, 100.0, 30.0)];
        let r = rayas(&img, &lineas, umbral_otsu(&img), 30.0);
        let h: Vec<_> = r.iter().filter(|r| r.horizontal).collect();
        let v: Vec<_> = r.iter().filter(|r| !r.horizontal).collect();
        assert_eq!(h.len(), 3, "{r:?}");
        assert_eq!(v.len(), 3, "{r:?}");
        assert!(h.iter().all(|r| (r.grosor - 3.0).abs() <= 1.0 && r.desde <= 51.0 && r.hasta >= 549.0));
    }

    #[test]
    fn el_texto_no_da_rayas() {
        // Un renglón de «letras» pegadas por la base no es una raya.
        let mut img = GrayImage::from_pixel(600, 200, image::Luma([250]));
        for x in 50..550 {
            img.put_pixel(x, 99, image::Luma([20]));
            img.put_pixel(x, 98, image::Luma([20]));
            if x % 12 < 3 {
                for y in 70..100 {
                    img.put_pixel(x, y, image::Luma([20]));
                }
            }
        }
        let lineas = vec![linea(48.0, 100.0, 505.0, 30.0)];
        assert!(rayas(&img, &lineas, umbral_otsu(&img), 30.0).is_empty());
    }

    #[test]
    fn vinetas_redondas_a_la_izquierda() {
        let mut img = GrayImage::from_pixel(600, 300, image::Luma([250]));
        let mut lineas = Vec::new();
        for (k, base) in [100.0f32, 160.0].into_iter().enumerate() {
            // Un círculo de radio 6 centrado a media altura de la tinta (30 px), 30 px antes del texto.
            let (cx, cy) = (70.0f32, base - 13.0);
            for y in 0..300u32 {
                for x in 0..600u32 {
                    if ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() <= 6.0 {
                        img.put_pixel(x, y, image::Luma([30]));
                    }
                }
            }
            for x in 100..400u32 {
                if x % 10 < 3 {
                    for y in (base as u32 - 30)..base as u32 {
                        img.put_pixel(x, y, image::Luma([20]));
                    }
                }
            }
            lineas.push(linea(100.0, base, 300.0, 30.0));
            let _ = k;
        }
        let v = vinetas(&img, &lineas, umbral_otsu(&img));
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(!v[0].cuadrada && (v[0].caja.x - 64.0).abs() < 2.0);
    }

    #[test]
    fn una_casilla_es_un_cuadrado_hueco() {
        let mut img = GrayImage::from_pixel(200, 100, image::Luma([250]));
        for i in 0..30u32 {
            for g in 0..3 {
                img.put_pixel(20 + i, 40 + g, image::Luma([20]));
                img.put_pixel(20 + i, 67 + g, image::Luma([20]));
                img.put_pixel(20 + g, 40 + i, image::Luma([20]));
                img.put_pixel(47 + g, 40 + i, image::Luma([20]));
            }
        }
        // Una «O» rellena no es una casilla.
        for y in 40..70u32 {
            for x in 120..150u32 {
                if ((x as f32 - 135.0).powi(2) + (y as f32 - 55.0).powi(2)).sqrt() <= 15.0 {
                    img.put_pixel(x, y, image::Luma([20]));
                }
            }
        }
        let k = |x: f32| CajaPx { x, y: 38.0, ancho: 32.0, alto: 34.0 };
        assert!(crate::reconocer::es_casilla(&img, k(19.0), 70.0, 30.0));
        assert!(!crate::reconocer::es_casilla(&img, k(119.0), 70.0, 30.0));
    }

    #[test]
    fn un_recuadro_redondeado() {
        let mut img = GrayImage::from_pixel(600, 300, image::Luma([250]));
        // Rectángulo 100..500 × 80..220 con esquinas de radio 20 y trazo de 3 px.
        for y in 0..300u32 {
            for x in 0..600u32 {
                let (fx, fy) = (x as f32, y as f32);
                let (cx, cy) = (fx.clamp(120.0, 480.0), fy.clamp(100.0, 200.0));
                let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
                if (18.5..=21.5).contains(&d) {
                    img.put_pixel(x, y, image::Luma([30]));
                }
            }
        }
        let lineas = vec![linea(260.0, 160.0, 80.0, 30.0)];
        let m = analizar(&img, &lineas);
        assert_eq!(m.recuadros.len(), 1, "{m:?}");
        assert!(m.rayas.is_empty(), "{:?}", m.rayas);
        let r = m.recuadros[0];
        assert!((r.caja.x - 100.0).abs() < 3.0 && (r.caja.ancho - 400.0).abs() < 5.0, "{r:?}");
        assert!((r.radio - 20.0).abs() < 6.0, "{r:?}");
        assert!(m.figuras.is_empty(), "{:?}", m.figuras);
    }

    #[test]
    fn negrita_por_grosor_de_trazo() {
        let mut img = GrayImage::from_pixel(800, 400, image::Luma([250]));
        let mut lineas = Vec::new();
        for (k, base) in [80u32, 160, 240, 320].into_iter().enumerate() {
            let grosor = if k == 0 { 6 } else { 3 };
            for x in 100..700u32 {
                if x % 14 < grosor {
                    for y in base - 30..base {
                        img.put_pixel(x, y, image::Luma([20]));
                    }
                }
            }
            lineas.push(linea(100.0, base as f32, 600.0, 30.0));
        }
        let m = analizar(&img, &lineas);
        assert!(m.tintas[0].negrita, "{:?}", m.tintas);
        assert!(m.tintas[1..].iter().all(|t| !t.negrita), "{:?}", m.tintas);
        assert!(m.rayas.is_empty() && m.vinetas.is_empty() && m.figuras.is_empty(), "{m:?}");
    }

    #[test]
    fn una_foto_es_una_figura_y_el_texto_claro_se_ve() {
        let mut img = GrayImage::from_pixel(800, 600, image::Luma([250]));
        // Una «foto»: un degradado de 200 × 150 px.
        for y in 300..450u32 {
            for x in 400..600u32 {
                img.put_pixel(x, y, image::Luma([((x - 400) / 2) as u8 + 30]));
            }
        }
        // Una banda oscura con texto claro.
        for y in 40..120u32 {
            for x in 0..800u32 {
                img.put_pixel(x, y, image::Luma([60]));
            }
        }
        for x in 100..500u32 {
            if x % 12 < 3 {
                for y in 70..100u32 {
                    img.put_pixel(x, y, image::Luma([245]));
                }
            }
        }
        let lineas = vec![linea(100.0, 100.0, 400.0, 30.0), linea(100.0, 200.0, 300.0, 30.0), linea(100.0, 260.0, 300.0, 30.0)];
        let m = analizar(&img, &lineas);
        assert!(m.tintas[0].claro_sobre_oscuro, "{:?}", m.tintas[0]);
        assert_eq!(m.figuras.len(), 2, "{:?} {:?}", m.figuras, m.tintas);
        let foto = m.figuras.iter().find(|f| f.caja.y > 250.0).unwrap();
        assert!((foto.caja.x - 400.0).abs() < 10.0 && (foto.caja.ancho - 200.0).abs() < 16.0, "{foto:?}");
        let rgb = image::DynamicImage::ImageLuma8(img).into_rgb8();
        let banda = m.figuras.iter().find(|f| f.caja.y < 250.0).unwrap();
        let (_, liso) = recortar(&rgb, banda.caja, &lineas, &[]);
        assert!(liso.is_some(), "la banda con el texto borrado es lisa");
    }
}
