//! **Documento → HTML que refluye, Markdown y texto.** Lo que importa aquí no es la posición
//! sino el sentido: títulos como `h1`–`h6`, párrafos con su alineación, listas como listas,
//! tablas con sus celdas combinadas y sus fondos, imágenes en su sitio y las franjas de varias
//! columnas como columnas de CSS (que en un teléfono vuelven a ser una).

use std::fmt::Write;

use ucx_modelo::{Alineacion, Bloque, Color, Documento, Ecuacion, Formula, Franja, HojaFlujo, ImagenBloque, Parrafo, Recursos, Tabla, Tramo};

use crate::comun::{color_css, data_uri_imagen, enlace_seguro, escapar, escapar_en, num, pagina_web};
use crate::exacto::dibujo_a_svg;

/// El tamaño de letra del cuerpo: el más usado (por caracteres).
fn tam_del_cuerpo(d: &Documento) -> f32 {
    let mut cuenta: Vec<(i32, usize)> = Vec::new();
    let mut ver = |p: &Parrafo| {
        for r in &p.renglones {
            for t in &r.tramos {
                let k = (t.letra.tam * 2.0).round() as i32;
                match cuenta.iter_mut().find(|x| x.0 == k) {
                    Some(x) => x.1 += t.texto.chars().count(),
                    None => cuenta.push((k, t.texto.chars().count())),
                }
            }
        }
    };
    for h in &d.hojas {
        for b in h.bloques() {
            match b {
                Bloque::Parrafo(p) => ver(p),
                Bloque::Tabla(t) => t.celdas.iter().flat_map(|c| &c.parrafos).for_each(&mut ver),
                _ => {}
            }
        }
    }
    cuenta.iter().max_by_key(|x| x.1).map(|x| x.0 as f32 / 2.0).filter(|t| *t > 1.0).unwrap_or(11.0)
}

fn es_negro(c: Color) -> bool {
    c.r < 40 && c.g < 40 && c.b < 40
}

/// Los tramos de un párrafo unidos en uno solo por formato (los renglones se cosen con un
/// espacio; un guion de partir palabra al final de renglón se quita).
fn tramos_cosidos(p: &Parrafo) -> Vec<Tramo> {
    let mut v: Vec<Tramo> = Vec::new();
    let n = p.renglones.len();
    for (i, r) in p.renglones.iter().enumerate() {
        let k = r.tramos.len();
        for (j, t) in r.tramos.iter().enumerate() {
            let mut t = t.clone();
            if j + 1 == k && i + 1 < n {
                let fin = t.texto.trim_end().to_string();
                let siguiente_minuscula = p.renglones[i + 1].texto().trim_start().chars().next().is_some_and(|c| c.is_lowercase());
                if fin.ends_with('-') && !fin.ends_with(" -") && siguiente_minuscula && fin.chars().rev().nth(1).is_some_and(|c| c.is_alphabetic()) {
                    t.texto = fin[..fin.len() - 1].to_string();
                } else {
                    t.texto = fin + " ";
                }
            }
            match v.last_mut() {
                Some(u) if mismo_formato(u, &t) => u.texto.push_str(&t.texto),
                _ => v.push(t),
            }
        }
    }
    if let Some(u) = v.last_mut() {
        let s = u.texto.trim_end().to_string();
        u.texto = s;
    }
    v.retain(|t| !t.texto.is_empty());
    v
}

fn mismo_formato(a: &Tramo, b: &Tramo) -> bool {
    a.formula.is_none()
        && b.formula.is_none()
        && a.letra.negrita == b.letra.negrita
        && a.letra.cursiva == b.letra.cursiva
        && (a.letra.tam - b.letra.tam).abs() < 0.6
        && a.color == b.color
        && a.subrayado == b.subrayado
        && a.tachado == b.tachado
        && (a.sube > 0.5) == (b.sube > 0.5)
        && (a.sube < -0.5) == (b.sube < -0.5)
        && a.enlace == b.enlace
        && a.resaltado == b.resaltado
        && ucx_fuentes::es_fija(&a.letra.familia) == ucx_fuentes::es_fija(&b.letra.familia)
}

/// Quita el rótulo de lista («•», «1.») del principio de los tramos.
fn sin_rotulo(mut v: Vec<Tramo>, rotulo: &str) -> Vec<Tramo> {
    if let Some(t) = v.first_mut() {
        let s = t.texto.trim_start();
        if let Some(r) = s.strip_prefix(rotulo) {
            t.texto = r.trim_start().to_string();
        }
    }
    if v.first().is_some_and(|t| t.texto.trim().is_empty()) {
        v.remove(0);
        if let Some(t) = v.first_mut() {
            t.texto = t.texto.trim_start().to_string();
        }
    }
    v
}

struct Html<'d> {
    o: String,
    cuerpo: f32,
    recursos: &'d Recursos,
    recursos_arc: std::sync::Arc<Recursos>,
    dibujos: usize,
    titulos: Vec<(u8, String, String)>,
}

