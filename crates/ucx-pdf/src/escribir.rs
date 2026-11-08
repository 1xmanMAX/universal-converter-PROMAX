//! **Hojas → PDF vectorial.** Cada [`Elemento`] de la hoja se escribe como lo que es: el texto
//! como texto (seleccionable, con su `ToUnicode`, la letra incrustada en subconjunto), los
//! rectángulos y trayectos como caminos, las imágenes tal cual vienen (un JPEG no se recomprime).
//!
//! El texto se coloca **glifo a glifo con los avances de la letra que lo pinta** y, si la hoja
//! trae el ancho medido del original (un PDF leído, o un Word medido con otra letra), los avances
//! se reparten para que el renglón ocupe exactamente ese ancho: así un texto sustituido nunca se
//! sale de su caja ni pisa al siguiente.

use std::collections::HashMap;
use std::sync::Arc;

use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Rect as KRect, Size, Transform};
use krilla::num::NormalizedF32;
use krilla::paint::{Fill, FillRule, LineCap, LinearGradient, Paint, RadialGradient, SpreadMethod, Stop, Stroke, StrokeDash};
use krilla::surface::Surface;
use krilla::text::{Font, GlyphId, KrillaGlyph};
use krilla::Document;

use ucx_fuentes::{Libreria, Medidor};
use ucx_modelo::{Campo, Color, Discontinuo, Elemento, Figura, Hojas, Pagina, Rect, Recursos, Relleno, Sombra, Subrayado, Texto, TramoTrayecto, Trazo};

/// Escribe las hojas como un PDF.
pub fn hojas_a_pdf(hojas: &Hojas, lib: &Libreria) -> Result<Vec<u8>, String> {
    let mut doc = Document::new();
    let mut meta = krilla::metadata::Metadata::new().creator("Universal Converter PROMAX".into()).producer("ucx".into());
    if let Some(t) = &hojas.meta.titulo {
        meta = meta.title(t.clone());
    }
    if let Some(a) = &hojas.meta.autor {
        meta = meta.authors(vec![a.clone()]);
    }
    if let Some(l) = &hojas.meta.idioma {
        meta = meta.language(l.clone());
    }
    doc.set_metadata(meta);
    let total = hojas.paginas.len();
    let mut pintor = Pintor { lib, recursos: hojas.recursos.clone(), fuentes: HashMap::new(), imagenes: HashMap::new(), total, enlaces: Vec::new() };
    for p in &hojas.paginas {
        let (w, h) = (p.ancho.max(1.0), p.alto.max(1.0));
        let mut pagina = doc.start_page_with(krilla::page::PageSettings::from_wh(w, h).ok_or("tamaño de hoja no válido")?);
        {
            let mut s = pagina.surface();
            pintor.enlaces.clear();
            pintor.hoja(&mut s, p);
            s.finish();
        }
        for (r, uri) in std::mem::take(&mut pintor.enlaces) {
            if let Some(k) = KRect::from_xywh(r.x, r.y, r.ancho.max(0.1), r.alto.max(0.1)) {
                let a = krilla::annotation::LinkAnnotation::new(
                    k,
                    krilla::annotation::Target::Action(krilla::action::LinkAction::new(uri.to_string()).into()),
                );
                pagina.add_annotation(krilla::annotation::Annotation::new_link(a, Some(uri.to_string())));
            }
        }
        pagina.finish();
    }
    doc.finish().map_err(|e| format!("no se pudo escribir el PDF: {e:?}"))
}

struct Pintor<'l> {
    lib: &'l Libreria,
    recursos: Arc<Recursos>,
    fuentes: HashMap<usize, Option<Font>>,
    imagenes: HashMap<Arc<str>, Option<krilla::image::Image>>,
    total: usize,
    enlaces: Vec<(Rect, Arc<str>)>,
}

fn color(c: Color) -> rgb::Color {
    rgb::Color::new(c.r, c.g, c.b)
}

fn alfa(a: u8) -> NormalizedF32 {
    NormalizedF32::new(a as f32 / 255.0).unwrap_or(NormalizedF32::ONE)
}

