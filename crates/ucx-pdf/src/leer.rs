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
//!
//! **Segunda opinión** ([`crate::consenso`]): si hayro no abre el documento, entra en pánico en una
//! página, no saca glifos de ella o deja glifos con Unicode malo (U+FFFD, uso privado, vacío), se consulta el lector propio
//! (`lector-pdf`) para rescatar el texto o reparar esos caracteres.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::hayro_syntax::Pdf;
use hayro_interpret::kurbo::{Affine, BezPath, PathEl, Point, Rect as KRect, Shape};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageData, ImageDrawProps, InterpreterCache, InterpreterSettings, Paint,
    SoftMask, interpret_page,
};

use crate::perfil::Perfiles;
use crate::consenso::{self, Calidad, GlifoAjeno, Modo, Segundo};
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
    /// Lo bien que sabe hayro su carácter (los malos se consultan con el segundo lector).
    calidad: Calidad,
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
    let segundo = Segundo::nuevo(datos.clone(), op.contrasena.clone());
    let pdf = match catch_unwind(AssertUnwindSafe(|| abrir(datos.clone()))) {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => return rescatar_documento(&segundo, op).ok_or(e),
        Err(_) => return rescatar_documento(&segundo, op).ok_or_else(|| "PDF no válido: fallo al abrirlo".to_string()),
    };
    let total = pdf.pages().len();
    if total == 0 && let Some(h) = rescatar_documento(&segundo, op) {
        return Ok(h);
    }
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
    let resultados: Vec<Result<(Vec<(usize, Pagina)>, Perfiles), String>> = std::thread::scope(|s| {
        let mut h = Vec::new();
        for parte in indices.chunks(trozo) {
            let datos = datos.clone();
            let recursos = recursos.clone();
            let op = op.clone();
            let segundo = &segundo;
            h.push(s.spawn(move || -> Result<(Vec<(usize, Pagina)>, Perfiles), String> {
                let pdf = abrir(datos)?;
                let cache = InterpreterCache::new();
                let mut v = Vec::new();
                let mut perfiles = Perfiles::new();
                for &i in parte {
                    let p = &pdf.pages()[i];
                    v.push((i, leer_pagina(p, &cache, &recursos, &op, i, segundo, &mut perfiles)));
                }
                Ok((v, perfiles))
            }));
        }
        h.into_iter().map(|x| x.join().unwrap_or_else(|_| Err("fallo al leer una página".into()))).collect()
    });
    let mut paginas: Vec<(usize, Pagina)> = Vec::new();
    let mut perfiles = Vec::new();
    for r in resultados {
        let (v, p) = r?;
        paginas.extend(v);
        perfiles.push(p);
    }
    paginas.sort_by_key(|p| p.0);
    crate::perfil::corregir(perfiles, &mut paginas);
    consenso::informar();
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

fn leer_pagina<'a>(
    p: &'a hayro_interpret::hayro_syntax::page::Page<'a>,
    cache: &InterpreterCache<'a>,
    recursos: &Arc<Recursos>,
    op: &OpcionesLectura,
    indice: usize,
    segundo: &Segundo,
    perfiles: &mut Perfiles,
) -> Pagina {
    let (w, h) = p.render_dimensions();
    let t = p.initial_transform(true);
    let inicial: Affine = hayro_interpret::util::TransformExt::to_kurbo(&t);
    let ajustes = InterpreterSettings { font_resolver: InterpreterSettings::default().font_resolver, ..Default::default() };
    let mut d = Recolector::nuevo(recursos, w, h, op.sin_imagenes);
    d.indice = indice;
    d.perfiles = std::mem::take(perfiles);
    // Un pánico de hayro en una página no tumba el documento: se queda lo pintado hasta ahí y el
    // texto lo pone el segundo lector.
    let panico = catch_unwind(AssertUnwindSafe(|| {
        let mut ctx = Context::new(inicial, KRect::new(0.0, 0.0, w as f64, h as f64), cache, p.xref(), ajustes);
        interpret_page(p, &mut ctx, &mut d);
    }))
    .is_err();
    consultar(&mut d, segundo, indice, panico);
    *perfiles = std::mem::take(&mut d.perfiles);
    let elementos = d.terminar();
    Pagina { ancho: w, alto: h, fondo: None, elementos, numero: indice as u32 + 1 }
}

