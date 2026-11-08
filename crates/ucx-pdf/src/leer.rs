//! **PDF → hojas maquetadas**, con el intérprete de `hayro`.
//!
//! Un [`Device`] propio recibe lo que el PDF pinta, ya con todas sus transformaciones resueltas,
//! y lo pasa al modelo de hojas (origen arriba a la izquierda, en puntos):
//!
//! * **Glifos** → [`Texto`]: cada glifo trae su matriz completa (de ahí salen la línea base, el
//!   tamaño y el giro), su carácter Unicode (`ToUnicode`, la lista de glifos de Adobe o los
//!   nombres `uniXXXX`) y los datos de su letra (nombre PostScript, peso, cursiva, remates). Los
//!   glifos seguidos con el mismo estilo y en la misma línea base se juntan en un solo texto; los
//!   huecos que el PDF deja por posición (sin carácter de espacio) se convierten en espacios si
//!   son del tamaño de uno, o parten el texto si son mayores (columnas, tabulaciones).
//! * **Caminos** → [`Elemento::Rect`] si son rectángulos (la base de las tablas), [`Elemento::Linea`]
//!   si son un solo segmento, y [`Elemento::Trayecto`] si no.
//! * **Imágenes** → [`Elemento::Imagen`]: los JPEG se guardan tal cual (sin recomprimir); el resto
//!   se decodifica (JPEG 2000, JBIG2, CCITT, color indexado, CMYK...) a PNG con su transparencia.
//!
//! Las páginas se leen en paralelo: cada hilo abre el PDF por su cuenta (abrir solo lee la tabla
//! de referencias) y se queda con su trozo de páginas.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::hayro_syntax::Pdf;
use hayro_interpret::kurbo::{Affine, BezPath, PathEl, Point, Rect as KRect, Shape};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageData, ImageDrawProps, InterpreterCache, InterpreterSettings, Paint,
    SoftMask, interpret_page,
};

use ucx_modelo::{Color, Elemento, Figura, Hojas, Letra, Meta, Origen, Pagina, Rect, Recursos, Relleno, Texto, TramoTrayecto, Trazo};

/// Cómo leer.
#[derive(Debug, Clone, Default)]
pub struct OpcionesLectura {
    pub contrasena: Option<String>,
    /// Páginas (desde 0) a leer; vacío = todas.
    pub paginas: Vec<usize>,
    /// No leer imágenes (solo texto y vectores: más rápido para extraer tablas).
    pub sin_imagenes: bool,
}

