//! **Excalidraw → SVG**, como `motor/DrawSvg.kt` de PixPin pero sin la rugosidad: rectángulos
//! (con esquinas redondeadas), rombos, óvalos, líneas y flechas con sus puntas, trazos a mano
//! alzada (suavizados), textos con su tamaño y su letra, imágenes de `files`, rellenos sólidos
//! y rayados, grosor, guiones, opacidad y giro. Los marcos se dibujan como un filete con su
//! nombre.

use std::fmt::Write;

use crate::comun::{escapar, escapar_en};
use crate::json::{Valor, leer};

/// Un color de Excalidraw seguro para un atributo (`#rgb`, nombres, `rgb()`); `None` si es
/// transparente o raro.
fn color(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("transparent") || s == "none" {
        return None;
    }
    if s.len() > 40 || !s.chars().all(|c| c.is_ascii_alphanumeric() || "#(),. %".contains(c)) {
        return Some("#1e1e1e".into());
    }
    // `#rrggbbaa` lo entienden todos los navegadores de hoy.
    Some(s.to_string())
}

fn n(v: f64) -> String {
    crate::comun::num(v as f32)
}

struct Caja {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

impl Caja {
    fn vacia() -> Caja {
        Caja { x0: f64::MAX, y0: f64::MAX, x1: f64::MIN, y1: f64::MIN }
    }
    fn ver(&mut self, x: f64, y: f64) {
        self.x0 = self.x0.min(x);
        self.y0 = self.y0.min(y);
        self.x1 = self.x1.max(x);
        self.y1 = self.y1.max(y);
    }
}

fn puntos(e: &Valor) -> Vec<(f64, f64)> {
    let (x, y) = (e.get("x").f(0.0), e.get("y").f(0.0));
    e.get("points").lista().iter().filter_map(|p| Some((x + p.lista().first()?.num()?, y + p.lista().get(1)?.num()?))).collect()
}

/// Los límites de un elemento (girado, por su caja girada).
fn limites(e: &Valor, c: &mut Caja) {
    let (x, y, w, h) = (e.get("x").f(0.0), e.get("y").f(0.0), e.get("width").f(0.0), e.get("height").f(0.0));
    let pts = puntos(e);
    let (mut x0, mut y0, mut x1, mut y1) = (x, y, x + w, y + h);
    if !pts.is_empty() {
        x0 = f64::MAX;
        y0 = f64::MAX;
        x1 = f64::MIN;
        y1 = f64::MIN;
        for (px, py) in &pts {
            x0 = x0.min(*px);
            y0 = y0.min(*py);
            x1 = x1.max(*px);
            y1 = y1.max(*py);
        }
    }
    let a = e.get("angle").f(0.0);
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (s, co) = a.sin_cos();
    let m = e.get("strokeWidth").f(1.0) * 2.0;
    for (px, py) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
        let (dx, dy) = (px - cx, py - cy);
        c.ver(cx + dx * co - dy * s - m, cy + dx * s + dy * co - m);
        c.ver(cx + dx * co - dy * s + m, cy + dx * s + dy * co + m);
    }
}

/// El camino suave que pasa por los puntos (Catmull-Rom pasado a Bézier).
fn suave(p: &[(f64, f64)], cerrado: bool) -> String {
    let mut o = String::new();
    if p.is_empty() {
        return o;
    }
    let _ = write!(o, "M{} {}", n(p[0].0), n(p[0].1));
    if p.len() < 3 {
        for q in &p[1..] {
            let _ = write!(o, "L{} {}", n(q.0), n(q.1));
        }
        return o;
    }
    let k = p.len();
    let at = |i: isize| -> (f64, f64) {
        if cerrado {
            p[((i % k as isize) + k as isize) as usize % k]
        } else {
            p[i.clamp(0, k as isize - 1) as usize]
        }
    };
    let tramos = if cerrado { k } else { k - 1 };
    for i in 0..tramos as isize {
        let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let c1 = (p1.0 + (p2.0 - p0.0) / 6.0, p1.1 + (p2.1 - p0.1) / 6.0);
        let c2 = (p2.0 - (p3.0 - p1.0) / 6.0, p2.1 - (p3.1 - p1.1) / 6.0);
        let _ = write!(o, "C{} {} {} {} {} {}", n(c1.0), n(c1.1), n(c2.0), n(c2.1), n(p2.0), n(p2.1));
    }
    if cerrado {
        o.push('Z');
    }
    o
}

