//! **Hojas → HTML/SVG exacto**, al estilo de pdf2htmlEX: cada hoja es una `<section>` de su
//! tamaño con un `<svg>` dentro, y en él cada cosa como lo que es —rectángulos, trayectos con
//! sus degradados, imágenes como `data:`, grupos con su transformada y su recorte— y **el texto
//! como texto de verdad** (`<text>`: se selecciona, se copia y se busca), en su línea base y
//! estirado con `textLength` al ancho que medía en el original.
//!
//! Las letras con que se pinta son **las mismas caras que elige el escritor de PDF**
//! (`Libreria::elegir` y `trozos`), incrustadas una vez cada una como `@font-face`, así la
//! página se ve igual en cualquier navegador aunque no tenga ni Calibri ni Carlito.
//!
//! Es el espejo de `ucx_pdf::escribir`: lo que allí es una operación de `krilla` aquí es un
//! elemento de SVG, con las mismas cuentas (avances, negrita y cursiva fingidas, subrayado).

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::sync::Arc;

use ucx_fuentes::{Libreria, Medidor};
use ucx_modelo::{Campo, Color, Discontinuo, Efecto, Elemento, Figura, Hojas, Pagina, Rect, Recursos, Relleno, Sombra, Subrayado, Texto, TramoTrayecto, Trazo};

use crate::comun::{base64, color_css, enlace_seguro, escapar, escapar_en, mime_imagen, num, num_en, pagina_web};
use crate::subconjunto;

/// Una cara incrustada: su nombre en el CSS y los caracteres que se pintan con ella.
struct CaraUsada {
    nombre: String,
    usados: Vec<char>,
    /// Si no se puede incrustar (colección con varias caras, archivo enorme): la familia pedida
    /// y el genérico, para que el navegador use la suya.
    reserva: Option<String>,
}

/// El que escribe: guarda lo que se comparte entre hojas (caras e imágenes).
struct Escritor<'l> {
    lib: &'l Libreria,
    recursos: Arc<Recursos>,
    total: usize,
    caras: BTreeMap<usize, CaraUsada>,
    /// id de la imagen → id del `<image>` en las definiciones comunes (o `None` si no se ve).
    imagenes: HashMap<Arc<str>, Option<String>>,
    defs_imagenes: String,
    /// Las definiciones de la hoja que se escribe (degradados, recortes, filtros).
    defs: String,
    prefijo: String,
    n: usize,
    /// `false`: el texto se pinta con la letra del navegador (los dibujos del HTML que refluye).
    incrustar: bool,
}

/// Lo que no se incrusta: más de esto es una letra CJK de sistema (decenas de megas).
const TOPE_DE_CARA: usize = 12 * 1024 * 1024;