/// Un glifo ya colocado en la hoja.
#[derive(Debug, Clone)]
struct GlifoPuesto {
    c: String,
    x: f32,
    y: f32,
    /// Avance en la hoja.
    ancho: f32,
    tam: f32,
    /// Ángulo de la línea base (radianes, en la hoja).
    angulo: f32,
    estilo: u32,
    invisible: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Estilo {
    familia: Arc<str>,
    negrita: bool,
    cursiva: bool,
    color: Color,
}

/// Lee un PDF entero a hojas.
pub fn pdf_a_hojas(bytes: &[u8], op: &OpcionesLectura) -> Result<Hojas, String> {
    let datos: Arc<Vec<u8>> = Arc::new(bytes.to_vec());
    let abrir = |d: Arc<Vec<u8>>| -> Result<Pdf, String> {
        let r = match &op.contrasena {
            Some(c) => Pdf::new_with_password(d, c),
            None => Pdf::new(d),
        };
        r.map_err(|e| format!("PDF no válido o cifrado: {e:?}"))
    };
    let pdf = abrir(datos.clone())?;
    let total = pdf.pages().len();
    let meta = {
        let m = pdf.metadata();
        let t = |b: &Option<Box<[u8]>>| b.as_ref().map(|b| texto_pdf(b)).filter(|s| !s.trim().is_empty());
        Meta { titulo: t(&m.title), autor: t(&m.author), asunto: t(&m.subject), creador: t(&m.creator), idioma: None }
    };
    drop(pdf);
    let indices: Vec<usize> = if op.paginas.is_empty() { (0..total).collect() } else { op.paginas.iter().copied().filter(|&i| i < total).collect() };
    let recursos = Recursos::nuevo();
    let hilos = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(indices.len().max(1)).min(8);
    let trozo = indices.len().div_ceil(hilos.max(1)).max(1);
    let resultados: Vec<Result<Vec<(usize, Pagina)>, String>> = std::thread::scope(|s| {
        let mut h = Vec::new();
        for parte in indices.chunks(trozo) {
            let datos = datos.clone();
            let recursos = recursos.clone();
            let op = op.clone();
            h.push(s.spawn(move || -> Result<Vec<(usize, Pagina)>, String> {
                let pdf = abrir(datos)?;
                let cache = InterpreterCache::new();
                let mut v = Vec::new();
                for &i in parte {
                    let p = &pdf.pages()[i];
                    v.push((i, leer_pagina(p, &cache, &recursos, &op, i as u32 + 1)));
                }
                Ok(v)
            }));
        }
        h.into_iter().map(|x| x.join().unwrap_or_else(|_| Err("fallo al leer una página".into()))).collect()
    });
    let mut paginas: Vec<(usize, Pagina)> = Vec::new();
    for r in resultados {
        paginas.extend(r?);
    }
    paginas.sort_by_key(|p| p.0);
    Ok(Hojas { paginas: paginas.into_iter().map(|p| Arc::new(p.1)).collect(), recursos, meta, origen: Origen::Pdf })
}

/// Los textos de la información del PDF: UTF-16 con BOM o PDFDocEncoding (≈ Latin-1).
fn texto_pdf(b: &[u8]) -> String {
    if b.starts_with(&[0xFE, 0xFF]) {
        let u: Vec<u16> = b[2..].chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u)
    } else if let Ok(s) = std::str::from_utf8(b) {
        s.to_string()
    } else {
        b.iter().map(|&c| c as char).collect()
    }
}

fn leer_pagina<'a>(p: &'a hayro_interpret::hayro_syntax::page::Page<'a>, cache: &InterpreterCache<'a>, recursos: &Arc<Recursos>, op: &OpcionesLectura, numero: u32) -> Pagina {
    let (w, h) = p.render_dimensions();
    let t = p.initial_transform(true);
    let inicial: Affine = hayro_interpret::util::TransformExt::to_kurbo(&t);
    let ajustes = InterpreterSettings { font_resolver: InterpreterSettings::default().font_resolver, ..Default::default() };
    let mut ctx = Context::new(inicial, KRect::new(0.0, 0.0, w as f64, h as f64), cache, p.xref(), ajustes);
    let mut d = Recolector {
        glifos: Vec::new(),
        estilos: Vec::new(),
        elementos: Vec::new(),
        recursos: recursos.clone(),
        recortes: vec![KRect::new(-1.0, -1.0, w as f64 + 1.0, h as f64 + 1.0)],
        opacidades: vec![1.0],
        sin_imagenes: op.sin_imagenes,
        imagenes: HashMap::new(),
        orden: Vec::new(),
    };
    interpret_page(p, &mut ctx, &mut d);
    let elementos = d.terminar();
    Pagina { ancho: w, alto: h, fondo: None, elementos, numero }
}

/// Lo que se va pintando, en orden: un glifo o un elemento ya hecho.
enum Pieza {
    Glifo(usize),
    Elemento(usize),
}

struct Recolector {
    glifos: Vec<GlifoPuesto>,
    estilos: Vec<Estilo>,
    elementos: Vec<Elemento>,
    recursos: Arc<Recursos>,
    recortes: Vec<KRect>,
    opacidades: Vec<f32>,
    sin_imagenes: bool,
    /// Imágenes ya vistas (por su contenido): un logotipo en cada hoja se guarda una vez.
    imagenes: HashMap<u64, Arc<str>>,
    orden: Vec<Pieza>,
}

