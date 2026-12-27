//! **Lo que no se puede llevar a un documento como dibujo**, sacado como imagen de su zona.
//!
//! El modelo de hojas solo sabe de rellenos de un color. Los degradados (los siete tipos de
//! sombreado de PDF), las tramas, las máscaras de transparencia, los recortes con una forma que no
//! es un rectángulo y los modos de fusión sobre algo ya pintado se perdían o salían como un
//! rectángulo gris. Aquí:
//!
//! 1. al leer la página, cada operación de ese tipo se apunta en un [`Lote`] (las seguidas, juntas)
//!    en vez de convertirse en un elemento; el lote guarda su sitio en el orden de pintado;
//! 2. al acabar, `hayro` vuelve a pintar la página, sobre transparente, solo con las operaciones de
//!    los lotes ([`hayro::render_filtered`]); los lotes que no se pisan comparten la pasada;
//! 3. la zona de cada lote se recorta (sin sus bordes transparentes) y sale como imagen PNG.
//!
//! El texto nunca va en un lote: sigue siendo texto.

use std::panic::{AssertUnwindSafe, catch_unwind};

use hayro::vello_cpu::color::palette::css::TRANSPARENT;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render_filtered};
use hayro_interpret::InterpreterSettings;
use hayro_interpret::hayro_syntax::page::Page;
use hayro_interpret::kurbo::Rect as KRect;
use ucx_modelo::Rect;

/// Resolución de los dibujos que salen de aquí, y de lo que lleva alguna imagen del PDF (puede ser un
/// escaneo torcido, que luego lee el OCR).
const PPP: f32 = 200.0;
const PPP_IMAGEN: f32 = 300.0;
/// Píxeles por lado como mucho (los planos en A0).
const LADO_MAX: f32 = 5000.0;
/// Pasadas de pintado por página como mucho.
const CAPAS_MAX: usize = 12;

/// Unas operaciones seguidas de la página que se pintan como una sola imagen.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Lote {
    /// Lo que ocupan, en puntos de la hoja.
    pub caja: KRect,
    /// Las operaciones, por su número en la página: tramos `desde..hasta`.
    pub ops: Vec<(u32, u32)>,
    /// Hay que pintarlo con lo que tiene debajo (un modo de fusión que no es el normal).
    pub con_fondo: bool,
    /// Debajo no hay nada pintado: lo que salga blanco no se ve.
    pub sobre_papel: bool,
    /// Lleva alguna imagen del PDF (no solo dibujos).
    pub con_imagen: bool,
}

impl Lote {
    pub fn nuevo(caja: KRect, op: u32, con_fondo: bool) -> Lote {
        Lote { caja, ops: vec![(op, op + 1)], con_fondo, sobre_papel: false, con_imagen: false }
    }

    pub fn anadir(&mut self, caja: KRect, op: u32) {
        self.caja = self.caja.union(caja);
        match self.ops.last_mut() {
            Some(u) if u.1 == op => u.1 = op + 1,
            _ => self.ops.push((op, op + 1)),
        }
    }

    /// `true` si una operación en `caja` está bastante cerca como para ir en la misma imagen (si
    /// no, saldría una imagen enorme casi vacía).
    pub fn admite(&self, caja: KRect) -> bool {
        let area = |r: KRect| r.width().max(1.0) * r.height().max(1.0);
        self.caja.inflate(8.0, 8.0).overlaps(caja) || area(self.caja.union(caja)) <= 2.0 * (area(self.caja) + area(caja))
    }

    fn tiene(&self, op: u32) -> bool {
        let i = self.ops.partition_point(|t| t.1 <= op);
        self.ops.get(i).is_some_and(|t| t.0 <= op)
    }

    fn ultima(&self) -> u32 {
        self.ops.last().map_or(0, |t| t.1)
    }
}

/// Pinta los lotes de una página: por cada uno, su PNG y su sitio en la hoja (`None` si no se ve
/// nada). `textos`: para cada operación de la página, si es de texto (no se pinta en los fondos).
pub(crate) fn pintar<'a>(p: &'a Page<'a>, w: f32, h: f32, lotes: &[Lote], textos: &[bool]) -> Vec<Option<(Vec<u8>, Rect)>> {
    let mut out: Vec<Option<(Vec<u8>, Rect)>> = vec![None; lotes.len()];
    if lotes.is_empty() || w < 1.0 || h < 1.0 {
        return out;
    }
    let ppp = if lotes.iter().any(|l| l.con_imagen) { PPP_IMAGEN } else { PPP };
    let f = (ppp / 72.0).min(LADO_MAX / w.max(h));
    let cache = RenderCache::new();
    let ajustes = PixmapSettings { x_scale: f, y_scale: f, bg_color: TRANSPARENT };
    for capa in repartir(lotes) {
        let mut op = 0u32;
        let mut pintar_op = || {
            let i = op;
            op += 1;
            capa.iter().any(|&k| {
                let l = &lotes[k];
                l.tiene(i) || (l.con_fondo && i < l.ultima() && !textos.get(i as usize).copied().unwrap_or(false))
            })
        };
        let Ok(px) = catch_unwind(AssertUnwindSafe(|| render_filtered(p, &cache, &InterpreterSettings::default(), &RenderSettings::default(), &ajustes, &mut pintar_op))) else {
            continue;
        };
        let (ancho, alto) = (px.width() as usize, px.height() as usize);
        let datos = px.data_as_u8_slice();
        for &k in &capa {
            out[k] = recortar(datos, ancho, alto, lotes[k].caja, f as f64, lotes[k].sobre_papel && !lotes[k].con_imagen);
        }
    }
    out
}