/// La segunda opinión sobre una página ya leída por hayro (ver [`crate::consenso`]).
fn consultar(d: &mut Recolector, segundo: &Segundo, indice: usize, panico: bool) {
    let modo = consenso::modo();
    if modo == Modo::No {
        return;
    }
    let dudosos = d.glifos.iter().filter(|g| g.calidad == Calidad::Mala).count();
    let vacia = d.glifos.is_empty();
    if !(panico || vacia || dudosos > 0 || modo == Modo::Siempre) {
        return;
    }
    let Some(ix) = segundo.glifos(indice) else { return };
    if panico || vacia {
        // Rescate: el texto de la página sale del segundo lector.
        if ix.letras() >= consenso::MIN_LETRAS && ix.glifos().len() > d.glifos.len() {
            d.glifos.clear();
            d.orden.retain(|p| !matches!(p, Pieza::Glifo(_)));
            for g in ix.glifos() {
                d.poner_ajeno(g);
            }
            consenso::PAGINAS_RESCATADAS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        return;
    }
    consenso::DUDOSOS.fetch_add(dudosos, std::sync::atomic::Ordering::Relaxed);
    let siempre = modo == Modo::Siempre;
    let con_actual = ix.con_actual();
    // Cada glifo del propio sirve a uno solo de hayro (una negrita falsa pinta dos veces el mismo).
    let mut usados = vec![false; ix.glifos().len()];
    let mut reparados = 0;
    for g in d.glifos.iter_mut() {
        if g.calidad != Calidad::Mala && !siempre && !con_actual {
            continue;
        }
        let Some(i) = ix.buscar_indice(g.x, g.y, g.tam) else { continue };
        if usados[i] {
            continue;
        }
        let a = &ix.glifos()[i];
        let nuevo = consenso::texto_actual(&g.c, a).map(|t| normalizar(&t)).or_else(|| {
            if g.calidad == Calidad::Mala || siempre { consenso::elegir(&g.c, g.calidad, &normalizar(&a.texto), siempre) } else { None }
        });
        if let Some(t) = nuevo {
            usados[i] = true;
            g.c = t;
            g.calidad = Calidad::Buena;
            reparados += 1;
        }
    }
    consenso::REPARADOS.fetch_add(reparados, std::sync::atomic::Ordering::Relaxed);
}

/// Cuando hayro no abre el documento (o no le ve páginas): las hojas, solo con texto, del segundo
/// lector. `None` si él tampoco puede o no encuentra texto (mejor el error de hayro que hojas vacías).
fn rescatar_documento(segundo: &Segundo, op: &OpcionesLectura) -> Option<Hojas> {
    if consenso::modo() == Modo::No {
        return None;
    }
    let total = segundo.num_paginas();
    if total == 0 {
        return None;
    }
    let indices: Vec<usize> = if op.paginas.is_empty() { (0..total).collect() } else { op.paginas.iter().copied().filter(|&i| i < total).collect() };
    let recursos = Recursos::nuevo();
    let mut paginas = Vec::with_capacity(indices.len());
    let mut letras = 0;
    for i in indices {
        let (w, h) = segundo.tamano(i)?;
        let mut d = Recolector::nuevo(&recursos, w, h, true);
        if let Some(ix) = segundo.glifos(i) {
            letras += ix.letras();
            for g in ix.glifos() {
                d.poner_ajeno(g);
            }
        }
        paginas.push(Arc::new(Pagina { ancho: w, alto: h, fondo: None, elementos: d.terminar(), numero: i as u32 + 1 }));
    }
    if letras < consenso::MIN_LETRAS {
        return None;
    }
    consenso::DOCUMENTOS_RESCATADOS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    consenso::informar();
    Some(Hojas { paginas, recursos, meta: Meta::default(), origen: Origen::Pdf })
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
    /// El último texto rellenado (primer glifo y cuántos): el modo 2 de PDF (`2 Tr`, relleno y
    /// contorno, la negrita falsa de Word y de ABBYY) pinta el mismo texto dos veces seguidas.
    ultimo_relleno: Option<(usize, usize)>,
    /// La página que se lee (desde 0).
    indice: usize,
    /// Los signos ya comprobados por su dibujo (ver [`otro_por_el_dibujo`]), por fuente y código.
    dibujos: HashMap<(String, u32), Option<char>>,
    /// Lo medido del dibujo de cada letra (ver [`crate::perfil`]).
    perfiles: Perfiles,
}

/// `UCX_PDF_GLIFOS=1`: escribe en stderr cada glifo leído (página, fuente, código, carácter, x, y,
/// cuerpo y avance), para comparar los caracteres con los de otros lectores
/// (`pruebas/fidelidad/auditar_caracteres.py`).
fn volcar_glifos() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var_os("UCX_PDF_GLIFOS").is_some())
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
    fn nuevo(recursos: &Arc<Recursos>, w: f32, h: f32, sin_imagenes: bool) -> Recolector {
        Recolector {
            glifos: Vec::new(),
            estilos: Vec::new(),
            elementos: Vec::new(),
            recursos: recursos.clone(),
            recortes: vec![KRect::new(-1.0, -1.0, w as f64 + 1.0, h as f64 + 1.0)],
            opacidades: vec![1.0],
            sin_imagenes,
            imagenes: HashMap::new(),
            orden: Vec::new(),
            ultimo_relleno: None,
            indice: 0,
            perfiles: Perfiles::new(),
            dibujos: HashMap::new(),
        }
    }

    /// Un glifo del segundo lector (sin color: negro; la letra, por el nombre de su fuente).
    fn poner_ajeno(&mut self, g: &GlifoAjeno) {
        let (familia, negrita, cursiva) = ucx_fuentes::interpretar_fuente_pdf(&g.fuente, 0, None, 0.0);
        let estilo = self.estilo(Estilo { familia: Arc::from(familia.as_str()), negrita: negrita || g.negrita, cursiva, color: Color::NEGRO });
        let c = normalizar(&g.texto);
        let calidad = consenso::calidad(&c);
        self.glifos.push(GlifoPuesto { c, x: g.x, y: g.y, ancho: g.ancho, tam: g.tam, angulo: g.angulo, estilo, invisible: g.invisible, calidad });
        self.orden.push(Pieza::Glifo(self.glifos.len() - 1));
    }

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
        let Recolector { mut glifos, estilos, elementos, orden, .. } = self;
        let mut out: Vec<Elemento> = Vec::with_capacity(elementos.len() + glifos.len() / 4);
        let mut elementos: Vec<Option<Elemento>> = elementos.into_iter().map(Some).collect();
        let mut actual: Option<(Texto, f32, u32, f32, f32, f32)> = None; // (texto, fin x, estilo, ángulo, fin sin espacios, fin a la antigua)
        let cerrar = |a: &mut Option<(Texto, f32, u32, f32, f32, f32)>, out: &mut Vec<Elemento>| {
            if let Some((mut t, _, _, ang, util, _)) = a.take() {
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
        componer_marcas(&mut glifos, &orden);
        let sueltas = separacion_de_letras(&glifos, &orden);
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
                    if g.invisible && g.c.trim().is_empty() || g.c.is_empty() {
                        continue;
                    }
                    // Coordenadas a lo largo de la línea base (para texto girado).
                    let (s, c) = g.angulo.sin_cos();
                    let mut seguir = false;
                    if let Some((t, fin, est, ang, util, viejo)) = &mut actual {
                        let mismo = *est == g.estilo && (g.tam - t.letra.tam).abs() < 0.05 * t.letra.tam.max(1.0) && (g.angulo - *ang).abs() < 0.01;
                        // Distancia del glifo al final del texto, medida sobre la línea base.
                        let (fx, fy) = (t.x + (*fin - t.x) * c, t.y + (*fin - t.x) * s);
                        let (dx, dy) = (g.x - fx, g.y - fy);
                        let avance = dx * c + dy * s;
                        let lateral = -dx * s + dy * c;
                        if mismo && lateral.abs() < 0.12 * g.tam && avance > -0.35 * g.tam {
                            // (Un espacio escrito no salta un hueco grande: en una fila de tabla
                            // hecha con Word cada celda acaba en un espacio, y sin este límite
                            // toda la fila se leería como un solo texto.)
                            // (Entre dos cifras, menos: son dos columnas de una tabla.)
                            let cifras = g.c.starts_with(|c: char| c.is_ascii_digit()) && t.texto.trim_end().ends_with(|c: char| c.is_ascii_digit());
                            let tope = if cifras { 0.9 } else { 1.5 } * g.tam;
                            // (Con las letras separadas a propósito, lo que pase de su separación.)
                            let hueco = avance - sueltas[i];
                            let con_espacio = t.texto.ends_with(' ') || g.c.starts_with(' ');
                            if hueco < 0.13 * g.tam || con_espacio && (hueco < tope || justificado(&glifos, i, avance, &t.texto)) {
                                seguir = true;
                            } else if hueco < 0.9 * g.tam {
                                t.texto.push(' ');
                                seguir = true;
                            }
                        }
                        if seguir {
                            t.texto.push_str(&g.c);
                            // El final: donde acaba este glifo. (No se acumulan los avances: con
                            // un espaciado entre letras negativo, `Tc`, que no se ve aquí, cada
                            // glifo empieza algo antes de donde acaba el anterior según su ancho,
                            // y sumando se iría comiendo los espacios entre palabras: «PARASER».
                            // Un acento o una marca estrecha que vuelve sobre su letra no lo
                            // retrasa.)
                            // (El ancho del texto, en cambio, se sigue midiendo como antes,
                            // sumando: es con lo que se ajustan los renglones al escribir.)
                            let avance_viejo = avance - (*viejo - *fin);
                            *viejo += avance_viejo.max(0.0) + g.ancho;
                            if g.ancho >= 0.25 * g.tam && avance < 0.0 {
                                *fin += avance + g.ancho;
                            } else {
                                *fin += avance.max(0.0) + g.ancho;
                            }
                            // (Sin pasarse: en una capa de texto de OCR, con glifos más anchos
                            // que su sitio, la suma se dispara y el renglón invade el canal.)
                            *viejo = viejo.min(*fin + 0.3 * g.tam);
                            if !g.c.trim().is_empty() {
                                *util = *viejo;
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
                        actual = Some((t, fin, g.estilo, g.angulo, fin, fin));
                    }
                }
            }
        }
        cerrar(&mut actual, &mut out);
        out
    }
}