fn color_de(p: &Paint<'_>, opacidad: f32) -> Color {
    match p {
        Paint::Color(c) => {
            let [r, g, b, a] = c.to_rgba().to_rgba8();
            Color { r, g, b, a: (a as f32 * opacidad).round() as u8 }
        }
        // Un patrón (degradado, trama): su color medio no se sabe sin pintarlo; gris claro.
        Paint::Pattern(_) => Color { r: 200, g: 200, b: 200, a: (255.0 * opacidad) as u8 },
    }
}

impl Recolector {
    fn opacidad(&self) -> f32 {
        *self.opacidades.last().unwrap_or(&1.0)
    }

    fn recorte(&self) -> KRect {
        *self.recortes.last().unwrap()
    }

    fn estilo(&mut self, e: Estilo) -> u32 {
        if let Some(i) = self.estilos.iter().position(|x| *x == e) {
            return i as u32;
        }
        self.estilos.push(e);
        (self.estilos.len() - 1) as u32
    }

    fn poner(&mut self, e: Elemento) {
        self.elementos.push(e);
        self.orden.push(Pieza::Elemento(self.elementos.len() - 1));
    }

    fn guardar_imagen(&mut self, bytes: Vec<u8>) -> Arc<str> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytes.len().hash(&mut h);
        bytes[..bytes.len().min(65536)].hash(&mut h);
        bytes[bytes.len().saturating_sub(4096)..].hash(&mut h);
        let k = h.finish();
        if let Some(id) = self.imagenes.get(&k) {
            return id.clone();
        }
        let id: Arc<str> = Arc::from(format!("img{k:016x}"));
        self.recursos.poner(id.clone(), Arc::from(bytes));
        self.imagenes.insert(k, id.clone());
        id
    }

    /// Junta los glifos en textos y lo deja todo en el orden en que se pintó.
    fn terminar(self) -> Vec<Elemento> {
        let Recolector { glifos, estilos, elementos, orden, .. } = self;
        let mut out: Vec<Elemento> = Vec::with_capacity(elementos.len() + glifos.len() / 4);
        let mut elementos: Vec<Option<Elemento>> = elementos.into_iter().map(Some).collect();
        let mut actual: Option<(Texto, f32, u32, f32, f32)> = None; // (texto, fin x, estilo, ángulo, fin sin espacios)
        let cerrar = |a: &mut Option<(Texto, f32, u32, f32, f32)>, out: &mut Vec<Elemento>| {
            if let Some((mut t, _, _, ang, util)) = a.take() {
                t.ancho = (util - t.x).max(0.0);
                let recortado = t.texto.trim_end().len();
                t.texto.truncate(recortado);
                if t.texto.is_empty() {
                    return;
                }
                if ang.abs() > 0.01 {
                    // Texto girado: va en un grupo que lo gira alrededor de su origen.
                    let (s, c) = ang.sin_cos();
                    let (x, y) = (t.x, t.y);
                    t.x = 0.0;
                    t.y = 0.0;
                    out.push(Elemento::Grupo { transformada: [c, s, -s, c, x, y], recorte: None, elementos: vec![Elemento::Texto(t)] });
                } else {
                    out.push(Elemento::Texto(t));
                }
            }
        };
        for pieza in orden {
            match pieza {
                Pieza::Elemento(i) => {
                    cerrar(&mut actual, &mut out);
                    if let Some(e) = elementos[i].take() {
                        out.push(e);
                    }
                }
                Pieza::Glifo(i) => {
                    let g = &glifos[i];
                    if g.invisible && g.c.trim().is_empty() {
                        continue;
                    }
                    // Coordenadas a lo largo de la línea base (para texto girado).
                    let (s, c) = g.angulo.sin_cos();
                    let mut seguir = false;
                    if let Some((t, fin, est, ang, util)) = &mut actual {
                        let mismo = *est == g.estilo && (g.tam - t.letra.tam).abs() < 0.05 * t.letra.tam.max(1.0) && (g.angulo - *ang).abs() < 0.01;
                        // Distancia del glifo al final del texto, medida sobre la línea base.
                        let (fx, fy) = (t.x + (*fin - t.x) * c, t.y + (*fin - t.x) * s);
                        let (dx, dy) = (g.x - fx, g.y - fy);
                        let avance = dx * c + dy * s;
                        let lateral = -dx * s + dy * c;
                        if mismo && lateral.abs() < 0.12 * g.tam && avance > -0.35 * g.tam {
                            if avance < 0.13 * g.tam || t.texto.ends_with(' ') || g.c.starts_with(' ') {
                                seguir = true;
                            } else if avance < 0.9 * g.tam {
                                t.texto.push(' ');
                                seguir = true;
                            }
                        }
                        if seguir {
                            t.texto.push_str(&g.c);
                            *fin += avance.max(0.0) + g.ancho;
                            if !g.c.trim().is_empty() {
                                *util = *fin;
                            }
                        }
                    }
                    if !seguir {
                        cerrar(&mut actual, &mut out);
                        if g.c.trim().is_empty() {
                            continue;
                        }
                        let e = &estilos[g.estilo as usize];
                        let mut letra = Letra::nueva(&e.familia, g.tam);
                        letra.negrita = e.negrita;
                        letra.cursiva = e.cursiva;
                        let t = Texto {
                            x: g.x,
                            y: g.y,
                            letra,
                            color: if g.invisible { Color { a: 0, ..e.color } } else { e.color },
                            texto: g.c.trim_start().to_string(),
                            subrayado: None,
                            tachado: false,
                            espaciado: 0.0,
                            extra_espacio: 0.0,
                            ancho: 0.0,
                            campo: None,
                            enlace: None,
                        };
                        if t.texto.is_empty() {
                            continue;
                        }
                        // `fin` se mide a lo largo de la línea base, desde `t.x`.
                        let fin = g.x + g.ancho;
                        actual = Some((t, fin, g.estilo, g.angulo, fin));
                    }
                }
            }
        }
        cerrar(&mut actual, &mut out);
        out
    }
}