fn poligonal(p: &[(f64, f64)]) -> String {
    let mut o = String::new();
    for (i, q) in p.iter().enumerate() {
        let _ = write!(o, "{}{} {}", if i == 0 { 'M' } else { 'L' }, n(q.0), n(q.1));
    }
    o
}

/// Los guiones de Excalidraw.
fn guiones(e: &Valor, sw: f64) -> String {
    match e.get("strokeStyle").str_o("solid") {
        "dashed" => format!(" stroke-dasharray=\"8 {}\"", n(8.0 + sw)),
        "dotted" => format!(" stroke-dasharray=\"1.5 {}\"", n(6.0 + sw)),
        _ => String::new(),
    }
}

fn familia(f: f64) -> &'static str {
    match f as i64 {
        1 | 5 => "Virgil, Excalifont, 'Segoe Print', 'Comic Sans MS', 'Comic Neue', 'Chalkboard SE', system-ui, sans-serif",
        3 => "'Cascadia Code', 'Cascadia Mono', ui-monospace, Menlo, Consolas, monospace",
        6 => "Nunito, system-ui, sans-serif",
        7 => "'Lilita One', Impact, system-ui, sans-serif",
        8 => "'Comic Shanns', 'Comic Sans MS', 'Comic Neue', system-ui, sans-serif",
        _ => "Helvetica, Arial, 'Liberation Sans', sans-serif",
    }
}

struct Pintor<'a> {
    defs: String,
    n: usize,
    archivos: &'a Valor,
    imagen: &'a dyn Fn(&str, &Valor) -> Option<String>,
    prefijo: String,
}