impl<'l> Escritor<'l> {
    fn nuevo(h: &Hojas, lib: &'l Libreria) -> Escritor<'l> {
        Escritor {
            lib,
            recursos: h.recursos.clone(),
            total: h.paginas.len(),
            caras: BTreeMap::new(),
            imagenes: HashMap::new(),
            defs_imagenes: String::new(),
            defs: String::new(),
            prefijo: String::new(),
            n: 0,
            incrustar: true,
        }
    }

    fn id(&mut self, letra: char) -> String {
        self.n += 1;
        format!("{}{}{}", self.prefijo, letra, self.n)
    }

    /// El nombre CSS de la cara `i` (y se apunta que se usa con estos caracteres).
    fn cara(&mut self, i: usize, texto: &str, familia_pedida: &str) -> String {
        if !self.incrustar {
            return familia_generica(familia_pedida);
        }
        let c = self.caras.entry(i).or_insert_with(|| {
            let cara = self.lib.cara(i);
            let reserva = if cara.indice > 0 || cara.datos.len() > TOPE_DE_CARA {
                Some(familia_generica(familia_pedida))
            } else {
                None
            };
            CaraUsada { nombre: format!("ucx{i}"), usados: Vec::new(), reserva }
        });
        c.usados.extend(texto.chars().map(|c| if c == '\t' { ' ' } else { ucx_fuentes::simbolo(c) }));
        match &c.reserva {
            Some(r) => r.clone(),
            None => c.nombre.clone(),
        }
    }

    /// Los `@font-face` de las caras usadas (cada una una vez, sin los glifos que no se usan).
    fn estilo_de_letras(&self) -> String {
        let mut o = String::new();
        for (i, c) in &self.caras {
            if c.reserva.is_some() {
                continue;
            }
            let cara = self.lib.cara(*i);
            let mut usados = c.usados.clone();
            usados.sort_unstable();
            usados.dedup();
            let gids: Vec<u16> = usados.iter().filter_map(|&ch| cara.glifo(ch).map(|g| g.0)).collect();
            let datos = subconjunto::recortar(cara.datos, &gids).unwrap_or_else(|| cara.datos.to_vec());
            let (mime, formato) = if datos.starts_with(b"OTTO") { ("font/otf", "opentype") } else { ("font/ttf", "truetype") };
            let _ = write!(o, "@font-face{{font-family:\"{}\";src:url(data:{mime};base64,{}) format(\"{formato}\");font-display:block}}\n", c.nombre, base64(&datos));
        }
        o
    }

    /// El id del `<image>` común de una imagen de los recursos.
    fn imagen(&mut self, id: &Arc<str>) -> Option<String> {
        if let Some(i) = self.imagenes.get(id) {
            return i.clone();
        }
        let r = self.recursos.bytes(id).and_then(|b| {
            let m = mime_imagen(&b);
            if m.is_empty() {
                return None;
            }
            let n = self.imagenes.len();
            let nombre = format!("im{n}");
            let _ = write!(
                self.defs_imagenes,
                "<image id=\"{nombre}\" width=\"1\" height=\"1\" preserveAspectRatio=\"none\" href=\"data:{m};base64,{}\"/>\n",
                base64(&b)
            );
            Some(nombre)
        });
        self.imagenes.insert(id.clone(), r.clone());
        r
    }

    /// Una hoja entera como `<svg>` (sin las definiciones comunes de imágenes).
    fn hoja(&mut self, p: &Pagina, indice: usize, extra_svg: &str) -> String {
        self.defs.clear();
        self.prefijo = format!("p{indice}");
        self.n = 0;
        let (w, h) = (p.ancho.max(1.0), p.alto.max(1.0));
        let mut cuerpo = String::with_capacity(4096);
        if let Some(f) = &p.fondo {
            let caja = Rect::nuevo(0.0, 0.0, w, h);
            let pintura = self.pintura(f, caja);
            let _ = write!(cuerpo, "<rect width=\"{}\" height=\"{}\" {pintura}/>\n", num(w), num(h));
        }
        for e in &p.elementos {
            self.elemento(&mut cuerpo, e);
        }
        let mut o = String::with_capacity(cuerpo.len() + self.defs.len() + 256);
        let _ = write!(
            o,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" viewBox=\"0 0 {} {}\"{extra_svg}>\n",
            num(w),
            num(h)
        );
        if !self.defs.is_empty() {
            o.push_str("<defs>\n");
            o.push_str(&self.defs);
            o.push_str("</defs>\n");
        }
        o.push_str(&cuerpo);
        o.push_str("</svg>");
        o
    }

    /// `fill="…"` (y su opacidad) de un relleno; los degradados van a las definiciones.
    fn pintura(&mut self, r: &Relleno, caja: Rect) -> String {
        match r {
            Relleno::Solido(c) => relleno_solido(*c),
            Relleno::Lineal { paradas, angulo } if paradas.len() >= 2 => {
                let (s, c) = angulo.to_radians().sin_cos();
                let (cx, cy) = (caja.x + caja.ancho / 2.0, caja.y + caja.alto / 2.0);
                let l = (caja.ancho * c.abs() + caja.alto * s.abs()) / 2.0;
                let id = self.id('g');
                let _ = write!(
                    self.defs,
                    "<linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">{}</linearGradient>\n",
                    num(cx - c * l),
                    num(cy - s * l),
                    num(cx + c * l),
                    num(cy + s * l),
                    paradas_svg(paradas)
                );
                format!("fill=\"url(#{id})\"")
            }
            Relleno::Radial { paradas } if paradas.len() >= 2 => {
                let (cx, cy) = (caja.x + caja.ancho / 2.0, caja.y + caja.alto / 2.0);
                let rr = caja.ancho.max(caja.alto) / 2.0 * std::f32::consts::SQRT_2;
                let id = self.id('g');
                let _ = write!(
                    self.defs,
                    "<radialGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" cx=\"{}\" cy=\"{}\" r=\"{}\">{}</radialGradient>\n",
                    num(cx),
                    num(cy),
                    num(rr.max(0.01)),
                    paradas_svg(paradas)
                );
                format!("fill=\"url(#{id})\"")
            }
            otro => relleno_solido(otro.color_medio()),
        }
    }

    fn recorte_rect(&mut self, r: Rect) -> String {
        let id = self.id('c');
        let _ = write!(
            self.defs,
            "<clipPath id=\"{id}\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/></clipPath>\n",
            num(r.x),
            num(r.y),
            num(r.ancho.max(0.01)),
            num(r.alto.max(0.01))
        );
        id
    }

    fn elemento(&mut self, o: &mut String, e: &Elemento) {
        match e {
            Elemento::Texto(t) => self.texto(o, t),
            Elemento::Rect { rect, relleno, borde } => {
                if relleno.is_none() && borde.is_none() {
                    return;
                }
                let fill = match relleno {
                    Some(f) => self.pintura(f, *rect),
                    None => "fill=\"none\"".into(),
                };
                let _ = write!(
                    o,
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" {fill}{}/>\n",
                    num(rect.x),
                    num(rect.y),
                    num(rect.ancho.max(0.01)),
                    num(rect.alto.max(0.01)),
                    borde.as_ref().map(trazo_svg).unwrap_or_default()
                );
            }
            Elemento::Linea { desde, hasta, trazo } => {
                let _ = write!(
                    o,
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"{}/>\n",
                    num(desde.0),
                    num(desde.1),
                    num(hasta.0),
                    num(hasta.1),
                    trazo_svg(trazo)
                );
            }
            Elemento::Imagen { id, rect, recorte, opacidad } => {
                let Some(img) = self.imagen(id) else { return };
                let mut r = *rect;
                let mut clip = String::new();
                if let Some(c) = recorte.filter(|c| c.iter().any(|v| v.abs() > 1e-4)) {
                    let (fw, fh) = ((1.0 - c[0] - c[2]).max(0.01), (1.0 - c[1] - c[3]).max(0.01));
                    let (w, h) = (rect.ancho / fw, rect.alto / fh);
                    r = Rect::nuevo(rect.x - c[0] * w, rect.y - c[1] * h, w, h);
                    clip = self.recorte_rect(*rect);
                }
                if !clip.is_empty() {
                    let _ = write!(o, "<g clip-path=\"url(#{clip})\">");
                }
                let _ = write!(o, "<use href=\"#{img}\" transform=\"matrix({} 0 0 {} {} {})\"", num6(r.ancho), num6(r.alto), num(r.x), num(r.y));
                if *opacidad < 0.999 {
                    let _ = write!(o, " opacity=\"{}\"", num(opacidad.clamp(0.0, 1.0)));
                }
                o.push_str("/>");
                if !clip.is_empty() {
                    o.push_str("</g>");
                }
                o.push('\n');
            }
            Elemento::Trayecto { figuras, relleno, borde } => {
                let caja = caja_de(figuras);
                let base = relleno.as_ref().map(|r| r.color_medio());
                let normales: Vec<&Figura> = figuras.iter().filter(|f| f.rellenar && matches!(f.sombra, Sombra::Ninguna)).collect();
                let trazar: Vec<&Figura> = figuras.iter().filter(|f| f.trazar).collect();
                // Lo normal: rellenas y trazadas son las mismas figuras, y va en un solo camino.
                let mismas = normales.len() == figuras.len() && trazar.len() == figuras.len();
                if let (Some(r), false) = (relleno, normales.is_empty()) {
                    let fill = self.pintura(r, caja);
                    let _ = write!(o, "<path d=\"{}\" {fill} fill-rule=\"evenodd\"", camino(&normales));
                    if mismas && let Some(b) = borde {
                        o.push_str(&trazo_svg(b));
                    }
                    o.push_str("/>\n");
                }
                for f in figuras.iter().filter(|f| f.rellenar && !matches!(f.sombra, Sombra::Ninguna)) {
                    let Some(c) = base else { continue };
                    let _ = write!(o, "<path d=\"{}\" {}/>\n", camino(&[f]), relleno_solido(tinte(c, f.sombra)));
                }
                if let Some(b) = borde
                    && !trazar.is_empty()
                    && !(mismas && relleno.is_some())
                {
                    let _ = write!(o, "<path d=\"{}\" fill=\"none\"{}/>\n", camino(&trazar), trazo_svg(b));
                }
            }
            Elemento::Grupo { transformada: m, recorte, elementos } => {
                let _ = write!(o, "<g transform=\"matrix({} {} {} {} {} {})\"", num6(m[0]), num6(m[1]), num6(m[2]), num6(m[3]), num(m[4]), num(m[5]));
                if let Some(r) = recorte {
                    let c = self.recorte_rect(*r);
                    let _ = write!(o, " clip-path=\"url(#{c})\"");
                }
                o.push_str(">\n");
                for e in elementos {
                    self.elemento(o, e);
                }
                o.push_str("</g>\n");
            }
            Elemento::Efecto { efectos, elementos } => {
                for ef in efectos {
                    if let Efecto::SombraExterior { color: c, desenfoque, dx, dy, .. } = ef {
                        let filtro = if *desenfoque > 0.5 {
                            let id = self.id('f');
                            let _ = write!(
                                self.defs,
                                "<filter id=\"{id}\" x=\"-50%\" y=\"-50%\" width=\"200%\" height=\"200%\"><feGaussianBlur stdDeviation=\"{}\"/></filter>\n",
                                num(desenfoque / 2.0)
                            );
                            format!(" filter=\"url(#{id})\"")
                        } else {
                            String::new()
                        };
                        let _ = write!(o, "<g opacity=\"{}\" transform=\"translate({} {})\"{filtro}>\n", num(c.a as f32 / 255.0), num(*dx), num(*dy));
                        for e in elementos {
                            if !matches!(e, Elemento::Texto(_)) {
                                self.elemento(o, &silueta(e, *c));
                            }
                        }
                        o.push_str("</g>\n");
                    }
                }
                for e in elementos {
                    self.elemento(o, e);
                }
            }
        }
    }

    fn texto(&mut self, o: &mut String, t: &Texto) {
        let mut contenido: std::borrow::Cow<str> = match t.campo {
            Some(Campo::TotalPaginas) => self.total.to_string().into(),
            _ => ucx_fuentes::sin_pua(&t.texto),
        };
        if contenido.trim().is_empty() && t.subrayado.is_none() {
            return;
        }
        // Árabe o hebreo: el texto del PDF viene en orden visual; el navegador lo pinta con el
        // algoritmo bidireccional, así que va en orden lógico (con base de izquierda a derecha:
        // pintado desde `x`, queda como en el original) y sin partir por caras (las letras van
        // unidas; el navegador escoge una letra que las tenga).
        let rtl = ucx_modelo::bidi::tiene_rtl(&contenido);
        if rtl {
            contenido = ucx_modelo::bidi::texto_a_logico(&contenido, false).into();
        }
        let tam = t.letra.tam.max(0.1);
        let eleccion = self.lib.elegir(&t.letra);
        let mut av = Vec::with_capacity(contenido.len());
        self.lib.avances(&contenido, &t.letra, &mut av);
        let chars: Vec<(usize, char)> = contenido.char_indices().collect();
        av.resize(chars.len(), 0.0);
        for (i, (_, c)) in chars.iter().enumerate() {
            av[i] += t.espaciado + if *c == ' ' { t.extra_espacio } else { 0.0 };
        }
        let natural: f32 = av.iter().sum();
        if t.ancho > 0.0 && natural > 0.0 && (natural - t.ancho).abs() > 0.25 && t.campo.is_none() {
            let k = t.ancho / natural;
            if (0.5..2.0).contains(&k) {
                for a in &mut av {
                    *a *= k;
                }
            }
        }
        let ancho_final: f32 = av.iter().sum();
        let enlace = t.enlace.as_ref().filter(|u| enlace_seguro(u));
        if let Some(u) = enlace {
            o.push_str("<a href=\"");
            escapar_en(o, u);
            o.push_str("\" target=\"_blank\" rel=\"noopener\">");
        }
        let cursiva = eleccion.cursiva_falsa;
        if cursiva {
            let _ = write!(o, "<g transform=\"matrix(1 0 -0.21 1 {} 0)\">", num(0.21 * t.y));
        }
        let color = color_css(t.color);
        let opac = if t.color.a < 255 { format!(" fill-opacity=\"{}\"", num(t.color.a as f32 / 255.0)) } else { String::new() };
        let negrita = if eleccion.negrita_falsa {
            format!(" stroke=\"{color}\" stroke-width=\"{}\"", num((tam * 0.035).max(0.01)))
        } else {
            String::new()
        };
        let trozos = if eleccion.cara == usize::MAX || rtl { vec![(usize::MAX, 0, contenido.len())] } else { self.lib.trozos(&contenido, &t.letra) };
        let mut x = t.x;
        for (cara, desde, hasta) in trozos {
            let i0 = chars.partition_point(|(b, _)| *b < desde);
            let i1 = chars.partition_point(|(b, _)| *b < hasta);
            let trozo_ancho: f32 = av[i0..i1].iter().sum();
            let s = &contenido[desde..hasta];
            if s.trim().is_empty() {
                x += trozo_ancho;
                continue;
            }
            let familia = if cara == usize::MAX {
                "sans-serif".to_string()
            } else {
                let n = self.cara(cara, s, &t.letra.familia);
                if n.starts_with('\'') { n } else { format!("{n}, sans-serif") }
            };
            o.push_str("<text x=\"");
            num_en(o, x);
            o.push_str("\" y=\"");
            num_en(o, t.y);
            o.push_str("\" font-family=\"");
            escapar_en(o, &familia);
            o.push_str("\" font-size=\"");
            num_en(o, tam);
            let _ = write!(o, "\" fill=\"{color}\"{opac}{negrita}");
            if trozo_ancho > 0.05 {
                o.push_str(" textLength=\"");
                num_en(o, trozo_ancho);
                o.push_str("\" lengthAdjust=\"spacingAndGlyphs\"");
            }
            o.push('>');
            for c in s.chars() {
                // Un tabulador dentro del texto se ve como un espacio (el ancho ya está medido).
                let c = if c == '\t' { ' ' } else { ucx_fuentes::simbolo(c) };
                let mut b = [0u8; 4];
                escapar_en(o, c.encode_utf8(&mut b));
            }
            o.push_str("</text>\n");
            x += trozo_ancho;
        }
        let raya = |o: &mut String, y: f32, grosor: f32| {
            let _ = write!(
                o,
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{color}\"{opac}/>\n",
                num(t.x),
                num(y),
                num(ancho_final.max(0.1)),
                num(grosor.max(0.01))
            );
        };
        if let Some(sub) = t.subrayado {
            let g = tam * if sub == Subrayado::Grueso { 0.09 } else { 0.05 };
            raya(o, t.y + tam * 0.11, g);
            if sub == Subrayado::Doble {
                raya(o, t.y + tam * 0.11 + g * 2.0, g);
            }
        }
        if t.tachado {
            raya(o, t.y - tam * 0.28, tam * 0.05);
        }
        if cursiva {
            o.push_str("</g>");
        }
        if enlace.is_some() {
            // Una caja transparente encima: así el enlace se toca en todo su ancho, no solo en la tinta.
            let _ = write!(
                o,
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"transparent\"/></a>\n",
                num(t.x),
                num(t.y - tam * 0.9),
                num(ancho_final.max(0.1)),
                num(tam * 1.15)
            );
        }
    }
}

/// La familia pedida y su genérico, para que la ponga el navegador.
fn familia_generica(familia_pedida: &str) -> String {
    let generico = if ucx_fuentes::es_fija(familia_pedida) {
        "monospace"
    } else if ucx_fuentes::es_serif(familia_pedida) {
        "serif"
    } else {
        "sans-serif"
    };
    format!("'{}', {generico}", familia_pedida.replace(['\'', '"', '<', '>', '&', '\\'], ""))
}

/// Unos elementos sueltos (un dibujo de un documento que refluye) como `<svg>` del tamaño de
/// `caja`, con sus imágenes dentro y el texto con la letra del navegador.
pub(crate) fn dibujo_a_svg(elementos: &[Elemento], caja: Rect, recursos: &Arc<Recursos>, n: usize) -> String {
    static LIB: std::sync::OnceLock<Libreria> = std::sync::OnceLock::new();
    let lib = LIB.get_or_init(|| Libreria::nueva(false));
    let mut es = Escritor {
        lib,
        recursos: recursos.clone(),
        total: 1,
        caras: BTreeMap::new(),
        imagenes: HashMap::new(),
        defs_imagenes: String::new(),
        defs: String::new(),
        prefijo: format!("d{n}"),
        n: 0,
        incrustar: false,
    };
    let mut cuerpo = String::new();
    for e in elementos {
        es.elemento(&mut cuerpo, e);
    }
    // Los ids de las imágenes, propios de este dibujo (puede haber varios en la página).
    let defs = format!("{}{}", es.defs, es.defs_imagenes.replace("id=\"im", &format!("id=\"d{n}im")));
    let cuerpo = cuerpo.replace("href=\"#im", &format!("href=\"#d{n}im"));
    let (w, h) = (caja.ancho.max(1.0), caja.alto.max(1.0));
    let mut o = String::new();
    let _ = write!(
        o,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{} {} {} {}\" width=\"{}\" style=\"max-width:100%;height:auto\">",
        num(caja.x),
        num(caja.y),
        num(w),
        num(h),
        num(w * 96.0 / 72.0)
    );
    if !defs.is_empty() {
        o.push_str("<defs>");
        o.push_str(&defs);
        o.push_str("</defs>");
    }
    o.push_str(&cuerpo);
    o.push_str("</svg>");
    o
}

fn num6(v: f32) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
    let mut s = format!("{:.5}", v);
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    if s == "-0" { "0".into() } else { s }
}