fn a_figuras(path: &BezPath) -> Vec<Figura> {
    let mut v: Vec<Figura> = Vec::new();
    let mut ultimo = (0.0f32, 0.0f32);
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                ultimo = (p.x as f32, p.y as f32);
                v.push(Figura { inicio: ultimo, tramos: Vec::new(), cerrada: false, rellenar: true, trazar: true, ..Default::default() });
            }
            PathEl::LineTo(p) => {
                if v.is_empty() {
                    v.push(Figura { inicio: ultimo, rellenar: true, trazar: true, ..Default::default() });
                }
                ultimo = (p.x as f32, p.y as f32);
                v.last_mut().unwrap().tramos.push(TramoTrayecto::Linea(ultimo.0, ultimo.1));
            }
            PathEl::QuadTo(q, p) => {
                let (x0, y0) = ultimo;
                let (qx, qy) = (q.x as f32, q.y as f32);
                let (px, py) = (p.x as f32, p.y as f32);
                let c1 = (x0 + 2.0 / 3.0 * (qx - x0), y0 + 2.0 / 3.0 * (qy - y0));
                let c2 = (px + 2.0 / 3.0 * (qx - px), py + 2.0 / 3.0 * (qy - py));
                if let Some(f) = v.last_mut() {
                    f.tramos.push(TramoTrayecto::Bezier(c1, c2, (px, py)));
                }
                ultimo = (px, py);
            }
            PathEl::CurveTo(a, b, p) => {
                ultimo = (p.x as f32, p.y as f32);
                if let Some(f) = v.last_mut() {
                    f.tramos.push(TramoTrayecto::Bezier((a.x as f32, a.y as f32), (b.x as f32, b.y as f32), ultimo));
                }
            }
            PathEl::ClosePath => {
                if let Some(f) = v.last_mut() {
                    f.cerrada = true;
                    ultimo = f.inicio;
                }
            }
        }
    }
    v.retain(|f| !f.tramos.is_empty());
    v
}