/// Si el hueco `hueco` que hay antes del glifo `i`, tras un espacio escrito, es el de un renglón
/// justificado con pocas palabras: entre letras (no entre las cifras de dos columnas) y repetido
/// tras otro espacio del mismo renglón.
fn justificado(glifos: &[GlifoPuesto], i: usize, hueco: f32, antes: &str) -> bool {
    let g = &glifos[i];
    let letra = |c: Option<char>| c.is_some_and(|c| c.is_alphabetic() || ",.;:".contains(c));
    if hueco > 4.0 * g.tam || !letra(antes.trim_end().chars().last()) || !letra(g.c.chars().next()) {
        return false;
    }
    let mismo = |o: &GlifoPuesto| o.estilo == g.estilo && (o.y - g.y).abs() < 0.1 * g.tam && (o.angulo - g.angulo).abs() < 0.01;
    let igual = |w: &[GlifoPuesto]| w[0].c == " " && w[1].c != " " && mismo(&w[0]) && mismo(&w[1]) && (w[1].x - w[0].x - w[0].ancho - hueco).abs() < 0.08 * g.tam;
    let desde = i.saturating_sub(120);
    // (El propio hueco es la pareja `i - 1`, `i`.)
    glifos[desde..i].windows(2).any(igual) || glifos[i..glifos.len().min(i + 120)].windows(2).any(igual)
}