impl Html<'_> {
    fn tramos(&mut self, v: &[Tramo], titulo: bool) {
        for t in v {
            if let Some(f) = &t.formula {
                let ini = &t.texto[..t.texto.len() - t.texto.trim_start().len()];
                let fin = &t.texto[t.texto.trim_end().len()..];
                escapar_en(&mut self.o, ini);
                mathml(f, false, &mut self.o);
                escapar_en(&mut self.o, fin);
                continue;
            }
            let centro = t.texto.trim();
            if centro.is_empty() {
                escapar_en(&mut self.o, &t.texto);
                continue;
            }
            let ini = &t.texto[..t.texto.len() - t.texto.trim_start().len()];
            let fin = &t.texto[t.texto.trim_end().len()..];
            escapar_en(&mut self.o, ini);
            let mut cierres: Vec<&str> = Vec::new();
            if let Some(u) = t.enlace.as_ref().filter(|u| enlace_seguro(u)) {
                self.o.push_str("<a href=\"");
                escapar_en(&mut self.o, u);
                self.o.push_str("\">");
                cierres.push("</a>");
            }
            let mut estilo = String::new();
            if !es_negro(t.color) && t.enlace.is_none() {
                let _ = write!(estilo, "color:{};", color_css(t.color));
            }
            if !titulo && t.sube.abs() < 0.5 {
                let k = t.letra.tam / self.cuerpo;
                if (k - 1.0).abs() > 0.12 {
                    let _ = write!(estilo, "font-size:{}em;", num(k.clamp(0.5, 3.0)));
                }
            }
            if ucx_fuentes::es_fija(&t.letra.familia) {
                estilo.push_str("font-family:ui-monospace,Menlo,Consolas,monospace;");
            }
            if let Some(r) = t.resaltado {
                let _ = write!(self.o, "<mark style=\"background:{}\">", color_css(r));
                cierres.push("</mark>");
            }
            if !estilo.is_empty() {
                // Un color oscuro no se lee en modo oscuro: allí se deja el de la página.
                let l = 0.299 * t.color.r as f32 + 0.587 * t.color.g as f32 + 0.114 * t.color.b as f32;
                let clase = if !es_negro(t.color) && t.enlace.is_none() && l < 110.0 { " class=\"cd\"" } else { "" };
                let _ = write!(self.o, "<span{clase} style=\"{estilo}\">");
                cierres.push("</span>");
            }
            for (si, abre, cierra) in [
                (t.letra.negrita && !titulo, "<strong>", "</strong>"),
                (t.letra.cursiva, "<em>", "</em>"),
                (t.subrayado && t.enlace.is_none(), "<u>", "</u>"),
                (t.tachado, "<s>", "</s>"),
                (t.sube > 0.5, "<sup>", "</sup>"),
                (t.sube < -0.5, "<sub>", "</sub>"),
            ] {
                if si {
                    self.o.push_str(abre);
                    cierres.push(cierra);
                }
            }
            escapar_en(&mut self.o, centro);
            for c in cierres.iter().rev() {
                self.o.push_str(c);
            }
            escapar_en(&mut self.o, fin);
        }
    }

    fn estilo_parrafo(p: &Parrafo) -> String {
        let mut s = String::new();
        // (En un párrafo de derecha a izquierda, `dir="rtl"`, la sangría es la de la derecha.)
        let rtl = ucx_modelo::bidi::parrafo_rtl(p);
        match p.alineacion {
            Alineacion::Centro => s.push_str("text-align:center;"),
            Alineacion::Derecha if rtl => {}
            Alineacion::Derecha => s.push_str("text-align:right;"),
            Alineacion::Justificada => s.push_str("text-align:justify;"),
            Alineacion::Izquierda if rtl => s.push_str("text-align:left;"),
            Alineacion::Izquierda => {}
        }
        if p.lista.is_none() && p.sangria > 8.0 && p.titulo.is_none() {
            let _ = write!(s, "margin-{}:{}em;", if rtl { "right" } else { "left" }, num((p.sangria / 12.0).min(8.0)));
        }
        if p.lista.is_none() && p.sangria_primera > 6.0 {
            let _ = write!(s, "text-indent:{}em;", num((p.sangria_primera / 12.0).min(6.0)));
        }
        if let Some(f) = p.fondo {
            let _ = write!(s, "background:{};padding:.2em .4em;", color_css(f));
            if f.r as u32 + f.g as u32 + f.b as u32 > 384 {
                s.push_str("color:#111;");
            }
        }
        s
    }

    fn parrafo(&mut self, p: &Parrafo) {
        let tramos = tramos_cosidos(p);
        if tramos.iter().all(|t| t.texto.trim().is_empty()) {
            return;
        }
        let estilo = Self::estilo_parrafo(p);
        let estilo = if estilo.is_empty() { String::new() } else { format!(" style=\"{estilo}\"") };
        let estilo = if ucx_modelo::bidi::parrafo_rtl(p) { format!(" dir=\"rtl\"{estilo}") } else { estilo };
        if let Some(n) = p.titulo {
            let n = n.clamp(1, 6);
            let texto = p.texto();
            let id = format!("t{}-{}", self.titulos.len() + 1, crate::comun::ancla(&texto));
            self.titulos.push((n, id.clone(), texto));
            let _ = write!(self.o, "<h{n} id=\"{}\"{estilo}>", escapar(&id));
            self.tramos(&tramos, true);
            let _ = write!(self.o, "</h{n}>\n");
        } else {
            let _ = write!(self.o, "<p{estilo}>");
            self.tramos(&tramos, false);
            self.o.push_str("</p>\n");
        }
    }

    /// Una racha de párrafos de lista, anidada por nivel.
    fn lista(&mut self, ps: &[&Parrafo]) {
        let mut pila: Vec<(u8, &str)> = Vec::new();
        for p in ps {
            let l = p.lista.as_ref().unwrap();
            let nivel = l.nivel.min(8);
            while pila.last().is_some_and(|(n, _)| *n > nivel) {
                let (_, c) = pila.pop().unwrap();
                let _ = write!(self.o, "</li></{c}>\n");
            }
            let etiqueta = if l.numerada { "ol" } else { "ul" };
            match pila.last() {
                Some((n, c)) if *n == nivel && *c == etiqueta => self.o.push_str("</li>\n"),
                Some((n, c)) if *n == nivel => {
                    let c = *c;
                    pila.pop();
                    let _ = write!(self.o, "</li></{c}>\n");
                    self.abrir_lista(l, etiqueta);
                    pila.push((nivel, etiqueta));
                }
                _ => {
                    self.abrir_lista(l, etiqueta);
                    pila.push((nivel, etiqueta));
                }
            }
            let valor = if l.numerada { l.rotulo.trim_start_matches('(').trim_end_matches(['.', ')']).split('.').next_back().and_then(|x| x.parse::<u32>().ok()) } else { None };
            match valor {
                Some(v) => {
                    let _ = write!(self.o, "<li value=\"{v}\"");
                }
                None => self.o.push_str("<li"),
            }
            let e = Self::estilo_parrafo(p);
            if !e.is_empty() {
                let _ = write!(self.o, " style=\"{e}\"");
            }
            self.o.push('>');
            let tramos = sin_rotulo(tramos_cosidos(p), &l.rotulo);
            self.tramos(&tramos, false);
        }
        while let Some((_, c)) = pila.pop() {
            let _ = write!(self.o, "</li></{c}>\n");
        }
    }

    fn abrir_lista(&mut self, l: &ucx_modelo::Lista, etiqueta: &str) {
        let tipo = if l.numerada {
            let c = l.rotulo.trim_start_matches('(').chars().next().unwrap_or('1');
            if c.is_ascii_digit() {
                ""
            } else if "ivxlc".contains(c) && l.rotulo.len() > 2 {
                " type=\"i\""
            } else if "IVXLC".contains(c) && l.rotulo.len() > 2 {
                " type=\"I\""
            } else if c.is_ascii_lowercase() {
                " type=\"a\""
            } else if c.is_ascii_uppercase() {
                " type=\"A\""
            } else {
                ""
            }
        } else {
            match l.rotulo.as_str() {
                "○" | "◦" => " style=\"list-style-type:circle\"",
                "▪" | "■" | "□" => " style=\"list-style-type:square\"",
                "–" | "-" | "—" => " style=\"list-style-type:'– '\"",
                "✓" | "✔" => " style=\"list-style-type:'✓ '\"",
                "◆" | "◇" | "❖" => " style=\"list-style-type:'◆ '\"",
                "➢" | "➤" | "►" | "▸" | "→" => " style=\"list-style-type:'➢ '\"",
                _ => "",
            }
        };
        let _ = write!(self.o, "<{etiqueta}{tipo}>\n");
    }

    fn tabla(&mut self, t: &Tabla) {
        let (nf, nc) = (t.filas(), t.cols());
        if nf == 0 || nc == 0 {
            return;
        }
        let ancho = (t.xs[nc] - t.xs[0]).max(1.0);
        self.o.push_str("<div class=\"tabla-caja\"><table");
        if t.con_lineas {
            self.o.push_str(" class=\"con-lineas\"");
        }
        let _ = write!(self.o, " style=\"width:min(100%,{}pt)\">\n<colgroup>", num(ancho));
        for c in 0..nc {
            let _ = write!(self.o, "<col style=\"width:{}%\">", num((t.xs[c + 1] - t.xs[c]) / ancho * 100.0));
        }
        self.o.push_str("</colgroup>\n");
        let mut tapada = vec![false; nf * nc];
        for f in 0..nf {
            self.o.push_str("<tr>");
            for c in 0..nc {
                if tapada[f * nc + c] {
                    continue;
                }
                let Some(celda) = t.celda(f, c) else {
                    self.o.push_str("<td></td>");
                    continue;
                };
                let (fs, cs) = (celda.filas.max(1).min(nf - f), celda.cols.max(1).min(nc - c));
                for ff in f..f + fs {
                    for cc in c..c + cs {
                        tapada[ff * nc + cc] = true;
                    }
                }
                let encabezado = f == 0 && celda.parrafos.iter().flat_map(|p| &p.renglones).flat_map(|r| &r.tramos).all(|x| x.letra.negrita) && !celda.parrafos.is_empty();
                let et = if encabezado { "th" } else { "td" };
                let _ = write!(self.o, "<{et}");
                if cs > 1 {
                    let _ = write!(self.o, " colspan=\"{cs}\"");
                }
                if fs > 1 {
                    let _ = write!(self.o, " rowspan=\"{fs}\"");
                }
                let mut estilo = String::new();
                if let Some(fondo) = celda.fondo {
                    let _ = write!(estilo, "background:{};", color_css(fondo));
                    if fondo.r as u32 + fondo.g as u32 + fondo.b as u32 > 384 {
                        estilo.push_str("color:#111;");
                    }
                }
                match celda.alineacion_vertical {
                    1 => estilo.push_str("vertical-align:middle;"),
                    2 => estilo.push_str("vertical-align:bottom;"),
                    _ => {}
                }
                for (i, lado) in ["top", "right", "bottom", "left"].iter().enumerate() {
                    if let Some(b) = celda.bordes[i] {
                        let _ = write!(estilo, "border-{lado}:{}px solid {};", num((b.grosor * 96.0 / 72.0).clamp(0.5, 6.0)), color_css(b.color));
                    }
                }
                let rtl = celda.parrafos.first().is_some_and(ucx_modelo::bidi::parrafo_rtl);
                if rtl {
                    self.o.push_str(" dir=\"rtl\"");
                }
                if let Some(a) = celda.parrafos.first().map(|p| p.alineacion) {
                    match a {
                        Alineacion::Centro => estilo.push_str("text-align:center;"),
                        Alineacion::Derecha if rtl => {}
                        Alineacion::Derecha => estilo.push_str("text-align:right;"),
                        Alineacion::Izquierda if rtl => estilo.push_str("text-align:left;"),
                        _ => {}
                    }
                }
                if !estilo.is_empty() {
                    let _ = write!(self.o, " style=\"{estilo}\"");
                }
                self.o.push('>');
                for (i, p) in celda.parrafos.iter().enumerate() {
                    if i > 0 {
                        self.o.push_str("<br>");
                    }
                    let tr = tramos_cosidos(p);
                    self.tramos(&tr, false);
                }
                let _ = write!(self.o, "</{et}>");
            }
            self.o.push_str("</tr>\n");
        }
        self.o.push_str("</table></div>\n");
    }

    fn imagen(&mut self, i: &ImagenBloque) {
        let Some(uri) = self.recursos.bytes(&i.id).and_then(|b| data_uri_imagen(&b)) else { return };
        let _ = write!(
            self.o,
            "<figure><img src=\"{uri}\" alt=\"\" loading=\"lazy\" style=\"width:{}pt\"></figure>\n",
            num(i.caja.ancho.max(4.0))
        );
    }

    fn bloques(&mut self, bs: &[Bloque]) {
        let mut i = 0;
        while i < bs.len() {
            match &bs[i] {
                Bloque::Parrafo(p) if p.lista.is_some() && p.titulo.is_none() => {
                    let mut j = i;
                    let mut racha = Vec::new();
                    while let Some(Bloque::Parrafo(q)) = bs.get(j) {
                        if q.lista.is_none() || q.titulo.is_some() {
                            break;
                        }
                        racha.push(q);
                        j += 1;
                    }
                    self.lista(&racha);
                    i = j;
                    continue;
                }
                Bloque::Parrafo(p) => self.parrafo(p),
                Bloque::Tabla(t) => self.tabla(t),
                Bloque::Imagen(im) => self.imagen(im),
                Bloque::Formula(e) => self.ecuacion(e),
                Bloque::Dibujo(d) => {
                    if d.elementos.is_empty() || d.caja.ancho < 2.0 || d.caja.alto < 2.0 {
                        i += 1;
                        continue;
                    }
                    self.dibujos += 1;
                    let svg = dibujo_a_svg(&d.elementos, d.caja, &self.recursos_arc, self.dibujos);
                    let _ = write!(self.o, "<figure class=\"dibujo\">{svg}</figure>\n");
                }
            }
            i += 1;
        }
    }

    fn ecuacion(&mut self, e: &Ecuacion) {
        self.o.push_str("<div class=\"ecuacion\">");
        mathml(&e.formula, true, &mut self.o);
        if let Some(n) = &e.numero {
            self.o.push_str("<span class=\"num-ec\">");
            escapar_en(&mut self.o, n);
            self.o.push_str("</span>");
        }
        self.o.push_str("</div>\n");
    }

    fn franja(&mut self, f: &Franja) {
        let n = f.bloques.iter().filter(|c| !c.is_empty()).count();
        if n > 1 {
            let _ = write!(self.o, "<div class=\"columnas\" style=\"column-count:{n}\">\n");
            let mut primera = true;
            for col in f.bloques.iter().filter(|c| !c.is_empty()) {
                if !primera {
                    self.o.push_str("<div class=\"salto-col\"></div>\n");
                }
                primera = false;
                self.bloques(col);
            }
            self.o.push_str("</div>\n");
        } else {
            for col in &f.bloques {
                self.bloques(col);
            }
        }
    }

    fn hoja(&mut self, h: &HojaFlujo, i: usize) {
        let _ = write!(self.o, "<section class=\"hoja-flujo\" id=\"hoja-{}\">\n", i + 1);
        // Las imágenes flotantes van donde caen, entre las franjas.
        let mut flot: Vec<&ImagenBloque> = h.flotantes.iter().filter_map(|b| if let Bloque::Imagen(im) = b { Some(im) } else { None }).collect();
        flot.sort_by(|a, b| a.caja.y.total_cmp(&b.caja.y));
        let mut k = 0;
        for f in &h.franjas {
            while k < flot.len() && flot[k].caja.y < f.y0 {
                if flot[k].caja.ancho * flot[k].caja.alto < h.ancho * h.alto * 0.8 {
                    self.imagen(flot[k]);
                }
                k += 1;
            }
            self.franja(f);
        }
        for im in &flot[k..] {
            if im.caja.ancho * im.caja.alto < h.ancho * h.alto * 0.8 {
                self.imagen(im);
            }
        }
        self.o.push_str("</section>\n");
    }
}