/// Si un camino es un rectángulo alineado con los ejes, su caja.
fn es_rectangulo(f: &[Figura]) -> Option<Rect> {
    if f.len() != 1 {
        return None;
    }
    let f = &f[0];
    let mut pts = vec![f.inicio];
    for t in &f.tramos {
        match t {
            TramoTrayecto::Linea(x, y) => pts.push((*x, *y)),
            _ => return None,
        }
    }
    if pts.len() == 5 && (pts[4].0 - pts[0].0).abs() < 0.01 && (pts[4].1 - pts[0].1).abs() < 0.01 {
        pts.pop();
    }
    if pts.len() != 4 {
        return None;
    }
    for i in 0..4 {
        let (a, b) = (pts[i], pts[(i + 1) % 4]);
        if (a.0 - b.0).abs() > 0.01 && (a.1 - b.1).abs() > 0.01 {
            return None;
        }
    }
    let x0 = pts.iter().map(|p| p.0).fold(f32::MAX, f32::min);
    let x1 = pts.iter().map(|p| p.0).fold(f32::MIN, f32::max);
    let y0 = pts.iter().map(|p| p.1).fold(f32::MAX, f32::min);
    let y1 = pts.iter().map(|p| p.1).fold(f32::MIN, f32::max);
    Some(Rect::nuevo(x0, y0, x1 - x0, y1 - y0))
}

fn escala(t: &Affine) -> f32 {
    let c = t.as_coeffs();
    ((c[0] * c[3] - c[1] * c[2]).abs().sqrt()) as f32
}