fn relleno_solido(c: Color) -> String {
    if c.a == 255 { format!("fill=\"{}\"", color_css(c)) } else { format!("fill=\"{}\" fill-opacity=\"{}\"", color_css(c), num(c.a as f32 / 255.0)) }
}

fn paradas_svg(p: &[(f32, Color)]) -> String {
    let mut o = String::new();
    for (pos, c) in p {
        let _ = write!(o, "<stop offset=\"{}\" stop-color=\"{}\"", num(pos.clamp(0.0, 1.0)), color_css(*c));
        if c.a < 255 {
            let _ = write!(o, " stop-opacity=\"{}\"", num(c.a as f32 / 255.0));
        }
        o.push_str("/>");
    }
    o
}

fn trazo_svg(t: &Trazo) -> String {
    let w = t.grosor.max(0.1);
    let mut o = format!(" stroke=\"{}\" stroke-width=\"{}\"", color_css(t.color), num(w));
    if t.color.a < 255 {
        let _ = write!(o, " stroke-opacity=\"{}\"", num(t.color.a as f32 / 255.0));
    }
    let dash = match t.discontinuo {
        Discontinuo::Solida => None,
        Discontinuo::Rayas => Some(format!("{} {}", num(4.0 * w), num(3.0 * w))),
        Discontinuo::Puntos => Some(format!("{} {}", num(w), num(2.0 * w))),
        Discontinuo::RayaPunto => Some(format!("{} {} {} {}", num(4.0 * w), num(2.0 * w), num(w), num(2.0 * w))),
    };
    if let Some(d) = dash {
        let _ = write!(o, " stroke-dasharray=\"{d}\"");
    }
    if t.discontinuo == Discontinuo::Puntos {
        o.push_str(" stroke-linecap=\"round\"");
    }
    o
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

fn camino(figuras: &[&Figura]) -> String {
    let mut o = String::new();
    for f in figuras {
        o.push('M');
        num_en(&mut o, f.inicio.0);
        o.push(' ');
        num_en(&mut o, f.inicio.1);
        for t in &f.tramos {
            match t {
                TramoTrayecto::Linea(x, y) => {
                    o.push('L');
                    num_en(&mut o, *x);
                    o.push(' ');
                    num_en(&mut o, *y);
                }
                TramoTrayecto::Bezier(a, b, c) => {
                    o.push('C');
                    for (i, p) in [a, b, c].into_iter().enumerate() {
                        if i > 0 {
                            o.push(' ');
                        }
                        num_en(&mut o, p.0);
                        o.push(' ');
                        num_en(&mut o, p.1);
                    }
                }
            }
        }
        if f.cerrada {
            o.push('Z');
        }
    }
    o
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

const ESTILO_HOJAS: &str = r#"
body{background:#525659}
@media (prefers-color-scheme:dark){body{background:#2a2b2e}}
#ucx-barra{position:fixed;top:10px;right:10px;z-index:10;display:flex;gap:4px;align-items:center;padding:4px;border-radius:12px;background:var(--vidrio);border:1px solid var(--filete);box-shadow:var(--sombra);-webkit-backdrop-filter:blur(8px);backdrop-filter:blur(8px);font-size:13px}
#ucx-barra button{all:unset;cursor:pointer;min-width:30px;height:30px;border-radius:8px;text-align:center;line-height:30px;font-size:16px;padding:0 4px}
#ucx-barra button:hover{background:var(--filete)}
#ucx-barra span{min-width:46px;text-align:center;font-variant-numeric:tabular-nums}
#ucx-hojas{padding:16px 8px 40px;--z:1}
@media (max-width:700px){#ucx-barra{top:auto;bottom:calc(10px + env(safe-area-inset-bottom));right:50%;transform:translateX(50%)}#ucx-hojas{padding-bottom:70px}}
.hoja{position:relative;margin:0 auto 16px;background:#fff;box-shadow:0 1px 3px rgba(0,0,0,.3),0 4px 18px rgba(0,0,0,.25);overflow:hidden;content-visibility:auto}
.hoja>svg{display:block;width:100%;height:100%}
.hoja text{white-space:pre}
.ucx-defs{position:absolute;width:0;height:0;overflow:hidden}
@media print{
#ucx-barra{display:none}
body{background:none}
#ucx-hojas{padding:0}
.hoja{margin:0!important;box-shadow:none;break-after:page;page-break-after:always;content-visibility:visible}
.hoja:last-child{break-after:auto;page-break-after:auto}
}
"#;

const GUION_HOJAS: &str = r#"(function(){
var h=document.getElementById('ucx-hojas'),z=1,e=document.getElementById('ucx-z');
function poner(n){z=Math.max(.25,Math.min(5,n));h.style.setProperty('--z',z);e.textContent=Math.round(z*100)+'%';}
function ajustar(){var m=0;h.querySelectorAll('.hoja').forEach(function(s){m=Math.max(m,parseFloat(s.dataset.w)||0)});if(m)poner((h.clientWidth-16)/(m*96/72));}
document.getElementById('ucx-menos').onclick=function(){poner(z/1.2)};
document.getElementById('ucx-mas').onclick=function(){poner(z*1.2)};
document.getElementById('ucx-ajustar').onclick=ajustar;
document.addEventListener('keydown',function(ev){if(ev.ctrlKey||ev.metaKey){if(ev.key=='+'||ev.key=='='){ev.preventDefault();poner(z*1.2)}else if(ev.key=='-'){ev.preventDefault();poner(z/1.2)}else if(ev.key=='0'){ev.preventDefault();poner(1)}}});
var m=0;h.querySelectorAll('.hoja').forEach(function(s){m=Math.max(m,parseFloat(s.dataset.w)||0)});if(m*96/72>h.clientWidth-16)ajustar();
})();"#;

/// Las hojas como una sola página web exacta.
pub fn hojas_a_html(h: &Hojas, lib: &Libreria, titulo: &str) -> String {
    let mut es = Escritor::nuevo(h, lib);
    let mut hojas = String::with_capacity(h.paginas.len() * 16 * 1024);
    let mut tamanos: Vec<(f32, f32)> = Vec::new();
    for (i, p) in h.paginas.iter().enumerate() {
        let (w, hh) = (p.ancho.max(1.0), p.alto.max(1.0));
        let t = match tamanos.iter().position(|&(a, b)| (a - w).abs() < 0.5 && (b - hh).abs() < 0.5) {
            Some(k) => k,
            None => {
                tamanos.push((w, hh));
                tamanos.len() - 1
            }
        };
        let svg = es.hoja(p, i + 1, "");
        let _ = write!(
            hojas,
            "<section class=\"hoja t{t}\" id=\"pagina-{}\" data-w=\"{}\" aria-label=\"Página {}\">\n{svg}\n</section>\n",
            i + 1,
            num(w),
            i + 1
        );
    }
    let mut estilo = String::from(ESTILO_HOJAS);
    for (k, (w, hh)) in tamanos.iter().enumerate() {
        let _ = write!(
            estilo,
            ".t{k}{{width:calc({}pt*var(--z));height:calc({}pt*var(--z));contain-intrinsic-size:calc({}pt*var(--z)) calc({}pt*var(--z))}}\n@page t{k}{{size:{}pt {}pt;margin:0}}\n@media print{{.t{k}{{page:t{k};width:{}pt;height:{}pt}}}}\n",
            num(*w),
            num(*hh),
            num(*w),
            num(*hh),
            num(*w),
            num(*hh),
            num(*w),
            num(*hh)
        );
    }
    if let Some((w, hh)) = tamanos.first() {
        let _ = write!(estilo, "@page{{size:{}pt {}pt;margin:0}}\n", num(*w), num(*hh));
    }
    estilo.push_str(&es.estilo_de_letras());
    let titulo = if titulo.trim().is_empty() { h.meta.titulo.clone().unwrap_or_default() } else { titulo.to_string() };
    let mut cuerpo = String::with_capacity(hojas.len() + es.defs_imagenes.len() + 1024);
    cuerpo.push_str("<div id=\"ucx-barra\" class=\"no-imprimir\"><button id=\"ucx-menos\" title=\"Alejar\">−</button><span id=\"ucx-z\">100%</span><button id=\"ucx-mas\" title=\"Acercar\">+</button><button id=\"ucx-ajustar\" title=\"Ajustar al ancho\">↔</button><button onclick=\"window.print()\" title=\"Imprimir\">⎙</button></div>\n");
    if !es.defs_imagenes.is_empty() {
        cuerpo.push_str("<svg class=\"ucx-defs\" aria-hidden=\"true\" xmlns=\"http://www.w3.org/2000/svg\"><defs>\n");
        cuerpo.push_str(&es.defs_imagenes);
        cuerpo.push_str("</defs></svg>\n");
    }
    cuerpo.push_str("<main id=\"ucx-hojas\">\n");
    cuerpo.push_str(&hojas);
    cuerpo.push_str("</main>");
    pagina_web(&titulo, h.meta.idioma.as_deref().unwrap_or(""), &estilo, &cuerpo, GUION_HOJAS)
}

/// Una hoja (desde 0) como SVG suelto, con sus letras e imágenes dentro.
pub fn hojas_a_svg(h: &Hojas, pagina: usize, lib: &Libreria) -> String {
    let Some(p) = h.paginas.get(pagina) else {
        return "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"/>".into();
    };
    let mut es = Escritor::nuevo(h, lib);
    let (w, hh) = (p.ancho.max(1.0), p.alto.max(1.0));
    let svg = es.hoja(p, pagina + 1, &format!(" width=\"{}pt\" height=\"{}pt\"", num(w), num(hh)));
    // Las letras y las imágenes van dentro, justo tras la etiqueta de apertura.
    let corte = svg.find('>').map(|i| i + 1).unwrap_or(0);
    let mut o = String::with_capacity(svg.len() + es.defs_imagenes.len() + 1024);
    o.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    o.push_str(&svg[..corte]);
    o.push_str("\n<!-- Universal Converter PROMAX -->\n");
    let letras = es.estilo_de_letras();
    if !letras.is_empty() {
        o.push_str("<style>\n");
        o.push_str(&letras);
        o.push_str("text{white-space:pre}\n</style>\n");
    }
    if let Some(t) = &h.meta.titulo {
        o.push_str("<title>");
        o.push_str(&escapar(t));
        o.push_str("</title>\n");
    }
    if !es.defs_imagenes.is_empty() {
        o.push_str("<defs>\n");
        o.push_str(&es.defs_imagenes);
        o.push_str("</defs>\n");
    }
    o.push_str(&svg[corte..]);
    o.push('\n');
    o
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use ucx_modelo::{Letra, Meta, Origen};

    fn texto(s: &str, x: f32, y: f32) -> Elemento {
        Elemento::Texto(Texto {
            x,
            y,
            letra: Letra::nueva("Calibri", 12.0),
            color: Color::NEGRO,
            texto: s.into(),
            subrayado: None,
            tachado: false,
            espaciado: 0.0,
            extra_espacio: 0.0,
            ancho: 50.0,
            campo: None,
            enlace: None,
        })
    }

    fn hojas(elementos: Vec<Elemento>) -> Hojas {
        let p = Pagina { ancho: 595.0, alto: 842.0, numero: 1, elementos, ..Default::default() };
        Hojas { paginas: vec![Arc::new(p)], recursos: Recursos::nuevo(), meta: Meta::default(), origen: Origen::Otro }
    }

    #[test]
    fn el_texto_va_como_texto_con_su_ancho() {
        let lib = Libreria::nueva(false);
        let h = hojas(vec![texto("Hola <mundo> & co", 72.0, 100.0)]);
        let html = hojas_a_html(&h, &lib, "Prueba");
        assert!(html.contains("Hola &lt;mundo&gt; &amp; co"));
        assert!(html.contains("textLength=\"50\""));
        assert!(html.contains("lengthAdjust=\"spacingAndGlyphs\""));
        assert!(html.contains("@font-face{font-family:\"ucx"));
        assert!(html.contains("x=\"72\" y=\"100\""));
        assert!(html.contains("@page"));
    }

    #[test]
    fn rectangulos_degradados_grupos_y_enlaces() {
        let lib = Libreria::nueva(false);
        let mut t = texto("enlace", 10.0, 20.0);
        if let Elemento::Texto(x) = &mut t {
            x.enlace = Some("https://ejemplo.com/?a=1&b=2".into());
        }
        let mut malo = texto("malo", 10.0, 40.0);
        if let Elemento::Texto(x) = &mut malo {
            x.enlace = Some("javascript:alert(1)".into());
        }
        let h = hojas(vec![
            Elemento::Rect {
                rect: Rect::nuevo(0.0, 0.0, 100.0, 50.0),
                relleno: Some(Relleno::Lineal { paradas: vec![(0.0, Color::rgb(255, 0, 0)), (1.0, Color::rgb(0, 0, 255))], angulo: 0.0 }),
                borde: Some(Trazo { color: Color::NEGRO, grosor: 1.0, discontinuo: Discontinuo::Rayas }),
            },
            Elemento::Grupo { transformada: [0.0, 1.0, -1.0, 0.0, 100.0, 0.0], recorte: Some(Rect::nuevo(0.0, 0.0, 10.0, 10.0)), elementos: vec![t, malo] },
        ]);
        let svg = hojas_a_svg(&h, 0, &lib);
        assert!(svg.contains("<linearGradient id=\"p1g1\""));
        assert!(svg.contains("fill=\"url(#p1g1)\""));
        assert!(svg.contains("stroke-dasharray=\"4 3\""));
        assert!(svg.contains("matrix(0 1 -1 0 100 0)"));
        assert!(svg.contains("clip-path=\"url(#p1c2)\""));
        assert!(svg.contains("href=\"https://ejemplo.com/?a=1&amp;b=2\""));
        assert!(!svg.contains("javascript"));
        assert!(svg.starts_with("<?xml"));
    }

    #[test]
    fn las_imagenes_se_incrustan_una_vez() {
        let lib = Libreria::nueva(false);
        let png: &[u8] = &[0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0];
        let h = hojas(vec![
            Elemento::Imagen { id: "a".into(), rect: Rect::nuevo(0.0, 0.0, 10.0, 10.0), recorte: None, opacidad: 1.0 },
            Elemento::Imagen { id: "a".into(), rect: Rect::nuevo(20.0, 0.0, 10.0, 10.0), recorte: Some([0.1, 0.0, 0.1, 0.0]), opacidad: 0.5 },
        ]);
        h.recursos.poner("a".into(), png.into());
        let html = hojas_a_html(&h, &lib, "");
        assert_eq!(html.matches("data:image/png;base64").count(), 1);
        assert_eq!(html.matches("<use href=\"#im0\"").count(), 2);
        assert!(html.contains("opacity=\"0.5\""));
    }
}