/// TeX pinta los acentos matemáticos (el sombrero de `\widehat`) y la raya de «≠» (`\not`) antes
/// que su letra y encima de ella; en Unicode la marca va detrás de la suya. Sin esto el acento
/// caía sobre la letra anterior y «≠» salía como «̸=».
fn componer_marcas(glifos: &mut [GlifoPuesto], orden: &[Pieza]) {
    use unicode_normalization::UnicodeNormalization;
    let ix: Vec<usize> = orden.iter().filter_map(|p| if let Pieza::Glifo(i) = p { Some(*i) } else { None }).collect();
    for w in ix.windows(2) {
        let (m, g) = (glifos[w[0]].clone(), &mut glifos[w[1]]);
        let mut cs = m.c.chars();
        let (Some(marca), None) = (cs.next(), cs.next()) else { continue };
        // El «©» de TeX es un círculo grande y una «c» dentro: un solo signo, no «©c».
        if marca == '©' && g.c == "c" && g.x > m.x && g.x + g.ancho < m.x + m.ancho && (g.y - m.y).abs() < g.tam {
            glifos[w[1]].c.clear();
            continue;
        }
        if !('\u{0300}'..='\u{036F}').contains(&marca) || g.c.trim().is_empty() {
            continue;
        }
        let (centro, ancho) = (m.x + m.ancho / 2.0, g.ancho.max(0.3 * g.tam));
        if (g.y - m.y).abs() < g.tam && centro > g.x - 0.35 * g.tam && centro < g.x + ancho + 0.1 * g.tam {
            let mut c = g.c.clone();
            c.insert(c.chars().next().map_or(0, char::len_utf8), marca);
            g.c = c.nfc().collect();
            // (Ya está en su letra: la marca suelta no pinta nada.)
            glifos[w[0]].c.clear();
        }
    }
}