impl<'a> Device<'a> for Recolector {
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, draw_mode: &DrawMode) {
        let path = props.transform * path.clone();
        let caja = path.bounding_box();
        if !caja.overlaps(self.recorte().inflate(1.0, 1.0)) {
            return;
        }
        let figuras = a_figuras(&path);
        if figuras.is_empty() {
            return;
        }
        let op = self.opacidad();
        let color = color_de(&props.paint, op);
        let (relleno, borde) = match draw_mode {
            DrawMode::Fill(_) => (Some(color), None),
            DrawMode::Stroke(s) => (None, Some((color, s.line_width * escala(&props.transform), !s.dash_array.is_empty()))),
            DrawMode::FillAndStroke(_, s) => (Some(color), Some((color, s.line_width * escala(&props.transform), !s.dash_array.is_empty()))),
            DrawMode::Invisible => return,
        };
        let trazo = borde.map(|(c, g, rayas)| Trazo {
            color: c,
            grosor: g.max(0.1),
            discontinuo: if rayas { ucx_modelo::Discontinuo::Rayas } else { ucx_modelo::Discontinuo::Solida },
        });
        // Un rectángulo (lo más común: celdas, fondos, filetes) se queda como tal.
        if let Some(r) = es_rectangulo(&figuras) {
            // Recortado al área visible (las tablas largas se dibujan a veces enteras y se recortan).
            let rc = self.recorte();
            let x0 = r.x.max(rc.x0 as f32);
            let y0 = r.y.max(rc.y0 as f32);
            let x1 = r.derecha().min(rc.x1 as f32);
            let y1 = r.abajo().min(rc.y1 as f32);
            let r = if x1 >= x0 && y1 >= y0 { Rect::nuevo(x0, y0, x1 - x0, y1 - y0) } else { r };
            self.poner(Elemento::Rect { rect: r, relleno: relleno.map(Relleno::Solido), borde: trazo });
            return;
        }
        // Un solo segmento recto trazado: una línea.
        if relleno.is_none() && figuras.len() == 1 && figuras[0].tramos.len() == 1 && let (Some(t), TramoTrayecto::Linea(x, y)) = (trazo, figuras[0].tramos[0]) {
            self.poner(Elemento::Linea { desde: figuras[0].inicio, hasta: (x, y), trazo: t });
            return;
        }
        let mut figuras = figuras;
        for f in &mut figuras {
            f.rellenar = relleno.is_some();
            f.trazar = trazo.is_some();
        }
        self.poner(Elemento::Trayecto { figuras, relleno: relleno.map(Relleno::Solido), borde: trazo });
    }

    fn push_clip_path(&mut self, clip_path: &ClipPath) {
        let c = clip_path.path.bounding_box().intersect(self.recorte());
        self.recortes.push(c);
    }

    fn push_transparency_group(&mut self, opacity: f32, _mask: Option<SoftMask<'a>>, _blend_mode: BlendMode) {
        let o = self.opacidad() * opacity;
        self.opacidades.push(o);
    }

    fn draw_glyph_run(&mut self, glyph_run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, draw_mode: &DrawMode) {
        let invisible = matches!(draw_mode, DrawMode::Invisible);
        let color = color_de(&props.paint, self.opacidad());
        let recorte = self.recorte().inflate(2.0, 2.0);
        for g in glyph_run.glyphs() {
            let t = props.transform * g.transform();
            let o = t * Point::new(0.0, 0.0);
            if !recorte.contains(o) {
                continue;
            }
            let arriba = t * Point::new(0.0, 1000.0) - o;
            let derecha = t * Point::new(1000.0, 0.0) - o;
            let tam = arriba.hypot() as f32;
            if !(0.5..2000.0).contains(&tam) {
                continue;
            }
            let angulo = derecha.y.atan2(derecha.x) as f32;
            let escala_x = derecha.hypot() as f32 / tam.max(0.01);
            let avance = match &**g {
                Glyph::Outline(o) => o.advance_width().unwrap_or(0.0),
                Glyph::Type3(t) => t.advance_width().unwrap_or(0.0),
            };
            let ancho = avance * tam * escala_x / 1000.0;
            let c: String = match g.as_unicode() {
                Some(hayro_interpret::hayro_cmap::BfString::Char(c)) => c.to_string(),
                Some(hayro_interpret::hayro_cmap::BfString::String(s)) => s,
                None => {
                    let cc = g.char_code();
                    match char::from_u32(cc) {
                        // Sin ToUnicode ni nombre de glifo: el código como WinAnsi (lo más común en
                        // fuentes simples), o el carácter de sustitución si no es imprimible.
                        Some(c) if (0x20..0x7f).contains(&cc) || (0xa0..=0xff).contains(&cc) => c.to_string(),
                        _ => "\u{FFFD}".to_string(),
                    }
                }
            };
            let c = normalizar(&c);
            let (familia, negrita, cursiva) = match &**g {
                Glyph::Outline(o) => {
                    let m = o.font_meta();
                    let fd = o.font_data();
                    let ps = m.postscript_name.clone().or_else(|| fd.as_ref().and_then(|f| f.postscript_name.clone())).unwrap_or_default();
                    let mut flags = m.flags;
                    if let Some(f) = &fd {
                        if f.is_monospace {
                            flags |= 1;
                        }
                        if f.is_serif {
                            flags |= 2;
                        }
                        if f.is_italic {
                            flags |= 64;
                        }
                    }
                    let peso = m.weight.or(fd.as_ref().and_then(|f| f.weight));
                    ucx_fuentes::interpretar_fuente_pdf(&ps, flags, peso, m.italic_angle)
                }
                Glyph::Type3(_) => ("Arial".to_string(), false, false),
            };
            let estilo = self.estilo(Estilo { familia: Arc::from(familia.as_str()), negrita, cursiva, color });
            self.glifos.push(GlifoPuesto { c, x: o.x as f32, y: o.y as f32, ancho, tam, angulo, estilo, invisible });
            self.orden.push(Pieza::Glifo(self.glifos.len() - 1));
        }
    }

    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        if self.sin_imagenes {
            return;
        }
        let t = props.transform;
        // La imagen ocupa w × h en su espacio (el intérprete ya escaló el cuadrado unidad).
        let unidad = t * KRect::new(0.0, 0.0, image.width() as f64, image.height() as f64).to_path(0.1);
        let caja = unidad.bounding_box();
        let visible = caja.intersect(self.recorte());
        if visible.width() < 0.5 || visible.height() < 0.5 {
            return;
        }
        let c = t.as_coeffs();
        // hayro deja la fila 0 de la imagen en y = 0 de su espacio: va del revés si «abajo» sube.
        let volteada_v = c[3] < 0.0;
        let volteada_h = c[0] < 0.0;
        let opacidad = self.opacidad();
        let (w, h) = (image.width(), image.height());
        if w == 0 || h == 0 {
            return;
        }
        // Una imagen enorme pintada pequeña no hace falta a resolución completa: a 300 ppp basta.
        let objetivo = (((caja.width() / 72.0 * 300.0) as u32).clamp(1, w), ((caja.height() / 72.0 * 300.0) as u32).clamp(1, h));
        let mut png: Option<Vec<u8>> = None;
        match &image {
            Image::Raster(r) => {
                let s = r.stream();
                let es_jpeg = s.filters().iter().any(|f| matches!(f, hayro_interpret::hayro_syntax::Filter::DctDecode));
                let sin_mascara = !s.dict().contains_key(b"SMask") && !s.dict().contains_key(b"Mask") && !s.dict().contains_key(b"Decode");
                let cs_simple = match s.dict().get::<hayro_interpret::hayro_syntax::object::Name>(b"ColorSpace") {
                    Some(n) => matches!(n.as_ref(), b"DeviceRGB" | b"DeviceGray"),
                    None => false,
                };
                if es_jpeg && s.filters().len() == 1 && sin_mascara && cs_simple && !volteada_v && !volteada_h {
                    png = Some(s.raw_data().to_vec());
                } else {
                    r.with_rgba(
                        |datos, alfa| {
                            png = codificar_png(datos, alfa.map(|a| a.data), volteada_v, volteada_h);
                        },
                        Some(objetivo),
                    );
                }
            }
            Image::Stencil(st) => {
                st.with_stencil(
                    |luma, paint| {
                        let col = color_de(paint, 1.0);
                        let (w, h) = (luma.width, luma.height);
                        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
                        for v in &luma.data {
                            rgba.extend_from_slice(&[col.r, col.g, col.b, *v]);
                        }
                        png = codificar_png_rgba(rgba, w, h, volteada_v, volteada_h);
                    },
                    Some(objetivo),
                );
            }
        }
        let Some(bytes) = png else { return };
        let id = self.guardar_imagen(bytes);
        let r = Rect::nuevo(caja.x0 as f32, caja.y0 as f32, caja.width() as f32, caja.height() as f32);
        // Recorte: lo que queda fuera de la zona visible, en fracciones.
        let recorte = if visible != caja {
            let fw = caja.width().max(1e-6);
            let fh = caja.height().max(1e-6);
            Some([
                ((visible.x0 - caja.x0) / fw) as f32,
                ((visible.y0 - caja.y0) / fh) as f32,
                ((caja.x1 - visible.x1) / fw) as f32,
                ((caja.y1 - visible.y1) / fh) as f32,
            ])
        } else {
            None
        };
        let rect = if let Some(rc) = recorte {
            Rect::nuevo(visible.x0 as f32, visible.y0 as f32, visible.width() as f32, visible.height() as f32).max_si(rc, r)
        } else {
            r
        };
        self.poner(Elemento::Imagen { id, rect, recorte, opacidad });
    }

    fn pop_clip(&mut self) {
        if self.recortes.len() > 1 {
            self.recortes.pop();
        }
    }

    fn pop_transparency_group(&mut self) {
        if self.opacidades.len() > 1 {
            self.opacidades.pop();
        }
    }
}