const ESTILO_FLUJO: &str = r#"
.lectura{background:var(--papel);max-width:50rem;margin:24px auto;padding:40px 48px 64px;border-radius:6px;box-shadow:var(--sombra)}
.lectura p{margin:.55em 0;hyphens:auto;-webkit-hyphens:auto}
@media (prefers-color-scheme:dark){.lectura .cd{color:inherit!important}}
.lectura figure{margin:1em 0;text-align:center}
.lectura figure img{border-radius:2px}
.lectura .dibujo svg{max-width:100%}
.lectura .ecuacion{display:flex;align-items:center;margin:.8em 0;overflow-x:auto}
.lectura .ecuacion math{flex:1;font-size:1.1em}
.lectura .num-ec{margin-left:1em}
.lectura .columnas{column-gap:2.2em;margin:.6em 0}
.lectura .columnas>*{break-inside:avoid-column}
.lectura .salto-col{break-before:column;height:0}
.lectura table.con-lineas td,.lectura table.con-lineas th{border-color:var(--tinta)}
.lectura th{background:transparent;font-weight:700}
.hoja-flujo+.hoja-flujo{border-top:1px dashed var(--filete);margin-top:2em;padding-top:1.4em}
.indice{font-size:.95em;border:1px solid var(--filete);border-radius:8px;padding:.6em 1em;margin-bottom:1.6em}
.indice summary{cursor:pointer;font-weight:600}
.indice a{text-decoration:none;color:inherit}.indice a:hover{color:var(--acento)}
.indice ul{list-style:none;padding-left:0;margin:.4em 0}
@media (max-width:640px){.lectura{margin:0;padding:20px 16px 48px;border-radius:0;box-shadow:none}.lectura .columnas{column-count:1!important}.lectura .salto-col{display:none}}
@media print{.lectura{box-shadow:none;margin:0;max-width:none;padding:0}.hoja-flujo+.hoja-flujo{border:none;break-before:page;margin:0;padding:0}.indice{display:none}}
"#;