fn relleno_solido(c: Color) -> Fill {
    Fill { paint: color(c).into(), opacity: alfa(c.a), rule: FillRule::NonZero }
}

fn paradas(p: &[(f32, Color)]) -> Vec<Stop> {
    p.iter()
        .map(|(o, c)| Stop { offset: NormalizedF32::new(o.clamp(0.0, 1.0)).unwrap(), color: color(*c).into(), opacity: alfa(c.a) })
        .collect()
}

fn relleno_de(r: &Relleno, caja: Rect, regla: FillRule) -> Fill {
    let paint: Paint = match r {
        Relleno::Solido(c) => return Fill { rule: regla, ..relleno_solido(*c) },
        Relleno::Lineal { paradas: p, angulo } if p.len() >= 2 => {
            let (s, c) = angulo.to_radians().sin_cos();
            let (cx, cy) = (caja.x + caja.ancho / 2.0, caja.y + caja.alto / 2.0);
            let l = (caja.ancho * c.abs() + caja.alto * s.abs()) / 2.0;
            LinearGradient {
                x1: cx - c * l,
                y1: cy - s * l,
                x2: cx + c * l,
                y2: cy + s * l,
                transform: Transform::identity(),
                spread_method: SpreadMethod::Pad,
                stops: paradas(p),
                anti_alias: false,
            }
            .into()
        }
        Relleno::Radial { paradas: p } if p.len() >= 2 => {
            let (cx, cy) = (caja.x + caja.ancho / 2.0, caja.y + caja.alto / 2.0);
            RadialGradient {
                fx: cx,
                fy: cy,
                fr: 0.0,
                cx,
                cy,
                cr: (caja.ancho.max(caja.alto)) / 2.0 * std::f32::consts::SQRT_2,
                transform: Transform::identity(),
                spread_method: SpreadMethod::Pad,
                stops: paradas(p),
                anti_alias: false,
            }
            .into()
        }
        otro => return Fill { rule: regla, ..relleno_solido(otro.color_medio()) },
    };
    Fill { paint, opacity: NormalizedF32::ONE, rule: regla }
}

fn trazo_de(t: &Trazo) -> Stroke {
    let w = t.grosor.max(0.1);
    let dash = match t.discontinuo {
        Discontinuo::Solida => None,
        Discontinuo::Rayas => Some(vec![4.0 * w, 3.0 * w]),
        Discontinuo::Puntos => Some(vec![w, 2.0 * w]),
        Discontinuo::RayaPunto => Some(vec![4.0 * w, 2.0 * w, w, 2.0 * w]),
    };
    Stroke {
        paint: color(t.color).into(),
        width: w,
        opacity: alfa(t.color.a),
        line_cap: if t.discontinuo == Discontinuo::Puntos { LineCap::Round } else { LineCap::Butt },
        dash: dash.map(|array| StrokeDash { array, offset: 0.0 }),
        ..Default::default()
    }
}

fn tinte(c: Color, s: Sombra) -> Color {
    let f = |v: u8, k: f32| -> u8 { (v as f32 * k).clamp(0.0, 255.0) as u8 };
    let l = |v: u8, k: f32| -> u8 { (v as f32 + (255.0 - v as f32) * k).clamp(0.0, 255.0) as u8 };
    match s {
        Sombra::Oscura => Color { r: f(c.r, 0.6), g: f(c.g, 0.6), b: f(c.b, 0.6), a: c.a },
        Sombra::OscuraSuave => Color { r: f(c.r, 0.8), g: f(c.g, 0.8), b: f(c.b, 0.8), a: c.a },
        Sombra::Clara => Color { r: l(c.r, 0.4), g: l(c.g, 0.4), b: l(c.b, 0.4), a: c.a },
        Sombra::ClaraSuave => Color { r: l(c.r, 0.2), g: l(c.g, 0.2), b: l(c.b, 0.2), a: c.a },
        _ => c,
    }
}