trait MaxSi {
    fn max_si(self, rc: [f32; 4], original: Rect) -> Rect;
}

impl MaxSi for Rect {
    /// Con recorte, `Elemento::Imagen::rect` es la zona visible (como en `pixpin-office`).
    fn max_si(self, _rc: [f32; 4], _original: Rect) -> Rect {
        self
    }
}

/// Ligaduras y caracteres de presentación a su texto normal (ﬁ → fi), para buscar y editar.
fn normalizar(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{FB00}' => o.push_str("ff"),
            '\u{FB01}' => o.push_str("fi"),
            '\u{FB02}' => o.push_str("fl"),
            '\u{FB03}' => o.push_str("ffi"),
            '\u{FB04}' => o.push_str("ffl"),
            '\u{FB05}' | '\u{FB06}' => o.push_str("st"),
            '\u{00A0}' => o.push(' '),
            '\u{F020}'..='\u{F0FF}' => o.push(ucx_fuentes::simbolo(c)),
            '\u{0000}'..='\u{0008}' => {}
            c => o.push(c),
        }
    }
    o
}

fn voltear(px: &mut [u8], w: usize, h: usize, canales: usize, v: bool, hz: bool) {
    if v {
        let fila = w * canales;
        for y in 0..h / 2 {
            let (a, b) = px.split_at_mut((h - 1 - y) * fila);
            a[y * fila..(y + 1) * fila].swap_with_slice(&mut b[..fila]);
        }
    }
    if hz {
        for y in 0..h {
            for x in 0..w / 2 {
                for k in 0..canales {
                    px.swap((y * w + x) * canales + k, (y * w + (w - 1 - x)) * canales + k);
                }
            }
        }
    }
}