/// El documento como HTML que refluye: semántico, adaptable y legible en un teléfono.
pub fn documento_a_html(d: &Documento, titulo: &str) -> String {
    let mut h = Html { o: String::with_capacity(64 * 1024), cuerpo: tam_del_cuerpo(d), recursos: &d.recursos, recursos_arc: d.recursos.clone(), dibujos: 0, titulos: Vec::new() };
    for (i, hoja) in d.hojas.iter().enumerate() {
        h.hoja(hoja, i);
    }
    let titulo = if titulo.trim().is_empty() { d.meta.titulo.clone().unwrap_or_default() } else { titulo.to_string() };
    let mut cuerpo = String::with_capacity(h.o.len() + 4096);
    cuerpo.push_str("<article class=\"lectura\">\n");
    if h.titulos.len() >= 3 {
        cuerpo.push_str("<details class=\"indice\"><summary>Índice</summary><ul>\n");
        let min = h.titulos.iter().map(|t| t.0).min().unwrap_or(1);
        for (n, id, t) in &h.titulos {
            let _ = write!(cuerpo, "<li style=\"padding-left:{}em\"><a href=\"#{}\">{}</a></li>\n", (n - min) as f32 * 1.2, escapar(id), escapar(t));
        }
        cuerpo.push_str("</ul></details>\n");
    }
    cuerpo.push_str(&h.o);
    cuerpo.push_str("</article>\n<div class=\"pie-gen no-imprimir\">Universal Converter PROMAX</div>");
    let estilo = format!("{ESTILO_FLUJO}.lectura{{font-size:{}px}}\n", num((h.cuerpo * 96.0 / 72.0).clamp(14.0, 19.0)));
    pagina_web(&titulo, d.meta.idioma.as_deref().unwrap_or(""), &estilo, &cuerpo, "")
}