fn camino(figuras: &[&Figura]) -> Option<krilla::geom::Path> {
    let mut pb = PathBuilder::new();
    for f in figuras {
        pb.move_to(f.inicio.0, f.inicio.1);
        for t in &f.tramos {
            match t {
                TramoTrayecto::Linea(x, y) => pb.line_to(*x, *y),
                TramoTrayecto::Bezier(a, b, c) => pb.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1),
            }
        }
        if f.cerrada {
            pb.close();
        }
    }
    pb.finish()
}

fn caja_de(figuras: &[Figura]) -> Rect {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut ver = |x: f32, y: f32| {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    };
    for f in figuras {
        ver(f.inicio.0, f.inicio.1);
        for t in &f.tramos {
            match t {
                TramoTrayecto::Linea(x, y) => ver(*x, *y),
                TramoTrayecto::Bezier(a, b, c) => {
                    ver(a.0, a.1);
                    ver(b.0, b.1);
                    ver(c.0, c.1);
                }
            }
        }
    }
    if x0 > x1 { Rect::default() } else { Rect::nuevo(x0, y0, x1 - x0, y1 - y0) }
}

/// Qué es una imagen por sus primeros bytes.
pub fn tipo_imagen(b: &[u8]) -> &'static str {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        "png"
    } else if b.starts_with(&[0xFF, 0xD8]) {
        "jpeg"
    } else if b.starts_with(b"GIF8") {
        "gif"
    } else if b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        "webp"
    } else if b.starts_with(b"BM") {
        "bmp"
    } else if b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") {
        "tiff"
    } else if b.starts_with(&[1, 0, 0, 0]) && b.len() > 44 && &b[40..44] == b" EMF" {
        "emf"
    } else if b.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) || b.starts_with(&[1, 0, 9, 0]) {
        "wmf"
    } else if b.windows(4).take(256).any(|w| w == b"<svg") {
        "svg"
    } else {
        ""
    }
}