fn codificar_png(datos: ImageData, alfa: Option<Vec<u8>>, v: bool, hz: bool) -> Option<Vec<u8>> {
    let (w, h) = (datos.width(), datos.height());
    let (mut px, canales) = match datos {
        ImageData::Rgb(d) => (d.data, 3usize),
        ImageData::Luma(d) => (d.data, 1usize),
    };
    let opaca = alfa.as_ref().is_none_or(|a| a.iter().all(|&x| x == 255) || a.len() != (w * h) as usize);
    if opaca {
        voltear(&mut px, w as usize, h as usize, canales, v, hz);
        return png_de(&px, w, h, if canales == 3 { png::ColorType::Rgb } else { png::ColorType::Grayscale });
    }
    let a = alfa.unwrap();
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for i in 0..(w * h) as usize {
        if canales == 3 {
            rgba.extend_from_slice(&px[i * 3..i * 3 + 3]);
        } else {
            rgba.extend_from_slice(&[px[i], px[i], px[i]]);
        }
        rgba.push(a[i]);
    }
    codificar_png_rgba(rgba, w, h, v, hz)
}

fn codificar_png_rgba(mut rgba: Vec<u8>, w: u32, h: u32, v: bool, hz: bool) -> Option<Vec<u8>> {
    voltear(&mut rgba, w as usize, h as usize, 4, v, hz);
    png_de(&rgba, w, h, png::ColorType::Rgba)
}

fn png_de(px: &[u8], w: u32, h: u32, tipo: png::ColorType) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(tipo);
        e.set_depth(png::BitDepth::Eight);
        e.set_compression(png::Compression::Fast);
        let mut wr = e.write_header().ok()?;
        wr.write_image_data(px).ok()?;
    }
    Some(out)
}