impl Pintor<'_> {
    fn id(&mut self) -> String {
        self.n += 1;
        format!("{}x{}", self.prefijo, self.n)
    }

    /// `fill=…` del fondo (sólido o rayado).
    fn relleno(&mut self, e: &Valor) -> String {
        let Some(c) = color(e.get("backgroundColor").str_o("transparent")) else { return "fill=\"none\"".into() };
        let estilo = e.get("fillStyle").str_o("solid");
        if estilo == "solid" {
            return format!("fill=\"{}\"", escapar(&c));
        }
        let sw = e.get("strokeWidth").f(1.0).max(0.5);
        let hueco = (sw * 4.0).max(4.0);
        let id = self.id();
        let cruz = if estilo == "cross-hatch" { format!("<line x1=\"0\" y1=\"0\" x2=\"{h}\" y2=\"0\" stroke=\"{c}\" stroke-width=\"{w}\"/>", h = n(hueco), c = escapar(&c), w = n(sw / 2.0)) } else { String::new() };
        let _ = write!(
            self.defs,
            "<pattern id=\"{id}\" patternUnits=\"userSpaceOnUse\" width=\"{h}\" height=\"{h}\" patternTransform=\"rotate(-45)\"><line x1=\"0\" y1=\"0\" x2=\"0\" y2=\"{h}\" stroke=\"{c}\" stroke-width=\"{w}\"/>{cruz}</pattern>\n",
            h = n(hueco),
            c = escapar(&c),
            w = n(sw / 2.0)
        );
        format!("fill=\"url(#{id})\"")
    }

    fn trazo(&self, e: &Valor) -> String {
        let Some(c) = color(e.get("strokeColor").str_o("#1e1e1e")) else { return " stroke=\"none\"".into() };
        let sw = e.get("strokeWidth").f(1.0).max(0.1);
        format!(" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"{}", escapar(&c), n(sw), guiones(e, sw))
    }

    fn punta(&self, o: &mut String, e: &Valor, pts: &[(f64, f64)], al_final: bool, cual: &str) {
        if pts.len() < 2 {
            return;
        }
        let (tip, prev) = if al_final { (pts[pts.len() - 1], pts[pts.len() - 2]) } else { (pts[0], pts[1]) };
        let (dx, dy) = (tip.0 - prev.0, tip.1 - prev.1);
        let largo = (dx * dx + dy * dy).sqrt();
        if largo < 0.01 {
            return;
        }
        let (ux, uy) = (dx / largo, dy / largo);
        let sw = e.get("strokeWidth").f(1.0).max(0.5);
        let c = color(e.get("strokeColor").str_o("#1e1e1e")).unwrap_or_else(|| "#1e1e1e".into());
        let c = escapar(&c);
        let (tam, ang, mult) = match cual {
            "arrow" => (25.0, 20f64, 0.75),
            "bar" => (15.0, 90.0, 0.5),
            "dot" | "circle" | "circle_outline" => (15.0, 0.0, 0.5),
            "diamond" | "diamond_outline" => (12.0, 25.0, 0.5),
            _ => (15.0, 25.0, 0.5),
        };
        let l = f64::min(tam, largo * mult) + sw;
        let ala = |signo: f64| -> (f64, f64) {
            let a = (signo * ang).to_radians();
            let (s, co) = a.sin_cos();
            let (bx, by) = (-ux, -uy);
            (tip.0 + (bx * co - by * s) * l, tip.1 + (bx * s + by * co) * l)
        };
        match cual {
            "arrow" | "bar" => {
                let (a, b) = if cual == "bar" {
                    let (px, py) = (-uy * l / 2.0, ux * l / 2.0);
                    ((tip.0 + px, tip.1 + py), (tip.0 - px, tip.1 - py))
                } else {
                    (ala(1.0), ala(-1.0))
                };
                let _ = write!(
                    o,
                    "<path d=\"M{} {}L{} {}L{} {}\" fill=\"none\" stroke=\"{c}\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>\n",
                    n(a.0),
                    n(a.1),
                    n(tip.0),
                    n(tip.1),
                    n(b.0),
                    n(b.1),
                    n(sw)
                );
            }
            "dot" | "circle" | "circle_outline" => {
                let r = l / 2.0;
                let (cx, cy) = (tip.0 - ux * r, tip.1 - uy * r);
                let fill = if cual == "circle_outline" { "none".to_string() } else { c.clone() };
                let _ = write!(o, "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{fill}\" stroke=\"{c}\" stroke-width=\"{}\"/>\n", n(cx), n(cy), n(r), n(sw));
            }
            "diamond" | "diamond_outline" => {
                let (a, b) = (ala(1.0), ala(-1.0));
                let opuesto = (tip.0 - ux * l * 2.0 * ang.to_radians().cos(), tip.1 - uy * l * 2.0 * ang.to_radians().cos());
                let fill = if cual.ends_with("_outline") { "none".to_string() } else { c.clone() };
                let _ = write!(
                    o,
                    "<path d=\"M{} {}L{} {}L{} {}L{} {}Z\" fill=\"{fill}\" stroke=\"{c}\" stroke-width=\"{}\" stroke-linejoin=\"round\"/>\n",
                    n(tip.0),
                    n(tip.1),
                    n(a.0),
                    n(a.1),
                    n(opuesto.0),
                    n(opuesto.1),
                    n(b.0),
                    n(b.1),
                    n(sw)
                );
            }
            _ => {
                let (a, b) = (ala(1.0), ala(-1.0));
                let fill = if cual.ends_with("_outline") { "none".to_string() } else { c.clone() };
                let _ = write!(
                    o,
                    "<path d=\"M{} {}L{} {}L{} {}Z\" fill=\"{fill}\" stroke=\"{c}\" stroke-width=\"{}\" stroke-linejoin=\"round\"/>\n",
                    n(tip.0),
                    n(tip.1),
                    n(a.0),
                    n(a.1),
                    n(b.0),
                    n(b.1),
                    n(sw)
                );
            }
        }
    }

    fn elemento(&mut self, o: &mut String, e: &Valor) {
        if e.get("isDeleted").bool() == Some(true) {
            return;
        }
        let tipo = e.get("type").str_o("");
        let (x, y, w, h) = (e.get("x").f(0.0), e.get("y").f(0.0), e.get("width").f(0.0), e.get("height").f(0.0));
        let mut dentro = String::new();
        let d = &mut dentro;
        match tipo {
            "rectangle" | "embeddable" | "iframe" => {
                let (x0, y0, ww, hh) = (x.min(x + w), y.min(y + h), w.abs(), h.abs());
                let r = match e.get("roundness").get("type").num().map(|v| v as i64) {
                    Some(3) => {
                        let m = ww.min(hh);
                        if m <= 128.0 { m * 0.25 } else { 32.0 }
                    }
                    Some(_) => ww.min(hh) * 0.25,
                    None => 0.0,
                };
                let fill = self.relleno(e);
                let _ = write!(d, "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"", n(x0), n(y0), n(ww), n(hh));
                if r > 0.0 {
                    let _ = write!(d, " rx=\"{}\"", n(r));
                }
                let _ = write!(d, " {fill}{}/>\n", self.trazo(e));
                if let Some(enlace) = e.get("link").texto().filter(|l| tipo != "rectangle" && crate::comun::enlace_seguro(l)) {
                    let _ = write!(
                        d,
                        "<a href=\"{}\" target=\"_blank\" rel=\"noopener\"><text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"14\" fill=\"#1971c2\">{}</text></a>\n",
                        escapar(enlace),
                        n(x0 + ww / 2.0),
                        n(y0 + hh / 2.0),
                        escapar(enlace)
                    );
                }
            }
            "diamond" => {
                let fill = self.relleno(e);
                let _ = write!(
                    d,
                    "<path d=\"M{} {}L{} {}L{} {}L{} {}Z\" {fill}{}/>\n",
                    n(x + w / 2.0),
                    n(y),
                    n(x + w),
                    n(y + h / 2.0),
                    n(x + w / 2.0),
                    n(y + h),
                    n(x),
                    n(y + h / 2.0),
                    self.trazo(e)
                );
            }
            "ellipse" => {
                let fill = self.relleno(e);
                let _ = write!(d, "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" {fill}{}/>\n", n(x + w / 2.0), n(y + h / 2.0), n(w.abs() / 2.0), n(h.abs() / 2.0), self.trazo(e));
            }
            "line" | "arrow" => {
                let pts = puntos(e);
                if pts.len() < 2 {
                    return;
                }
                let curva = !e.get("roundness").es_nulo() && pts.len() > 2 && e.get("elbowed").bool() != Some(true);
                let cerrado = pts.len() > 2 && {
                    let (a, b) = (pts[0], pts[pts.len() - 1]);
                    (a.0 - b.0).abs() < 1.0 && (a.1 - b.1).abs() < 1.0
                };
                let camino = if curva { suave(&pts, false) } else { poligonal(&pts) };
                let fill = if tipo == "line" && cerrado { self.relleno(e) } else { "fill=\"none\"".into() };
                let _ = write!(d, "<path d=\"{camino}\" {fill}{}/>\n", self.trazo(e));
                if tipo == "arrow" {
                    if let Some(p) = e.get("startArrowhead").texto() {
                        self.punta(d, e, &pts, false, p);
                    }
                    if let Some(p) = e.get("endArrowhead").texto() {
                        self.punta(d, e, &pts, true, p);
                    }
                }
            }
            "freedraw" => {
                let pts = puntos(e);
                let Some(c) = color(e.get("strokeColor").str_o("#1e1e1e")) else { return };
                let sw = e.get("strokeWidth").f(1.0).max(0.5) * 2.2;
                if pts.len() == 1 || pts.iter().all(|p| (p.0 - pts[0].0).abs() < 0.5 && (p.1 - pts[0].1).abs() < 0.5) {
                    if let Some(p) = pts.first() {
                        let _ = write!(d, "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\"/>\n", n(p.0), n(p.1), n(sw / 2.0), escapar(&c));
                    }
                } else if pts.len() > 1 {
                    // Se aligera (un punto cada medio píxel no cambia nada) y se suaviza.
                    let mut ligeros: Vec<(f64, f64)> = Vec::with_capacity(pts.len());
                    for p in &pts {
                        if ligeros.last().is_none_or(|q: &(f64, f64)| (p.0 - q.0).hypot(p.1 - q.1) > 1.5) {
                            ligeros.push(*p);
                        }
                    }
                    if let Some(u) = pts.last()
                        && ligeros.last() != Some(u)
                    {
                        ligeros.push(*u);
                    }
                    if !e.get("backgroundColor").str_o("transparent").eq_ignore_ascii_case("transparent") {
                        let fill = self.relleno(e);
                        let _ = write!(d, "<path d=\"{}\" {fill}/>\n", suave(&ligeros, true));
                    }
                    let _ = write!(
                        d,
                        "<path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>\n",
                        suave(&ligeros, false),
                        escapar(&c),
                        n(sw)
                    );
                }
            }
            "text" => {
                let texto = e.get("text").texto().or(e.get("originalText").texto()).unwrap_or("");
                if texto.is_empty() {
                    return;
                }
                let tam = e.get("fontSize").f(20.0);
                let lh = e.get("lineHeight").f(1.25) * tam;
                let (ancla, tx) = match e.get("textAlign").str_o("left") {
                    "center" => ("middle", x + w / 2.0),
                    "right" => ("end", x + w),
                    _ => ("start", x),
                };
                let c = color(e.get("strokeColor").str_o("#1e1e1e")).unwrap_or_else(|| "#1e1e1e".into());
                let _ = write!(
                    d,
                    "<text font-family=\"{}\" font-size=\"{}\" fill=\"{}\" text-anchor=\"{ancla}\" style=\"white-space:pre\">",
                    familia(e.get("fontFamily").f(1.0)),
                    n(tam),
                    escapar(&c)
                );
                for (i, linea) in texto.split('\n').enumerate() {
                    let base = y + i as f64 * lh + (lh - tam) / 2.0 + tam * 0.85;
                    let _ = write!(d, "<tspan x=\"{}\" y=\"{}\">", n(tx), n(base));
                    escapar_en(d, linea.trim_end_matches('\r'));
                    d.push_str("</tspan>");
                }
                d.push_str("</text>\n");
            }
            "image" => {
                let Some(fid) = e.get("fileId").texto() else { return };
                let Some(uri) = (self.imagen)(fid, self.archivos.get(fid)) else {
                    let _ = write!(d, "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#e9ecef\" stroke=\"#adb5bd\"/>\n", n(x), n(y), n(w.abs()), n(h.abs()));
                    return self.envolver(o, e, &dentro);
                };
                let escala = e.get("scale").lista();
                let fx = escala.first().and_then(|v| v.num()).unwrap_or(1.0) < 0.0;
                let fy = escala.get(1).and_then(|v| v.num()).unwrap_or(1.0) < 0.0;
                let volteo = if fx || fy {
                    format!(
                        " transform=\"translate({} {}) scale({} {})\"",
                        n(if fx { 2.0 * x + w } else { 0.0 }),
                        n(if fy { 2.0 * y + h } else { 0.0 }),
                        if fx { -1 } else { 1 },
                        if fy { -1 } else { 1 }
                    )
                } else {
                    String::new()
                };
                let crop = e.get("crop");
                if !crop.es_nulo() && crop.get("naturalWidth").f(0.0) > 0.0 {
                    let _ = write!(
                        d,
                        "<svg x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\" preserveAspectRatio=\"none\"{volteo}><image width=\"{}\" height=\"{}\" href=\"{}\"/></svg>\n",
                        n(x),
                        n(y),
                        n(w.abs()),
                        n(h.abs()),
                        n(crop.get("x").f(0.0)),
                        n(crop.get("y").f(0.0)),
                        n(crop.get("width").f(1.0)),
                        n(crop.get("height").f(1.0)),
                        n(crop.get("naturalWidth").f(1.0)),
                        n(crop.get("naturalHeight").f(1.0)),
                        escapar(&uri)
                    );
                } else {
                    let _ = write!(
                        d,
                        "<image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\"{volteo} href=\"{}\"/>\n",
                        n(x),
                        n(y),
                        n(w.abs()),
                        n(h.abs()),
                        escapar(&uri)
                    );
                }
            }
            "frame" | "magicframe" => {
                let _ = write!(d, "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"8\" fill=\"none\" stroke=\"#bbb\" stroke-width=\"1\"/>\n", n(x), n(y), n(w), n(h));
                if let Some(nombre) = e.get("name").texto() {
                    let _ = write!(d, "<text x=\"{}\" y=\"{}\" font-family=\"system-ui, sans-serif\" font-size=\"14\" fill=\"#888\">", n(x), n(y - 6.0));
                    escapar_en(d, nombre);
                    d.push_str("</text>\n");
                }
            }
            _ => return,
        }
        self.envolver(o, e, &dentro);
    }

    /// El giro y la opacidad del elemento, alrededor de lo dibujado.
    fn envolver(&mut self, o: &mut String, e: &Valor, dentro: &str) {
        if dentro.is_empty() {
            return;
        }
        let opacidad = e.get("opacity").f(100.0).clamp(0.0, 100.0) / 100.0;
        let angulo = e.get("angle").f(0.0);
        let mut atr = String::new();
        if angulo.abs() > 1e-6 {
            let mut c = Caja::vacia();
            let pts = puntos(e);
            let (x, y, w, h) = (e.get("x").f(0.0), e.get("y").f(0.0), e.get("width").f(0.0), e.get("height").f(0.0));
            if pts.is_empty() {
                c.ver(x, y);
                c.ver(x + w, y + h);
            } else {
                for p in pts {
                    c.ver(p.0, p.1);
                }
            }
            let _ = write!(atr, " transform=\"rotate({} {} {})\"", n(angulo.to_degrees()), n((c.x0 + c.x1) / 2.0), n((c.y0 + c.y1) / 2.0));
        }
        if opacidad < 0.999 {
            let _ = write!(atr, " opacity=\"{}\"", n(opacidad));
        }
        if let Some(l) = e.get("link").texto().filter(|l| crate::comun::enlace_seguro(l) && !l.is_empty()) {
            let _ = write!(o, "<a href=\"{}\" target=\"_blank\" rel=\"noopener\">", escapar(l));
            let _ = write!(o, "<g{atr}>\n{dentro}</g></a>\n");
        } else if atr.is_empty() {
            o.push_str(dentro);
        } else {
            let _ = write!(o, "<g{atr}>\n{dentro}</g>\n");
        }
    }
}

/// La escena ya leída como SVG. `imagen` da el `data:` de un archivo (`fileId`, su entrada en
/// `files`); `prefijo` hace únicos los ids si van varios SVG en una página.
pub fn escena_a_svg(escena: &Valor, imagen: &dyn Fn(&str, &Valor) -> Option<String>, prefijo: &str) -> String {
    let elementos: Vec<&Valor> = escena.get("elements").lista().iter().filter(|e| e.get("isDeleted").bool() != Some(true)).collect();
    let mut caja = Caja::vacia();
    for e in &elementos {
        limites(e, &mut caja);
    }
    if caja.x0 > caja.x1 {
        caja = Caja { x0: 0.0, y0: 0.0, x1: 100.0, y1: 100.0 };
    }
    let margen = 20.0;
    let (x0, y0) = (caja.x0 - margen, caja.y0 - margen);
    let (w, h) = (caja.x1 - caja.x0 + 2.0 * margen, caja.y1 - caja.y0 + 2.0 * margen);
    let fondo = color(escena.get("appState").get("viewBackgroundColor").str_o("#ffffff"));
    let mut p = Pintor { defs: String::new(), n: 0, archivos: escena.get("files"), imagen, prefijo: prefijo.to_string() };
    let mut cuerpo = String::new();
    for e in &elementos {
        p.elemento(&mut cuerpo, e);
    }
    let mut o = String::with_capacity(cuerpo.len() + p.defs.len() + 512);
    let _ = write!(
        o,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" viewBox=\"{} {} {} {}\" width=\"{}\" height=\"{}\">\n",
        n(x0),
        n(y0),
        n(w),
        n(h),
        n(w),
        n(h)
    );
    if !p.defs.is_empty() {
        o.push_str("<defs>\n");
        o.push_str(&p.defs);
        o.push_str("</defs>\n");
    }
    if let Some(f) = fondo {
        let _ = write!(o, "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>\n", n(x0), n(y0), n(w), n(h), escapar(&f));
    }
    o.push_str(&cuerpo);
    o.push_str("</svg>");
    o
}

/// El `data:` de un archivo de `files` si lo trae dentro (`dataURL`) y es una imagen.
pub fn data_url_de(archivo: &Valor) -> Option<String> {
    let u = archivo.get("dataURL").texto()?;
    let bajo = u.get(..32).unwrap_or(u).to_ascii_lowercase();
    (bajo.starts_with("data:image/") && !bajo.starts_with("data:image/svg")).then(|| u.to_string())
}

/// Un `.excalidraw` (JSON) como SVG suelto.
pub fn excalidraw_a_svg(json: &[u8]) -> Result<String, String> {
    let v = leer(json)?;
    if v.get("elements").lista().is_empty() && !matches!(v.get("elements"), Valor::Lista(_)) {
        return Err("no es un dibujo de Excalidraw (le faltan los «elements»)".into());
    }
    let svg = escena_a_svg(&v, &|_, f| data_url_de(f), "");
    Ok(format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- Universal Converter PROMAX -->\n{svg}\n"))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const ESCENA: &str = r##"{"type":"excalidraw","version":2,"elements":[
      {"id":"r","type":"rectangle","x":10,"y":10,"width":100,"height":50,"angle":0,"strokeColor":"#1e1e1e","backgroundColor":"#ffc9c9","fillStyle":"solid","strokeWidth":2,"strokeStyle":"dashed","opacity":100,"roundness":{"type":3}},
      {"id":"e","type":"ellipse","x":150,"y":10,"width":80,"height":40,"angle":0.5,"strokeColor":"#1971c2","backgroundColor":"#a5d8ff","fillStyle":"hachure","strokeWidth":1,"opacity":50},
      {"id":"d","type":"diamond","x":10,"y":100,"width":60,"height":60,"strokeColor":"#000","backgroundColor":"transparent"},
      {"id":"a","type":"arrow","x":100,"y":120,"width":100,"height":0,"points":[[0,0],[100,0]],"strokeColor":"#e03131","strokeWidth":2,"endArrowhead":"triangle","startArrowhead":"bar"},
      {"id":"f","type":"freedraw","x":0,"y":200,"points":[[0,0],[5,5],[10,3],[20,8]],"strokeColor":"#2f9e44","strokeWidth":1},
      {"id":"t","type":"text","x":10,"y":250,"width":120,"height":50,"text":"Hola <mundo>\nsegunda","fontSize":20,"fontFamily":1,"textAlign":"left","strokeColor":"#1e1e1e","lineHeight":1.25},
      {"id":"i","type":"image","x":200,"y":200,"width":40,"height":40,"fileId":"f1","scale":[-1,1]},
      {"id":"x","type":"rectangle","x":0,"y":0,"width":5,"height":5,"isDeleted":true,"strokeColor":"#ff00ff"}
    ],"appState":{"viewBackgroundColor":"#ffffff"},"files":{"f1":{"mimeType":"image/png","id":"f1","dataURL":"data:image/png;base64,iVBORw0KGgo="}}}"##;

    #[test]
    fn todos_los_elementos() {
        let s = excalidraw_a_svg(ESCENA.as_bytes()).unwrap();
        assert!(s.contains("<rect x=\"10\" y=\"10\" width=\"100\" height=\"50\" rx=\"12.5\" fill=\"#ffc9c9\""), "{s}");
        assert!(s.contains("stroke-dasharray=\"8 10\""));
        assert!(s.contains("<ellipse cx=\"190\" cy=\"30\""));
        assert!(s.contains("<pattern id=\"x1\""));
        assert!(s.contains("rotate(28.65 190 30)"));
        assert!(s.contains("opacity=\"0.5\""));
        assert!(s.contains("<path d=\"M40 100L70 130L40 160L10 130Z\" fill=\"none\""));
        assert!(s.contains("stroke=\"#e03131\""));
        assert!(s.contains("Z\" fill=\"#e03131\""), "punta triangular rellena");
        assert!(s.contains("stroke=\"#2f9e44\""));
        assert!(s.contains("Hola &lt;mundo&gt;</tspan><tspan x=\"10\" y=\"294.5\">segunda"), "{s}");
        assert!(s.contains("font-size=\"20\""));
        assert!(s.contains("href=\"data:image/png;base64,iVBORw0KGgo=\""));
        assert!(s.contains("scale(-1 1)"));
        assert!(!s.contains("#ff00ff"));
    }

    #[test]
    fn colores_raros_no_se_cuelan() {
        assert_eq!(color("transparent"), None);
        assert_eq!(color("\"><script>").as_deref(), Some("#1e1e1e"));
        assert!(excalidraw_a_svg(b"{\"a\":1}").is_err());
    }
}