impl Pintor<'_> {
    fn fuente(&mut self, cara: usize) -> Option<Font> {
        if let Some(f) = self.fuentes.get(&cara) {
            return f.clone();
        }
        let c = self.lib.cara(cara);
        let f = Font::new(krilla::Data::from(c.datos), c.indice);
        self.fuentes.insert(cara, f.clone());
        f
    }

    fn imagen(&mut self, id: &Arc<str>) -> Option<krilla::image::Image> {
        if let Some(i) = self.imagenes.get(id) {
            return i.clone();
        }
        let i = self.recursos.bytes(id).and_then(|b| {
            let datos = || krilla::Data::from(b.to_vec());
            match tipo_imagen(&b) {
                "png" => krilla::image::Image::from_png(datos(), true).ok(),
                "jpeg" => krilla::image::Image::from_jpeg(datos(), true).ok(),
                "gif" => krilla::image::Image::from_gif(datos(), true).ok(),
                "webp" => krilla::image::Image::from_webp(datos(), true).ok(),
                "bmp" | "tiff" => {
                    let img = image::load_from_memory(&b).ok()?.to_rgba8();
                    let (w, h) = img.dimensions();
                    Some(krilla::image::Image::from_rgba8(img.into_raw(), w, h))
                }
                _ => None,
            }
        });
        self.imagenes.insert(id.clone(), i.clone());
        i
    }

    fn hoja(&mut self, s: &mut Surface, p: &Pagina) {
        if let Some(f) = &p.fondo {
            let caja = Rect::nuevo(0.0, 0.0, p.ancho, p.alto);
            if let Some(path) = KRect::from_xywh(0.0, 0.0, p.ancho, p.alto).map(|r| {
                let mut pb = PathBuilder::new();
                pb.push_rect(r);
                pb.finish()
            }).flatten() {
                s.set_fill(Some(relleno_de(f, caja, FillRule::NonZero)));
                s.set_stroke(None);
                s.draw_path(&path);
            }
        }
        for e in &p.elementos {
            self.elemento(s, e, (0.0, 0.0));
        }
    }

    /// `desplazamiento`: lo que suman los grupos de encima, solo para colocar los enlaces.
    fn elemento(&mut self, s: &mut Surface, e: &Elemento, d: (f32, f32)) {
        match e {
            Elemento::Texto(t) => self.texto(s, t, d),
            Elemento::Rect { rect, relleno, borde } => {
                let Some(r) = KRect::from_xywh(rect.x, rect.y, rect.ancho.max(0.01), rect.alto.max(0.01)) else { return };
                let mut pb = PathBuilder::new();
                pb.push_rect(r);
                let Some(path) = pb.finish() else { return };
                s.set_fill(relleno.as_ref().map(|f| relleno_de(f, *rect, FillRule::NonZero)));
                s.set_stroke(borde.as_ref().map(trazo_de));
                if relleno.is_some() || borde.is_some() {
                    s.draw_path(&path);
                }
            }
            Elemento::Linea { desde, hasta, trazo } => {
                let mut pb = PathBuilder::new();
                pb.move_to(desde.0, desde.1);
                pb.line_to(hasta.0, hasta.1);
                if let Some(path) = pb.finish() {
                    s.set_fill(None);
                    s.set_stroke(Some(trazo_de(trazo)));
                    s.draw_path(&path);
                }
            }
            Elemento::Imagen { id, rect, recorte, opacidad } => {
                let Some(img) = self.imagen(id) else { return };
                let mut r = *rect;
                let recortar = recorte.is_some_and(|c| c.iter().any(|v| v.abs() > 1e-4));
                if recortar {
                    let c = recorte.unwrap();
                    let (fw, fh) = ((1.0 - c[0] - c[2]).max(0.01), (1.0 - c[1] - c[3]).max(0.01));
                    let (w, h) = (rect.ancho / fw, rect.alto / fh);
                    r = Rect::nuevo(rect.x - c[0] * w, rect.y - c[1] * h, w, h);
                    if let Some(clip) = KRect::from_xywh(rect.x, rect.y, rect.ancho, rect.alto).and_then(|k| {
                        let mut pb = PathBuilder::new();
                        pb.push_rect(k);
                        pb.finish()
                    }) {
                        s.push_clip_path(&clip, &FillRule::NonZero);
                    }
                }
                let op = *opacidad < 0.999;
                if op {
                    s.push_opacity(NormalizedF32::new(opacidad.clamp(0.0, 1.0)).unwrap());
                }
                s.push_transform(&Transform::from_translate(r.x, r.y));
                if let Some(sz) = Size::from_wh(r.ancho.max(0.01), r.alto.max(0.01)) {
                    s.draw_image(img, sz);
                }
                s.pop();
                if op {
                    s.pop();
                }
                if recortar {
                    s.pop();
                }
            }
            Elemento::Trayecto { figuras, relleno, borde } => {
                let caja = caja_de(figuras);
                let base = relleno.as_ref().map(|r| r.color_medio());
                let normales: Vec<&Figura> = figuras.iter().filter(|f| f.rellenar && matches!(f.sombra, Sombra::Ninguna)).collect();
                if let (Some(r), false) = (relleno, normales.is_empty()) {
                    if let Some(p) = camino(&normales) {
                        s.set_fill(Some(relleno_de(r, caja, FillRule::EvenOdd)));
                        s.set_stroke(None);
                        s.draw_path(&p);
                    }
                }
                for f in figuras.iter().filter(|f| f.rellenar && !matches!(f.sombra, Sombra::Ninguna)) {
                    let (Some(c), Some(p)) = (base, camino(&[f])) else { continue };
                    s.set_fill(Some(relleno_solido(tinte(c, f.sombra))));
                    s.set_stroke(None);
                    s.draw_path(&p);
                }
                if let Some(b) = borde {
                    let trazar: Vec<&Figura> = figuras.iter().filter(|f| f.trazar).collect();
                    if let Some(p) = camino(&trazar) {
                        s.set_fill(None);
                        s.set_stroke(Some(trazo_de(b)));
                        s.draw_path(&p);
                    }
                }
            }
            Elemento::Grupo { transformada: m, recorte, elementos } => {
                s.push_transform(&Transform::from_row(m[0], m[1], m[2], m[3], m[4], m[5]));
                let clip = recorte.and_then(|r| KRect::from_xywh(r.x, r.y, r.ancho.max(0.01), r.alto.max(0.01))).and_then(|k| {
                    let mut pb = PathBuilder::new();
                    pb.push_rect(k);
                    pb.finish()
                });
                if let Some(c) = &clip {
                    s.push_clip_path(c, &FillRule::NonZero);
                }
                for e in elementos {
                    self.elemento(s, e, (d.0 + m[4], d.1 + m[5]));
                }
                if clip.is_some() {
                    s.pop();
                }
                s.pop();
            }
            Elemento::Efecto { efectos, elementos } => {
                // Las sombras exteriores sencillas se imitan con una copia desplazada y
                // transparente; el resto de efectos (brillo, borde suave) no cambia lo legible.
                for ef in efectos {
                    if let ucx_modelo::Efecto::SombraExterior { color: c, dx, dy, .. } = ef {
                        s.push_opacity(alfa(c.a.min(90)));
                        s.push_transform(&Transform::from_translate(*dx, *dy));
                        for e in elementos {
                            if !matches!(e, Elemento::Texto(_)) {
                                self.elemento(s, &silueta(e, *c), d);
                            }
                        }
                        s.pop();
                        s.pop();
                    }
                }
                for e in elementos {
                    self.elemento(s, e, d);
                }
            }
        }
    }

    fn texto(&mut self, s: &mut Surface, t: &Texto, d: (f32, f32)) {
        let contenido: std::borrow::Cow<str> = match t.campo {
            Some(Campo::TotalPaginas) => self.total.to_string().into(),
            _ => ucx_fuentes::sin_pua(&t.texto),
        };
        if contenido.trim().is_empty() && t.subrayado.is_none() {
            return;
        }
        let tam = t.letra.tam.max(0.1);
        let eleccion = self.lib.elegir(&t.letra);
        // Avances naturales de cada carácter, con el interletrado y el justificado.
        let mut av = Vec::with_capacity(contenido.len());
        self.lib.avances(&contenido, &t.letra, &mut av);
        let chars: Vec<(usize, char)> = contenido.char_indices().collect();
        for (i, (_, c)) in chars.iter().enumerate() {
            av[i] += t.espaciado + if *c == ' ' { t.extra_espacio } else { 0.0 };
        }
        let natural: f32 = av.iter().sum();
        // Repartir para llegar al ancho del original (si se sabe y difiere).
        if t.ancho > 0.0 && natural > 0.0 && (natural - t.ancho).abs() > 0.25 && t.campo.is_none() {
            let k = t.ancho / natural;
            if (0.5..2.0).contains(&k) {
                for a in &mut av {
                    *a *= k;
                }
            }
        }
        let ancho_final: f32 = av.iter().sum();
        let cursiva = eleccion.cursiva_falsa;
        if cursiva {
            s.push_transform(&Transform::from_row(1.0, 0.0, -0.21, 1.0, 0.21 * t.y, 0.0));
        }
        s.set_fill(Some(relleno_solido(t.color)));
        s.set_stroke(if eleccion.negrita_falsa {
            Some(Stroke { paint: color(t.color).into(), width: tam * 0.035, opacity: alfa(t.color.a), ..Default::default() })
        } else {
            None
        });
        let mut x = t.x;
        for (cara, desde, hasta) in self.lib.trozos(&contenido, &t.letra) {
            let i0 = chars.partition_point(|(b, _)| *b < desde);
            let i1 = chars.partition_point(|(b, _)| *b < hasta);
            let trozo_ancho: f32 = av[i0..i1].iter().sum();
            let Some(fuente) = self.fuente(cara) else {
                x += trozo_ancho;
                continue;
            };
            let c = self.lib.cara(cara);
            let glifos: Vec<KrillaGlyph> = (i0..i1)
                .map(|i| {
                    let (b, ch) = chars[i];
                    let g = c.glifo(ch).map(|g| g.0).unwrap_or_else(|| c.glifo(' ').map(|g| g.0).unwrap_or(0));
                    KrillaGlyph {
                        glyph_id: GlyphId::new(g as u32),
                        text_range: (b - desde)..(b - desde + ch.len_utf8()),
                        x_advance: av[i] / tam,
                        x_offset: 0.0,
                        y_offset: 0.0,
                        y_advance: 0.0,
                        location: None,
                    }
                })
                .collect();
            s.draw_glyphs(Point::from_xy(x, t.y), &glifos, fuente, &contenido[desde..hasta], tam, false);
            x += trozo_ancho;
        }
        s.set_stroke(None);
        // Subrayado y tachado.
        let raya = |s: &mut Surface, y: f32, grosor: f32, dobles: bool| {
            let mut pb = PathBuilder::new();
            if let Some(r) = KRect::from_xywh(t.x, y, ancho_final.max(0.1), grosor) {
                pb.push_rect(r);
            }
            if dobles && let Some(r) = KRect::from_xywh(t.x, y + grosor * 2.0, ancho_final.max(0.1), grosor) {
                pb.push_rect(r);
            }
            if let Some(p) = pb.finish() {
                s.set_fill(Some(relleno_solido(t.color)));
                s.draw_path(&p);
            }
        };
        if let Some(sub) = t.subrayado {
            let g = tam * if sub == Subrayado::Grueso { 0.09 } else { 0.05 };
            raya(s, t.y + tam * 0.11, g, sub == Subrayado::Doble);
        }
        if t.tachado {
            raya(s, t.y - tam * 0.28, tam * 0.05, false);
        }
        if cursiva {
            s.pop();
        }
        if let Some(u) = &t.enlace {
            self.enlaces.push((Rect::nuevo(t.x + d.0, t.y + d.1 - tam * 0.9, ancho_final, tam * 1.15), u.clone()));
        }
    }
}