// ───────────────────────────── Markdown ─────────────────────────────

/// Escapa lo que Markdown leería como formato.
fn escapar_md(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '<' | '>' | '|' | '~') {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// Lo que al principio de una línea Markdown tomaría por título o lista.
fn proteger_inicio(s: String) -> String {
    let t = s.trim_start();
    let peligro = t.starts_with('#') || t.starts_with("- ") || t.starts_with("+ ") || t.starts_with("= ") || {
        let dig: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
        !dig.is_empty() && (t[dig.len()..].starts_with(". ") || t[dig.len()..].starts_with(") "))
    };
    if !peligro {
        return s;
    }
    if t.starts_with('#') || t.starts_with('-') || t.starts_with('+') || t.starts_with('=') {
        format!("\\{t}")
    } else {
        let p = t.find(['.', ')']).unwrap_or(0);
        format!("{}\\{}", &t[..p], &t[p..])
    }
}

fn md_tramos(v: &[Tramo], titulo: bool) -> String {
    let mut o = String::new();
    for t in v {
        let texto = t.texto.as_str();
        if let Some(f) = &t.formula {
            let ini = &texto[..texto.len() - texto.trim_start().len()];
            let fin = &texto[texto.trim_end().len()..];
            let _ = write!(o, "{ini}${}${fin}", f.latex());
            continue;
        }
        // Los espacios de los bordes van fuera de las marcas (`** hola**` no es negrita).
        let ini = &texto[..texto.len() - texto.trim_start().len()];
        let fin = &texto[texto.trim_end().len()..];
        let centro = texto.trim();
        if centro.is_empty() {
            o.push_str(texto);
            continue;
        }
        let mut s = escapar_md(centro);
        if t.tachado {
            s = format!("~~{s}~~");
        }
        if t.letra.cursiva {
            s = format!("*{s}*");
        }
        if t.letra.negrita && !titulo {
            s = format!("**{s}**");
        }
        if t.sube > 0.5 {
            s = format!("<sup>{s}</sup>");
        } else if t.sube < -0.5 {
            s = format!("<sub>{s}</sub>");
        }
        if let Some(u) = t.enlace.as_ref().filter(|u| enlace_seguro(u)) {
            s = format!("[{s}](<{}>)", u.replace(['<', '>', '\n'], ""));
        }
        o.push_str(ini);
        o.push_str(&s);
        o.push_str(fin);
    }
    // `**a****b**` → `**ab**`.
    o.replace("****", "")
}

fn md_parrafo(o: &mut String, p: &Parrafo) {
    let tr = tramos_cosidos(p);
    if tr.iter().all(|t| t.texto.trim().is_empty()) {
        return;
    }
    if let Some(n) = p.titulo {
        let _ = write!(o, "{} {}\n\n", "#".repeat(n.clamp(1, 6) as usize), md_tramos(&tr, true).replace('\n', " "));
    } else if let Some(l) = &p.lista {
        let sangria = "   ".repeat(l.nivel.min(8) as usize);
        let marca = if l.numerada {
            let v = l.rotulo.trim_start_matches('(').trim_end_matches(['.', ')']).split('.').next_back().and_then(|x| x.parse::<u32>().ok()).unwrap_or(1);
            format!("{v}.")
        } else {
            "-".into()
        };
        let _ = write!(o, "{sangria}{marca} {}\n", md_tramos(&sin_rotulo(tr, &l.rotulo), false));
    } else {
        let _ = write!(o, "{}\n\n", proteger_inicio(md_tramos(&tr, false)));
    }
}

fn md_tabla(o: &mut String, t: &Tabla) {
    let (nf, nc) = (t.filas(), t.cols());
    if nf == 0 || nc == 0 {
        return;
    }
    let mut rejilla = vec![String::new(); nf * nc];
    for c in &t.celdas {
        if c.fila < nf && c.col < nc {
            let s: Vec<String> = c.parrafos.iter().map(|p| md_tramos(&tramos_cosidos(p), false)).filter(|s| !s.is_empty()).collect();
            rejilla[c.fila * nc + c.col] = s.join("<br>").replace('\n', " ");
        }
    }
    for f in 0..nf {
        o.push('|');
        for c in 0..nc {
            let _ = write!(o, " {} |", rejilla[f * nc + c]);
        }
        o.push('\n');
        if f == 0 {
            o.push('|');
            for _ in 0..nc {
                o.push_str(" --- |");
            }
            o.push('\n');
        }
    }
    o.push('\n');
}

fn md_bloques(o: &mut String, bs: &[Bloque], r: &Recursos) {
    let mut en_lista = false;
    for b in bs {
        let es_lista = matches!(b, Bloque::Parrafo(p) if p.lista.is_some() && p.titulo.is_none());
        if en_lista && !es_lista {
            o.push('\n');
        }
        en_lista = es_lista;
        match b {
            Bloque::Parrafo(p) => md_parrafo(o, p),
            Bloque::Tabla(t) => md_tabla(o, t),
            Bloque::Imagen(i) => {
                if let Some(uri) = r.bytes(&i.id).and_then(|b| data_uri_imagen(&b)) {
                    let _ = write!(o, "![imagen]({uri})\n\n");
                }
            }
            Bloque::Formula(e) => {
                let numero = e.numero.as_deref().map(|n| format!(" \\tag{{{}}}", n.trim_start_matches('(').trim_end_matches(')'))).unwrap_or_default();
                let _ = write!(o, "$${}{numero}$$\n\n", e.formula.latex());
            }
            Bloque::Dibujo(_) => {}
        }
    }
    if en_lista {
        o.push('\n');
    }
}

// ───────────────────────────── MathML ─────────────────────────────

/// Una fórmula como MathML (`<math>`), que pintan todos los navegadores.
fn mathml(f: &Formula, aparte: bool, o: &mut String) {
    o.push_str(if aparte { "<math display=\"block\">" } else { "<math>" });
    mml(f, o);
    o.push_str("</math>");
}

fn mml(f: &Formula, o: &mut String) {
    let fila = |f: &Formula, o: &mut String| {
        o.push_str("<mrow>");
        mml(f, o);
        o.push_str("</mrow>");
    };
    match f {
        Formula::Fila(v) => v.iter().for_each(|x| mml(x, o)),
        Formula::Texto { s, italica } => mml_texto(s, *italica, o),
        Formula::Sub { base, sub } => {
            o.push_str("<msub>");
            fila(base, o);
            fila(sub, o);
            o.push_str("</msub>");
        }
        Formula::Sup { base, sup } => {
            o.push_str("<msup>");
            fila(base, o);
            fila(sup, o);
            o.push_str("</msup>");
        }
        Formula::SubSup { base, sub, sup } => {
            o.push_str("<msubsup>");
            fila(base, o);
            fila(sub, o);
            fila(sup, o);
            o.push_str("</msubsup>");
        }
        Formula::Fraccion { num, den } => {
            o.push_str("<mfrac>");
            fila(num, o);
            fila(den, o);
            o.push_str("</mfrac>");
        }
        Formula::Raiz { radicando, indice: None } => {
            o.push_str("<msqrt>");
            mml(radicando, o);
            o.push_str("</msqrt>");
        }
        Formula::Raiz { radicando, indice: Some(i) } => {
            o.push_str("<mroot>");
            fila(radicando, o);
            fila(i, o);
            o.push_str("</mroot>");
        }
        Formula::Delimitado { abre, cierra, contenido } => {
            o.push_str("<mrow><mo>");
            escapar_en(o, abre);
            o.push_str("</mo>");
            mml(contenido, o);
            o.push_str("<mo>");
            escapar_en(o, cierra);
            o.push_str("</mo></mrow>");
        }
        Formula::Operador { op, bajo, sobre, cuerpo } => {
            let etq = match (bajo, sobre) {
                (Some(_), Some(_)) => "munderover",
                (Some(_), None) => "munder",
                (None, Some(_)) => "mover",
                (None, None) => "",
            };
            if !etq.is_empty() {
                let _ = write!(o, "<{etq}>");
            }
            o.push_str("<mo>");
            escapar_en(o, op);
            o.push_str("</mo>");
            if let Some(b) = bajo {
                fila(b, o);
            }
            if let Some(s) = sobre {
                fila(s, o);
            }
            if !etq.is_empty() {
                let _ = write!(o, "</{etq}>");
            }
            mml(cuerpo, o);
        }
        Formula::Matriz { filas } => {
            o.push_str("<mtable>");
            for f in filas {
                o.push_str("<mtr>");
                for c in f {
                    o.push_str("<mtd>");
                    mml(c, o);
                    o.push_str("</mtd>");
                }
                o.push_str("</mtr>");
            }
            o.push_str("</mtable>");
        }
    }
}

/// Un texto de fórmula en piezas de MathML: variables (`mi`, una por letra), números (`mn`),
/// signos (`mo`) y palabras rectas (`mi mathvariant="normal"`).
fn mml_texto(s: &str, italica: bool, o: &mut String) {
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            o.push_str("<mspace width=\"0.3em\"/>");
            i += 1;
        } else if c.is_ascii_digit() {
            let j = (i..cs.len()).find(|&j| !(cs[j].is_ascii_digit() || cs[j] == '.')).unwrap_or(cs.len());
            o.push_str("<mn>");
            escapar_en(o, &cs[i..j].iter().collect::<String>());
            o.push_str("</mn>");
            i = j;
        } else if c.is_alphabetic() {
            let j = (i..cs.len()).find(|&j| !cs[j].is_alphabetic()).unwrap_or(cs.len());
            if italica {
                for ch in &cs[i..j] {
                    o.push_str("<mi>");
                    escapar_en(o, &ch.to_string());
                    o.push_str("</mi>");
                }
            } else {
                o.push_str("<mi mathvariant=\"normal\">");
                escapar_en(o, &cs[i..j].iter().collect::<String>());
                o.push_str("</mi>");
            }
            i = j;
        } else {
            o.push_str("<mo>");
            escapar_en(o, &c.to_string());
            o.push_str("</mo>");
            i += 1;
        }
    }
}