/// La separación entre letras (`Tc`, el espaciado de un rótulo como «F E D E R A L») de cada
/// glifo, en puntos: 0 en el texto corriente. Sin ella, cada letra parecía una palabra. Se
/// reconoce porque en un trecho seguido *todas* las letras van igual de separadas; para no
/// confundirla con letras sueltas de verdad («a b c d»), el trecho tiene que llevar además
/// espacios escritos, o ser solo de letras más juntas que un espacio.
fn separacion_de_letras(glifos: &[GlifoPuesto], orden: &[Pieza]) -> Vec<f32> {
    let mut v = vec![0.0f32; glifos.len()];
    let mut trecho: Vec<usize> = Vec::new();
    let mut huecos: Vec<f32> = Vec::new();
    let cerrar = |trecho: &mut Vec<usize>, huecos: &mut Vec<f32>, v: &mut Vec<f32>| {
        if huecos.len() >= 4 {
            let tam = glifos[trecho[0]].tam;
            huecos.sort_by(f32::total_cmp);
            let (q, alto) = (huecos[huecos.len() / 5], huecos[huecos.len() * 4 / 5]);
            let espacios = trecho.iter().any(|&i| glifos[i].c == " ");
            let letras = trecho.iter().all(|&i| glifos[i].c.chars().all(|c| c.is_alphabetic() || c == ' '));
            if q > 0.1 * tam && alto - q < 0.12 * tam && (espacios || letras && q <= 0.22 * tam) {
                trecho.iter().for_each(|&i| v[i] = q);
            }
        }
        trecho.clear();
        huecos.clear();
    };
    for p in orden {
        let Pieza::Glifo(i) = *p else { continue };
        let g = &glifos[i];
        if let Some(&u) = trecho.last() {
            let a = &glifos[u];
            let (s, c) = a.angulo.sin_cos();
            let (dx, dy) = (g.x - a.x, g.y - a.y);
            let (hueco, lateral) = (dx * c + dy * s - a.ancho, -dx * s + dy * c);
            if a.estilo == g.estilo && (a.tam - g.tam).abs() < 0.05 * g.tam && (a.angulo - g.angulo).abs() < 0.01 && lateral.abs() < 0.12 * g.tam && (-0.35 * g.tam..0.9 * g.tam).contains(&hueco) {
                // (Entre letras o cifras: los puntos de guía de un índice, «. . . .», no cuentan.)
                let letra = |s: &str| s.chars().any(char::is_alphanumeric);
                if letra(&a.c) && letra(&g.c) {
                    huecos.push(hueco);
                }
            } else {
                cerrar(&mut trecho, &mut huecos, &mut v);
            }
        }
        trecho.push(i);
    }
    cerrar(&mut trecho, &mut huecos, &mut v);
    v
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
        // El contorno del texto que se acaba de rellenar (`2 Tr`): no es texto nuevo sino el mismo
        // engordado; sus glifos se marcan en negrita en vez de repetirse.
        if let (DrawMode::Stroke(_), Some((ini, n))) = (draw_mode, self.ultimo_relleno.take()) {
            let mismos = self.glifos.len() == ini + n && n > 0 && {
                let t = props.transform * glyph_run.glyphs().first().map(|g| g.transform()).unwrap_or_default();
                let o = t * Point::new(0.0, 0.0);
                let g0 = &self.glifos[ini];
                (o.x as f32 - g0.x).abs() < 0.5 && (o.y as f32 - g0.y).abs() < 0.5
            };
            if mismos {
                for i in ini..ini + n {
                    let mut e = self.estilos[self.glifos[i].estilo as usize].clone();
                    if !e.negrita {
                        e.negrita = true;
                        self.glifos[i].estilo = self.estilo(e);
                    }
                }
                return;
            }
        }
        let inicio = self.glifos.len();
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
            let (c, adivinado): (String, bool) = match g.as_unicode() {
                Some(hayro_interpret::hayro_cmap::BfString::Char(c)) => (c.to_string(), false),
                Some(hayro_interpret::hayro_cmap::BfString::String(s)) => (s, false),
                None => {
                    let cc = g.char_code();
                    match char::from_u32(cc) {
                        // Sin ToUnicode ni nombre de glifo: el código como WinAnsi (lo más común en
                        // fuentes simples), o el carácter de sustitución si no es imprimible.
                        Some(c) if (0x20..0x7f).contains(&cc) || (0xa0..=0xff).contains(&cc) => (c.to_string(), true),
                        _ => ("\u{FFFD}".to_string(), true),
                    }
                }
            };
            if volcar_glifos() {
                let ps = match &**g {
                    Glyph::Outline(o) => o.font_meta().postscript_name.clone().unwrap_or_default(),
                    Glyph::Type3(_) => "(Type3)".into(),
                };
                eprintln!("glifo\t{}\t{ps}\t{}\t{c}\t{:.2}\t{:.2}\t{tam:.2}\t{ancho:.2}", self.indice + 1, g.char_code(), o.x, o.y);
            }
            let mut c = normalizar(&caracter_de_letra(g, c));
            if let (Glyph::Outline(o), "¼" | "½" | "þ" | "ð" | "Þ" | "=" | ";" | ":" | "ffi" | "p" | "g") = (&**g, c.as_str()) {
                let ps = o.font_meta().postscript_name.clone().unwrap_or_default();
                let otro = *self.dibujos.entry((ps, g.char_code())).or_insert_with(|| otro_por_el_dibujo(&c, &o.outline()));
                match otro {
                    // (La prolongación de la raya de una raíz: no es texto.)
                    Some('\u{203E}') => continue,
                    Some(x) => c = x.to_string(),
                    None => {}
                }
            }
            let calidad = match consenso::calidad(&c) {
                Calidad::Buena if adivinado => Calidad::Adivinada,
                q => q,
            };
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
            let familia: Arc<str> = Arc::from(familia.as_str());
            if let (Glyph::Outline(o), Some(l)) = (&**g, c.chars().next()) {
                let p = self.perfiles.entry((familia.clone(), negrita, cursiva)).or_default();
                if p.falta(l) && c.len() == 1 {
                    p.medir(l, &o.outline());
                    p.flags |= o.font_meta().flags & 1;
                }
            }
            let estilo = self.estilo(Estilo { familia, negrita, cursiva, color });
            self.glifos.push(GlifoPuesto { c, x: o.x as f32, y: o.y as f32, ancho, tam, angulo, estilo, invisible, calidad });
            self.orden.push(Pieza::Glifo(self.glifos.len() - 1));
        }
        self.ultimo_relleno = if matches!(draw_mode, DrawMode::Fill(_)) { Some((inicio, self.glifos.len() - inicio)) } else { None };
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