/// La silueta de un elemento en un color (para su sombra).
fn silueta(e: &Elemento, c: Color) -> Elemento {
    let c = Color { a: 255, ..c };
    match e {
        Elemento::Rect { rect, relleno, borde } => Elemento::Rect {
            rect: *rect,
            relleno: relleno.as_ref().map(|_| Relleno::Solido(c)),
            borde: borde.map(|b| Trazo { color: c, ..b }),
        },
        Elemento::Trayecto { figuras, relleno, borde } => Elemento::Trayecto {
            figuras: figuras.iter().map(|f| Figura { sombra: Sombra::Ninguna, ..f.clone() }).collect(),
            relleno: relleno.as_ref().map(|_| Relleno::Solido(c)),
            borde: borde.map(|b| Trazo { color: c, ..b }),
        },
        Elemento::Grupo { transformada, recorte, elementos } => {
            Elemento::Grupo { transformada: *transformada, recorte: *recorte, elementos: elementos.iter().map(|x| silueta(x, c)).collect() }
        }
        otro => otro.clone(),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use ucx_modelo::{Letra, Meta, Origen};

    #[test]
    fn una_hoja_con_texto_sale_como_pdf() {
        let lib = Libreria::nueva(false);
        let mut p = Pagina { ancho: 595.0, alto: 842.0, numero: 1, ..Default::default() };
        p.elementos.push(Elemento::Texto(Texto {
            x: 72.0,
            y: 100.0,
            letra: Letra::nueva("Calibri", 12.0),
            color: Color::NEGRO,
            texto: "Hola, señor ñandú — ∑ 中".into(),
            subrayado: Some(Subrayado::Simple),
            tachado: false,
            espaciado: 0.0,
            extra_espacio: 0.0,
            ancho: 0.0,
            campo: None,
            enlace: Some("https://example.com".into()),
        }));
        p.elementos.push(Elemento::Rect {
            rect: Rect::nuevo(72.0, 120.0, 200.0, 50.0),
            relleno: Some(Relleno::Lineal { paradas: vec![(0.0, Color::rgb(255, 0, 0)), (1.0, Color::rgb(0, 0, 255))], angulo: 0.0 }),
            borde: Some(Trazo::solido(Color::NEGRO, 1.0)),
        });
        let h = Hojas { paginas: vec![Arc::new(p)], recursos: Recursos::nuevo(), meta: Meta::default(), origen: Origen::Otro };
        let pdf = hojas_a_pdf(&h, &lib).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(pdf.len() > 1000);
    }
}