/// El documento como Markdown de GitHub (títulos, listas, tablas, énfasis, enlaces, imágenes
/// como `data:`).
pub fn documento_a_markdown(d: &Documento) -> String {
    let mut o = String::new();
    for (i, h) in d.hojas.iter().enumerate() {
        if i > 0 && !o.is_empty() {
            o.push_str("---\n\n");
        }
        for f in &h.franjas {
            for col in &f.bloques {
                md_bloques(&mut o, col, &d.recursos);
            }
        }
    }
    while o.ends_with("\n\n") {
        o.pop();
    }
    o
}

/// El documento como texto plano: un párrafo por línea, las tablas con tabuladores y un salto
/// de página (`\f`) entre hojas.
pub fn documento_a_texto(d: &Documento) -> String {
    let mut s = d.texto();
    while s.ends_with('\u{c}') || s.ends_with('\n') {
        s.pop();
    }
    s.push('\n');
    s
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use ucx_modelo::{Borde, Celda, Letra, Lista, Meta, Origen, Rect, Renglon};

    fn tramo(s: &str, negrita: bool) -> Tramo {
        let mut letra = Letra::nueva("Calibri", 11.0);
        letra.negrita = negrita;
        Tramo { texto: s.into(), letra, color: Color::NEGRO, x: 0.0, ancho: 10.0, subrayado: false, tachado: false, sube: 0.0, enlace: None, resaltado: None, formula: None }
    }

    fn parrafo(renglones: Vec<Vec<Tramo>>) -> Parrafo {
        Parrafo {
            caja: Rect::default(),
            renglones: renglones.into_iter().map(|t| Renglon { base: 0.0, caja: Rect::default(), tramos: t }).collect(),
            alineacion: Alineacion::Izquierda,
            sangria: 0.0,
            sangria_primera: 0.0,
            sangria_derecha: 0.0,
            antes: 0.0,
            interlineado: 13.0,
            titulo: None,
            lista: None,
            tabulaciones: vec![],
            fondo: None,
        }
    }

    fn documento(bloques: Vec<Bloque>) -> Documento {
        let h = HojaFlujo {
            ancho: 595.0,
            alto: 842.0,
            margenes: [72.0; 4],
            franjas: vec![Franja { y0: 0.0, y1: 842.0, columnas: vec![(72.0, 523.0)], bloques: vec![bloques] }],
            flotantes: vec![],
            fondo: None,
            original: None,
        };
        Documento { hojas: vec![h], recursos: Recursos::nuevo(), meta: Meta::default(), origen: Origen::Pdf }
    }

    fn ejemplo() -> Documento {
        let mut t = parrafo(vec![vec![tramo("Informe <final>", true)]]);
        t.titulo = Some(1);
        let mut p = parrafo(vec![vec![tramo("Una pala", false), tramo("bra", true)], vec![tramo("parti-", false)], vec![tramo("da y *más*.", false)]]);
        p.alineacion = Alineacion::Justificada;
        let mut l1 = parrafo(vec![vec![tramo("• Uno", false)]]);
        l1.lista = Some(Lista { numerada: false, nivel: 0, rotulo: "•".into(), color: None, tam: None, sube: 0.0 });
        let mut l2 = parrafo(vec![vec![tramo("1. Dos", false)]]);
        l2.lista = Some(Lista { numerada: true, nivel: 1, rotulo: "1.".into(), color: None, tam: None, sube: 0.0 });
        let celda = |f, c, s: &str, cols| Celda {
            fila: f,
            col: c,
            filas: 1,
            cols,
            parrafos: vec![parrafo(vec![vec![tramo(s, f == 0)]])],
            fondo: if f == 0 { Some(Color::rgb(220, 230, 240)) } else { None },
            bordes: [Some(Borde { color: Color::NEGRO, grosor: 0.5 }), None, None, None],
            alineacion_vertical: 0,
        };
        let tabla = Tabla {
            caja: Rect::default(),
            xs: vec![0.0, 100.0, 200.0],
            ys: vec![0.0, 20.0, 40.0],
            celdas: vec![celda(0, 0, "A", 1), celda(0, 1, "B|C", 1), celda(1, 0, "ancha", 2)],
            con_lineas: true,
        };
        documento(vec![Bloque::Parrafo(t), Bloque::Parrafo(p), Bloque::Parrafo(l1), Bloque::Parrafo(l2), Bloque::Tabla(tabla)])
    }

    #[test]
    fn html_semantico() {
        let h = documento_a_html(&ejemplo(), "");
        assert!(h.contains("<h1 id=\"t1-informe-final\">Informe &lt;final&gt;</h1>"), "{h}");
        assert!(h.contains("<p style=\"text-align:justify;\">Una pala<strong>bra</strong> partida y *más*.</p>"), "{h}");
        assert!(h.contains("<ul>\n<li>Uno<ol>\n<li value=\"1\">Dos</li></ol>\n</li></ul>"), "{h}");
        assert!(h.contains("colspan=\"2\""));
        assert!(h.contains("background:#dce6f0"));
        assert!(h.contains("<th"));
    }

    #[test]
    fn markdown_con_tabla() {
        let m = documento_a_markdown(&ejemplo());
        assert!(m.starts_with("# Informe \\<final\\>\n\n"), "{m}");
        assert!(m.contains("Una pala**bra** partida y \\*más\\*."), "{m}");
        assert!(m.contains("- Uno\n   1. Dos\n"), "{m}");
        assert!(m.contains("| **A** | **B\\|C** |\n| --- | --- |\n| ancha |  |"), "{m}");
    }

    #[test]
    fn texto_plano() {
        let t = documento_a_texto(&ejemplo());
        assert!(t.starts_with("Informe <final>\n"));
        assert!(t.contains("A\tB|C"));
        assert!(!t.ends_with('\u{c}'));
    }
}