/// El carácter de un glifo según la letra con que se pinta: en las de símbolos (Symbol, Wingdings)
/// un código de uso privado o tomado como Latin-1 («ü» por «✓») es otro carácter, distinto en
/// cada una; y en las matemáticas de TeX, las letras de pizarra y caligráficas.
fn caracter_de_letra(g: &Glyph<'_>, c: String) -> String {
    let Glyph::Outline(o) = g else { return c };
    let Some(ps) = o.font_meta().postscript_name.as_deref() else { return c };
    let mut cs = c.chars();
    let (Some(u), None) = (cs.next(), cs.next()) else { return c };
    if let Some(l) = ucx_fuentes::letra_de_tex(ps, u).or_else(|| ucx_fuentes::signo_de_tex(ps, g.char_code(), u)) {
        return l.to_string();
    }
    let n = u as u32;
    let symbol = ps.to_ascii_lowercase().starts_with("symbol");
    let codigo = match n {
        0xF021..=0xF0FF => n - 0xF000,
        // (Symbol sí da Unicode de verdad por los nombres de sus glifos: solo el uso privado.)
        0x21..=0xFF if !symbol => n,
        0xFFFD if !symbol => g.char_code(),
        _ => return c,
    };
    u8::try_from(codigo).ok().and_then(|b| ucx_fuentes::simbolo_de(ps, b)).map_or(c, |s| s.to_string())
}