/// Los lotes, repartidos en pasadas en las que ninguno pisa a otro.
fn repartir(lotes: &[Lote]) -> Vec<Vec<usize>> {
    let mut capas: Vec<Vec<usize>> = Vec::new();
    for (k, l) in lotes.iter().enumerate() {
        let caja = l.caja.inflate(1.0, 1.0);
        // Uno con fondo pinta también lo de antes: va solo.
        let sitio = if l.con_fondo { None } else { capas.iter().position(|c| c.iter().all(|&j| !lotes[j].con_fondo && !lotes[j].caja.overlaps(caja))) };
        match sitio {
            Some(i) => capas[i].push(k),
            None if capas.len() < CAPAS_MAX => capas.push(vec![k]),
            // Demasiadas pasadas: con la última.
            None => capas[CAPAS_MAX - 1].push(k),
        }
    }
    capas
}

/// La zona `caja` (en puntos; `f` píxeles por punto) de la página pintada, sin los bordes
/// transparentes (ni blancos, si van `sobre_papel`), como PNG, y su sitio en la hoja.
fn recortar(datos: &[u8], ancho: usize, alto: usize, caja: KRect, f: f64, sobre_papel: bool) -> Option<(Vec<u8>, Rect)> {
    let x0 = ((caja.x0 * f).floor().max(0.0) as usize).min(ancho);
    let y0 = ((caja.y0 * f).floor().max(0.0) as usize).min(alto);
    let x1 = ((caja.x1 * f).ceil().max(0.0) as usize).min(ancho);
    let y1 = ((caja.y1 * f).ceil().max(0.0) as usize).min(alto);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let visible = |x: usize, y: usize| {
        let p = &datos[(y * ancho + x) * 4..][..4];
        // (Premultiplicado: sobre papel blanco queda c + 255 − alfa.)
        p[3] > 2 && (!sobre_papel || p[..3].iter().any(|c| *c as u32 + 255 - (p[3] as u32) < 250))
    };
    let fila = |y: &usize| (x0..x1).any(|x| visible(x, *y));
    let (a, b) = ((y0..y1).find(fila)?, (y0..y1).rev().find(fila)?);
    let col = |x: &usize| (a..=b).any(|y| visible(*x, y));
    let (c, d) = ((x0..x1).find(col)?, (x0..x1).rev().find(col)?);
    let (w, h) = (d - c + 1, b - a + 1);
    let mut rgba = Vec::with_capacity(w * h * 4);
    let mut opaca = true;
    for y in a..=b {
        for p in datos[(y * ancho + c) * 4..(y * ancho + d + 1) * 4].chunks_exact(4) {
            let al = p[3] as u32;
            opaca &= al == 255;
            let q = |v: u8| if al == 0 { 0 } else { ((v as u32 * 255 + al / 2) / al).min(255) as u8 };
            rgba.extend_from_slice(&[q(p[0]), q(p[1]), q(p[2]), p[3]]);
        }
    }
    let png = if opaca {
        let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        crate::leer::png_de(&rgb, w as u32, h as u32, png::ColorType::Rgb)?
    } else {
        crate::leer::png_de(&rgba, w as u32, h as u32, png::ColorType::Rgba)?
    };
    let pt = |v: usize| (v as f64 / f) as f32;
    Some((png, Rect::nuevo(pt(c), pt(a), pt(w), pt(h))))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn lote(x: f64, y: f64, op: u32) -> Lote {
        Lote::nuevo(KRect::new(x, y, x + 10.0, y + 10.0), op, false)
    }

    #[test]
    fn los_que_no_se_pisan_van_en_la_misma_pasada() {
        let l = [lote(0.0, 0.0, 0), lote(50.0, 0.0, 3), lote(5.0, 5.0, 7)];
        assert_eq!(repartir(&l), vec![vec![0, 1], vec![2]]);
        let mut con_fondo = lote(200.0, 0.0, 9);
        con_fondo.con_fondo = true;
        assert_eq!(repartir(&[l[0].clone(), con_fondo, l[1].clone()]), vec![vec![0, 2], vec![1]]);
    }

    #[test]
    fn un_lote_sabe_sus_operaciones() {
        let mut l = lote(0.0, 0.0, 4);
        l.anadir(KRect::new(0.0, 0.0, 20.0, 5.0), 5);
        l.anadir(KRect::new(0.0, 0.0, 20.0, 5.0), 9);
        assert_eq!(l.ops, vec![(4, 6), (9, 10)]);
        assert!(l.tiene(5) && l.tiene(9) && !l.tiene(6) && !l.tiene(3));
        assert!(l.admite(KRect::new(0.0, 12.0, 20.0, 20.0)));
        assert!(!l.admite(KRect::new(400.0, 600.0, 410.0, 610.0)));
    }
}