/// Las fuentes de signos de las revistas (AdvP4C4E74 y compañía) llaman a sus glifos con el nombre
/// de otro: «¼» es un igual, «þ» un más, «ð» y «Þ» los paréntesis, «=» la barra. El PDF miente en
/// su texto (todos los lectores dan «M ¼ m1 þ m2»), pero el dibujo no: el carácter anunciado
/// tiene más trozos que el que se ve. Devuelve el que se ve, o `None` si es el anunciado.
fn otro_por_el_dibujo(c: &str, contorno: &BezPath) -> Option<char> {
    let trozos = contorno.elements().iter().filter(|e| matches!(e, PathEl::MoveTo(_))).count();
    let b = contorno.bounding_box();
    if trozos == 0 || b.area() < 1.0 {
        return None;
    }
    let esbelto = b.height() / b.width().max(1.0);
    match (c, trozos) {
        ("ffi", 1) if esbelto < 0.5 => Some('\u{203E}'),
        ("p", 1) => Some('√'),
        ("g", 1) if esbelto > 2.0 => Some('}'),
        ("½", 1) if esbelto > 2.0 => Some('['),
        ("¼", 2) if esbelto < 1.0 => Some('='),
        ("þ", 1) if (0.8..1.25).contains(&esbelto) => Some('+'),
        ("ð", 1) if esbelto > 2.0 => Some('('),
        ("Þ", 1) if esbelto > 2.0 => Some(')'),
        ("=", 1) if esbelto > 1.2 => Some('/'),
        (";", 1) => Some(','),
        (":", 1) if (0.8..1.25).contains(&esbelto) => Some('.'),
        _ => None,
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
            // El guion que se ve (en WinAnsi, el código 173 se pinta como un guion): como guion
            // blando desaparecería del texto en Word («well-known» → «wellknown»).
            '\u{00AD}' => o.push('-'),
            // Los ángulos (de `langle`), que Unicode tiene también como signos CJK, a todo lo ancho.
            '\u{2329}' => o.push('⟨'),
            '\u{232A}' => o.push('⟩'),
            '\u{F020}'..='\u{F0FF}' => o.push(ucx_fuentes::simbolo(c)),
            '\u{F8E5}'..='\u{F8FF}' => o.push(pieza_adobe(c)),
            '\u{0000}'..='\u{0008}' => {}
            // (Selectores de variante que da hayro a los operadores grandes de TeX: «∏\u{FE01}».)
            '\u{FE00}' | '\u{FE01}' => {}
            // Formas de presentación árabes (la letra ya en su forma inicial, media, final o
            // ligada): a sus letras de base, para que Word, LibreOffice o el navegador les den
            // forma (y se busquen).
            '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFE}' => {
                use unicode_normalization::UnicodeNormalization;
                o.extend(std::iter::once(c).nfkc());
            }
            c => o.push(c),
        }
    }
    // Un glifo de varias letras de derecha a izquierda (la ligadura لا) va con ellas en orden
    // lógico, pero el texto del PDF se lee en orden visual: se invierten (el análisis lo pone
    // todo en orden lógico al final).
    if o.chars().count() > 1 && ucx_modelo::bidi::tiene_rtl(&o) {
        return ucx_modelo::bidi::invertir_grupos(&o);
    }
    o
}

/// Los caracteres de uso privado de Adobe (F8E5–F8FF) que da la lista de glifos de Adobe a las
/// piezas de los paréntesis, corchetes y llaves grandes (CMEX, Symbol): a sus piezas de Unicode
/// (⎡ ⎢ ⎣ …), que sí se ven y se buscan.
fn pieza_adobe(c: char) -> char {
    match c {
        '\u{F8E5}' => '\u{203E}', // radicalex
        '\u{F8E6}' => '\u{23D0}', // arrowvertex
        '\u{F8E7}' => '\u{23AF}', // arrowhorizex
        '\u{F8E8}' => '®',
        '\u{F8E9}' => '©',
        '\u{F8EA}' => '™',
        '\u{F8EB}' => '\u{239B}', // parenlefttp
        '\u{F8EC}' => '\u{239C}',
        '\u{F8ED}' => '\u{239D}',
        '\u{F8EE}' => '\u{23A1}', // bracketlefttp
        '\u{F8EF}' => '\u{23A2}',
        '\u{F8F0}' => '\u{23A3}',
        '\u{F8F1}' => '\u{23A7}', // bracelefttp
        '\u{F8F2}' => '\u{23A8}',
        '\u{F8F3}' => '\u{23A9}',
        '\u{F8F4}' => '\u{23AA}', // braceex
        '\u{F8F5}' => '\u{23AE}', // integralex
        '\u{F8F6}' => '\u{239E}', // parenrighttp
        '\u{F8F7}' => '\u{239F}',
        '\u{F8F8}' => '\u{23A0}',
        '\u{F8F9}' => '\u{23A4}', // bracketrighttp
        '\u{F8FA}' => '\u{23A5}',
        '\u{F8FB}' => '\u{23A6}',
        '\u{F8FC}' => '\u{23AB}', // bracerighttp
        '\u{F8FD}' => '\u{23AC}',
        '\u{F8FE}' => '\u{23AD}',
        _ => c, // F8FF: el logotipo de Apple, sin equivalente
    }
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

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Los glifos de un texto, cada uno a `tc` puntos del final del anterior (letras de 6 pt).
    fn leido(texto: &str, tc: f32) -> String {
        let mut d = Recolector::nuevo(&Recursos::nuevo(), 600.0, 800.0, true);
        let estilo = d.estilo(Estilo { familia: Arc::from("Arial"), negrita: false, cursiva: false, color: Color::NEGRO });
        let mut x = 50.0;
        for c in texto.chars() {
            let ancho = if c == ' ' { 3.0 } else { 6.0 };
            d.glifos.push(GlifoPuesto { c: c.to_string(), x, y: 100.0, ancho, tam: 10.0, angulo: 0.0, estilo, invisible: false, calidad: Calidad::Buena });
            d.orden.push(Pieza::Glifo(d.glifos.len() - 1));
            x += ancho + tc;
        }
        d.terminar().iter().map(|e| if let Elemento::Texto(t) = e { t.texto.clone() } else { String::new() }).collect::<Vec<_>>().join("|")
    }

    #[test]
    fn un_signo_con_el_nombre_de_otro_se_lee_por_su_dibujo() {
        let caja = |x0: f64, y0: f64, x1: f64, y1: f64| KRect::new(x0, y0, x1, y1).to_path(0.1);
        let mut igual = caja(0.0, 100.0, 500.0, 150.0);
        igual.extend(caja(0.0, 300.0, 500.0, 350.0));
        assert_eq!(otro_por_el_dibujo("¼", &igual), Some('='));
        assert_eq!(otro_por_el_dibujo("=", &igual), None);
        assert_eq!(otro_por_el_dibujo("=", &caja(0.0, 0.0, 280.0, 700.0)), Some('/'));
        assert_eq!(otro_por_el_dibujo("ð", &caja(0.0, 0.0, 150.0, 900.0)), Some('('));
        assert_eq!(otro_por_el_dibujo(";", &igual), None);
    }

    #[test]
    fn las_marcas_van_con_su_letra() {
        let mut d = Recolector::nuevo(&Recursos::nuevo(), 600.0, 800.0, true);
        let estilo = d.estilo(Estilo { familia: Arc::from("Arial"), negrita: false, cursiva: false, color: Color::NEGRO });
        for (c, x, ancho) in [("a", 50.0, 5.0), ("\u{302}", 55.0, 5.0), ("m", 55.0, 8.0), ("\u{338}", 64.0, 0.0), ("=", 64.0, 7.0), ("b", 71.5, 5.0), ("©", 80.0, 10.0), ("c", 82.8, 4.4), ("2", 90.0, 5.0)] {
            d.glifos.push(GlifoPuesto { c: c.into(), x, y: 100.0, ancho, tam: 10.0, angulo: 0.0, estilo, invisible: false, calidad: Calidad::Buena });
            d.orden.push(Pieza::Glifo(d.glifos.len() - 1));
        }
        let Elemento::Texto(t) = &d.terminar()[0] else { panic!() };
        assert_eq!(t.texto, "am\u{302}≠b ©2");
    }

    #[test]
    fn un_rotulo_con_las_letras_separadas_conserva_sus_palabras() {
        assert_eq!(leido("FEDERAL RESERVE SYSTEM", 2.0), "FEDERAL RESERVE SYSTEM");
        assert_eq!(leido("FEDERAL RESERVE SYSTEM", 3.0), "FEDERAL RESERVE SYSTEM");
        assert_eq!(leido("CAPITULO", 1.8), "CAPITULO");
        // Letras y cifras sueltas de verdad: con sus espacios.
        assert_eq!(leido("abcdef", 2.8), "a b c d e f");
        assert_eq!(leido("12345678", 2.0), "1 2 3 4 5 6 7 8");
        assert_eq!(leido("texto corriente", 0.0), "texto corriente");
        assert_eq!(leido(". . . .", 2.0), ". . . .");
    }
}
