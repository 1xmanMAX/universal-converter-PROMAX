//! **OpenDocument de presentación (`.odp`) a PowerPoint** (lo mejor posible): tamaño de la
//! diapositiva, fondo, marcos de texto en su sitio con su letra (estilos de presentación,
//! párrafo y carácter), viñetas, formas (geometría, relleno, línea, giro), líneas, imágenes,
//! tablas (cada celda como un cuadro) y los objetos fijos de la página maestra.

use std::collections::HashMap;

use roxmltree::Node;

use crate::modelo::*;
use crate::odf::*;
use crate::pptx::{Diapositiva, Forma, ParrafoD, Presentacion};
use crate::zipw::Paquete;

const MAX_FORMAS: usize = 20_000;

impl<'a, 'i> Estilos<'a, 'i> {
    /// Aplica la cadena de un estilo (sin el de por defecto) sobre `par` y `car`.
    fn aplicar(
        &self,
        familia: &str,
        nombre: Option<&str>,
        par: &mut EstiloPar,
        car: &mut EstiloCar,
    ) {
        let tiene_def = self.defecto.contains_key(familia);
        let cadena = self.cadena(familia, nombre);
        for n in cadena.iter().skip(tiene_def as usize) {
            if let Some(p) = hijo(*n, NS_STYLE, "text-properties") {
                self.texto(p, car);
            }
            if let Some(p) = hijo(*n, NS_STYLE, "paragraph-properties") {
                self.parrafo(p, par, car.tam.unwrap_or(18.0));
            }
        }
    }

    /// Una propiedad gráfica de un estilo (con herencia).
    fn grafica(
        &self,
        familia: &str,
        nombre: Option<&str>,
        ns: &str,
        attr: &str,
    ) -> Option<&'a str> {
        self.propiedad(familia, nombre, "graphic-properties", ns, attr)
    }
}

struct Lector<'a, 'i> {
    est: &'a Estilos<'a, 'i>,
    zip: &'a mut Paquete,
    imagenes: HashMap<String, Option<Vec<u8>>>,
    formas: usize,
}

fn geometria(t: &str) -> &str {
    if let Some(o) = t.strip_prefix("ooxml-") {
        return o;
    }
    match t {
        "rectangle" | "rect" | "flowchart-process" => "rect",
        "ellipse" | "circle" | "flowchart-connector" => "ellipse",
        "round-rectangle" | "round-square" | "flowchart-alternate-process" => "roundRect",
        "isosceles-triangle" => "triangle",
        "right-triangle" => "rtTriangle",
        "diamond" | "flowchart-decision" => "diamond",
        "parallelogram" | "flowchart-data" => "parallelogram",
        "trapezoid" => "trapezoid",
        "pentagon" => "pentagon",
        "hexagon" => "hexagon",
        "octagon" => "octagon",
        "right-arrow" => "rightArrow",
        "left-arrow" => "leftArrow",
        "up-arrow" => "upArrow",
        "down-arrow" => "downArrow",
        "left-right-arrow" => "leftRightArrow",
        "star5" => "star5",
        "star4" => "star4",
        "star8" => "star8",
        "heart" => "heart",
        "smiley" => "smileyFace",
        "cloud" => "cloud",
        "can" | "flowchart-magnetic-disk" => "can",
        "cube" => "cube",
        "frame" => "frame",
        "ring" => "donut",
        "moon" => "moon",
        "sun" => "sun",
        "flowchart-terminator" => "flowChartTerminator",
        "flowchart-document" => "flowChartDocument",
        "chevron" => "chevron",
        "mso-spt100" => "rect",
        _ => "rect",
    }
}

/// `rotate (0.52) translate (2cm 3cm)` → (grados horarios, tx, ty).
fn transformacion(t: &str) -> Option<(f32, f32, f32)> {
    let mut giro = 0.0f32;
    let (mut tx, mut ty) = (0.0, 0.0);
    let mut resto = t;
    while let Some(i) = resto.find('(') {
        let nombre = resto[..i].trim();
        let f = resto[i..].find(')')? + i;
        let args: Vec<&str> = resto[i + 1..f]
            .split([' ', ','])
            .filter(|s| !s.is_empty())
            .collect();
        match nombre {
            "rotate" => giro = args.first()?.parse::<f32>().ok()?,
            "translate" => {
                tx = medida(args.first()?)?;
                ty = args.get(1).and_then(|v| medida(v)).unwrap_or(0.0);
            }
            _ => {}
        }
        resto = &resto[f + 1..];
    }
    Some((-giro.to_degrees(), tx, ty))
}

impl<'a, 'i> Lector<'a, 'i> {
    fn imagen(&mut self, href: &str) -> Option<Vec<u8>> {
        if href.starts_with("http") || href.len() > 1000 {
            return None;
        }
        let href = href.trim_start_matches("./");
        if !self.imagenes.contains_key(href) {
            let d = self.zip.leer(href);
            self.imagenes.insert(href.to_string(), d);
        }
        self.imagenes.get(href).cloned().flatten().filter(|d| {
            matches!(
                tipo_imagen(d).0,
                "png" | "jpeg" | "gif" | "bmp" | "emf" | "wmf" | "tiff" | "svg"
            )
        })
    }

    /// La familia y el nombre del estilo de una forma.
    fn estilo_de<'b>(n: Node<'b, '_>) -> (&'static str, Option<&'b str>) {
        if let Some(p) = at(n, NS_PRES, "style-name") {
            ("presentation", Some(p))
        } else {
            ("graphic", at(n, NS_DRAW, "style-name"))
        }
    }

    fn caja(&self, n: Node, f: &mut Forma) {
        let (fam, est) = Self::estilo_de(n);
        let g = |a: &str, ns: &str| self.est.grafica(fam, est, ns, a);
        match g("fill", NS_DRAW) {
            Some("solid") => f.relleno = g("fill-color", NS_DRAW).and_then(color_hex),
            Some("gradient") => {
                f.relleno = g("fill-gradient-name", NS_DRAW)
                    .and_then(|nombre| self.est.gradientes.get(nombre))
                    .and_then(|gr| at(*gr, NS_DRAW, "start-color").and_then(color_hex))
                    .or_else(|| g("fill-color", NS_DRAW).and_then(color_hex))
            }
            _ => {}
        }
        match g("stroke", NS_DRAW) {
            Some("solid") | Some("dash") => {
                let c = g("stroke-color", NS_SVG)
                    .and_then(color_hex)
                    .unwrap_or([0, 0, 0]);
                let w = g("stroke-width", NS_SVG)
                    .and_then(medida)
                    .unwrap_or(0.75)
                    .max(0.5);
                f.linea = Some((c, w));
            }
            _ => {}
        }
        let pad = |a: &str| g(a, NS_FO).and_then(medida);
        let p0 = pad("padding");
        f.margenes = [
            pad("padding-left").or(p0).unwrap_or(7.2),
            pad("padding-top").or(p0).unwrap_or(3.6),
            pad("padding-right").or(p0).unwrap_or(7.2),
            pad("padding-bottom").or(p0).unwrap_or(3.6),
        ];
        f.ancla = match g("textarea-vertical-align", NS_DRAW) {
            Some("middle") => Vertical::Centro,
            Some("bottom") => Vertical::Abajo,
            _ => Vertical::Arriba,
        };
        f.ajustar = g("wrap-option", NS_FO) != Some("no-wrap");
    }

    fn posicion(n: Node, f: &mut Forma) {
        f.ancho = at(n, NS_SVG, "width")
            .and_then(medida)
            .unwrap_or(0.0)
            .max(0.0);
        f.alto = at(n, NS_SVG, "height")
            .and_then(medida)
            .unwrap_or(0.0)
            .max(0.0);
        f.x = at(n, NS_SVG, "x").and_then(medida).unwrap_or(0.0);
        f.y = at(n, NS_SVG, "y").and_then(medida).unwrap_or(0.0);
        if let Some((giro, tx, ty)) = at(n, NS_DRAW, "transform").and_then(transformacion) {
            // ODF gira alrededor de la esquina y luego traslada; PowerPoint gira alrededor del centro.
            let r = (-giro).to_radians();
            let (cx, cy) = (f.ancho / 2.0, f.alto / 2.0);
            let (rx, ry) = (cx * r.cos() - cy * r.sin(), cx * r.sin() + cy * r.cos());
            let (centro_x, centro_y) = (tx + rx, ty + ry);
            f.x = centro_x - cx;
            f.y = centro_y - cy;
            f.giro = giro;
        }
    }

    /// Los párrafos de una forma (con listas).
    fn parrafos(
        &self,
        n: Node,
        base_par: &EstiloPar,
        base_car: &EstiloCar,
        lista: Option<(&str, u8)>,
        o: &mut Vec<ParrafoD>,
        prof: usize,
    ) {
        if prof > 32 {
            return;
        }
        for c in n.children().filter(|c| c.is_element()) {
            if es(c, NS_TEXT, "p") || es(c, NS_TEXT, "h") {
                if o.len() < 10_000 {
                    o.push(self.parrafo(c, base_par, base_car, lista));
                }
            } else if es(c, NS_TEXT, "list") {
                let nombre = at(c, NS_TEXT, "style-name").or(lista.map(|l| l.0));
                let nivel = lista.map(|l| l.1 + 1).unwrap_or(0);
                self.parrafos_lista(c, base_par, base_car, nombre, nivel, o, prof + 1);
            }
        }
    }

    fn parrafo(
        &self,
        c: Node,
        base_par: &EstiloPar,
        base_car: &EstiloCar,
        lista: Option<(&str, u8)>,
    ) -> ParrafoD {
        let mut par = base_par.clone();
        let mut car = base_car.clone();
        self.est.aplicar(
            "paragraph",
            at(c, NS_TEXT, "style-name"),
            &mut par,
            &mut car,
        );
        let mut pd = ParrafoD {
            alineacion: par.alineacion,
            sangria: par.sangria_izq.unwrap_or(0.0),
            primera: par.primera.unwrap_or(0.0),
            antes: par.antes,
            despues: par.despues,
            interlineado: match par.interlineado {
                Some(Interlineado::Multiple(m)) => Some(m),
                _ => None,
            },
            car: car.clone(),
            ..Default::default()
        };
        if let Some((nombre, nivel)) = lista
            && let Some(ls) = self.est.listas.get(nombre)
        {
            let l = lista_de(*ls, self.est);
            let nv = &l.niveles[nivel.min(8) as usize];
            if nv.formato == "bullet" {
                let mut ch = nv.texto.clone();
                if ch == "\u{F0B7}" || ch == "●" {
                    ch = "•".into();
                }
                pd.vineta = Some((
                    ch,
                    nv.fuente
                        .clone()
                        .filter(|f| f != "Symbol" && f != "OpenSymbol"),
                    nv.car.color,
                ));
            } else if nv.formato != "none" {
                let t = match nv.formato.as_str() {
                    "lowerLetter" => "alphaLcPeriod",
                    "upperLetter" => "alphaUcPeriod",
                    "lowerRoman" => "romanLcPeriod",
                    "upperRoman" => "romanUcPeriod",
                    _ if nv.texto.ends_with(')') => "arabicParenR",
                    _ => "arabicPeriod",
                };
                pd.numeracion = Some((t.into(), nv.inicio));
            }
            if pd.sangria == 0.0 {
                pd.sangria = nv.sangria;
                pd.primera = -nv.colgante;
            }
        }
        let mut blanco = true;
        self.en_linea(c, &car, &mut pd.tramos, &mut blanco, 0);
        if let Some(Linea::Texto(t, _)) = pd.tramos.last_mut() {
            let k = t.trim_end_matches(' ').len();
            t.truncate(k);
        }
        pd
    }

    fn parrafos_uno(
        &self,
        x: Node,
        base_par: &EstiloPar,
        base_car: &EstiloCar,
        lista: Option<(&str, u8)>,
        o: &mut Vec<ParrafoD>,
        _prof: usize,
    ) {
        if (es(x, NS_TEXT, "p") || es(x, NS_TEXT, "h")) && o.len() < 10_000 {
            o.push(self.parrafo(x, base_par, base_car, lista));
        }
    }

    fn parrafos_lista(
        &self,
        l: Node,
        base_par: &EstiloPar,
        base_car: &EstiloCar,
        nombre: Option<&str>,
        nivel: u8,
        o: &mut Vec<ParrafoD>,
        prof: usize,
    ) {
        if prof > 32 {
            return;
        }
        for it in l
            .children()
            .filter(|x| es(*x, NS_TEXT, "list-item") || es(*x, NS_TEXT, "list-header"))
        {
            let cab = es(it, NS_TEXT, "list-header");
            for x in it.children().filter(|x| x.is_element()) {
                if es(x, NS_TEXT, "list") {
                    let ln = at(x, NS_TEXT, "style-name").or(nombre);
                    self.parrafos_lista(
                        x,
                        base_par,
                        base_car,
                        ln,
                        nivel.saturating_add(1).min(8),
                        o,
                        prof + 1,
                    );
                } else {
                    let lst = if cab {
                        None
                    } else {
                        nombre.map(|n| (n, nivel))
                    };
                    self.parrafos_uno(x, base_par, base_car, lst, o, prof + 1);
                }
            }
        }
    }

    fn en_linea(
        &self,
        n: Node,
        car: &EstiloCar,
        o: &mut Vec<Linea>,
        blanco: &mut bool,
        prof: usize,
    ) {
        if prof > 32 {
            return;
        }
        for c in n.children() {
            if c.is_text() {
                let mut s = String::new();
                for ch in c.text().unwrap_or("").chars() {
                    if ch.is_whitespace() {
                        if !*blanco {
                            s.push(' ');
                        }
                        *blanco = true;
                    } else {
                        s.push(ch);
                        *blanco = false;
                    }
                }
                empujar(o, s, car);
                continue;
            }
            if !c.is_element() {
                continue;
            }
            match c.tag_name().name() {
                "span" => {
                    let mut p = EstiloPar::default();
                    let mut e = car.clone();
                    self.est
                        .aplicar("text", at(c, NS_TEXT, "style-name"), &mut p, &mut e);
                    self.en_linea(c, &e, o, blanco, prof + 1);
                }
                "s" => {
                    let k = at(c, NS_TEXT, "c")
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(1)
                        .min(500);
                    empujar(o, " ".repeat(k), car);
                }
                "tab" => o.push(Linea::Tab(car.clone())),
                "line-break" => {
                    o.push(Linea::Salto);
                    *blanco = true;
                }
                "a" => {
                    let mut sub = Vec::new();
                    self.en_linea(c, car, &mut sub, blanco, prof + 1);
                    match at(c, NS_XLINK, "href") {
                        Some(h) if !h.is_empty() => o.push(Linea::Enlace(h.to_string(), sub)),
                        _ => o.extend(sub),
                    }
                }
                "page-number" => o.push(Linea::NumPagina(car.clone())),
                "annotation" | "bookmark" | "bookmark-start" | "bookmark-end" => {}
                _ => self.en_linea(c, car, o, blanco, prof + 1),
            }
        }
    }

    fn texto(&self, n: Node, f: &mut Forma) {
        let (fam, est) = Self::estilo_de(n);
        let mut par = EstiloPar::default();
        let mut car = EstiloCar {
            tam: Some(18.0),
            color: Some([0, 0, 0]),
            ..Default::default()
        };
        // Lo de por defecto de las formas.
        if let Some(d) = self.est.defecto.get("graphic")
            && let Some(p) = hijo(*d, NS_STYLE, "text-properties")
        {
            self.est.texto(p, &mut car);
        }
        self.est.aplicar(fam, est, &mut par, &mut car);
        // El estilo de texto del marco (draw:text-style-name) es de párrafo.
        if let Some(ts) = at(n, NS_DRAW, "text-style-name") {
            self.est.aplicar("paragraph", Some(ts), &mut par, &mut car);
        }
        let contenedor = hijo(n, NS_DRAW, "text-box").unwrap_or(n);
        // Lista por defecto: la incrustada en el estilo de presentación (mismo nombre).
        let mut o = Vec::new();
        self.parrafos(contenedor, &par, &car, None, &mut o, 0);
        // Las listas sin estilo propio usan la del estilo de presentación.
        if est.is_some() && fam == "presentation" {
            let _ = 0;
        }
        f.parrafos = o;
    }

    fn formas(&mut self, n: Node, o: &mut Vec<Forma>, maestra: bool, prof: usize) {
        if prof > 16 {
            return;
        }
        for c in n.children().filter(|c| c.is_element()) {
            if self.formas >= MAX_FORMAS {
                return;
            }
            if maestra
                && (at(c, NS_PRES, "class").is_some()
                    || at(c, NS_PRES, "placeholder") == Some("true"))
            {
                continue;
            }
            if c.tag_name().namespace() != Some(NS_DRAW) {
                continue;
            }
            let nombre = c.tag_name().name();
            let mut f = Forma {
                ajustar: true,
                ..Default::default()
            };
            match nombre {
                "g" => {
                    self.formas(c, o, maestra, prof + 1);
                    continue;
                }
                "frame" => {
                    Self::posicion(c, &mut f);
                    if let Some(t) = hijo(c, NS_TABLE, "table") {
                        self.tabla(t, &f, o);
                        continue;
                    }
                    let imgs: Vec<Node> =
                        c.children().filter(|x| es(*x, NS_DRAW, "image")).collect();
                    if hijo(c, NS_DRAW, "text-box").is_none() && !imgs.is_empty() {
                        let mut datos = None;
                        for im in &imgs {
                            if let Some(d) = at(*im, NS_XLINK, "href").and_then(|h| self.imagen(h))
                            {
                                let raster =
                                    matches!(tipo_imagen(&d).0, "png" | "jpeg" | "gif" | "bmp");
                                if datos.is_none() || raster {
                                    datos = Some(d);
                                }
                                if raster {
                                    break;
                                }
                            }
                        }
                        let Some(d) = datos else { continue };
                        f.imagen = Some(d);
                        self.caja(c, &mut f);
                        f.relleno = None;
                        self.formas += 1;
                        o.push(f);
                        continue;
                    }
                    self.caja(c, &mut f);
                    self.texto(c, &mut f);
                    // Marcos de marcador vacíos (sin texto): no se ven en la presentación.
                    if at(c, NS_PRES, "placeholder") == Some("true")
                        && f.parrafos.iter().all(|p| p.tramos.is_empty())
                    {
                        continue;
                    }
                }
                "custom-shape" | "rect" | "ellipse" | "circle" | "polygon" | "polyline"
                | "path" | "regular-polygon" | "caption" | "measure" => {
                    Self::posicion(c, &mut f);
                    f.geometria = match nombre {
                        "ellipse" | "circle" => "ellipse".into(),
                        "custom-shape" => hijo(c, NS_DRAW, "enhanced-geometry")
                            .and_then(|g| at(g, NS_DRAW, "type"))
                            .map(|t| geometria(t).to_string())
                            .unwrap_or_else(|| "rect".into()),
                        _ => "rect".into(),
                    };
                    if nombre == "rect"
                        && at(c, NS_DRAW, "corner-radius")
                            .and_then(medida)
                            .is_some_and(|r| r > 0.0)
                    {
                        f.geometria = "roundRect".into();
                    }
                    if let Some(g) = hijo(c, NS_DRAW, "enhanced-geometry") {
                        f.voltear_h = at(g, NS_DRAW, "mirror-horizontal") == Some("true");
                        f.voltear_v = at(g, NS_DRAW, "mirror-vertical") == Some("true");
                    }
                    self.caja(c, &mut f);
                    self.texto(c, &mut f);
                }
                "line" | "connector" => {
                    let g = |a: &str| at(c, NS_SVG, a).and_then(medida).unwrap_or(0.0);
                    let (x1, y1, x2, y2) = (g("x1"), g("y1"), g("x2"), g("y2"));
                    f.x = x1.min(x2);
                    f.y = y1.min(y2);
                    f.ancho = (x2 - x1).abs();
                    f.alto = (y2 - y1).abs();
                    f.voltear_h = x2 < x1;
                    f.voltear_v = y2 < y1;
                    f.geometria = "line".into();
                    self.caja(c, &mut f);
                    f.relleno = None;
                    if f.linea.is_none() {
                        f.linea = Some(([0, 0, 0], 0.75));
                    }
                    self.texto(c, &mut f);
                }
                _ => continue,
            }
            self.formas += 1;
            o.push(f);
        }
    }

    fn tabla(&mut self, t: Node, marco: &Forma, o: &mut Vec<Forma>) {
        let mut anchos: Vec<f32> = Vec::new();
        for c in t
            .descendants()
            .filter(|c| es(*c, NS_TABLE, "table-column"))
            .take(256)
        {
            let rep = at(c, NS_TABLE, "number-columns-repeated")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(1)
                .min(256);
            let w = self
                .est
                .propiedad(
                    "table-column",
                    at(c, NS_TABLE, "style-name"),
                    "table-column-properties",
                    NS_STYLE,
                    "column-width",
                )
                .and_then(medida);
            for _ in 0..rep {
                anchos.push(w.unwrap_or(0.0));
            }
        }
        let filas: Vec<Node> = t
            .descendants()
            .filter(|c| es(*c, NS_TABLE, "table-row"))
            .take(1000)
            .collect();
        if filas.is_empty() {
            return;
        }
        let ncol = filas
            .iter()
            .map(|f| f.children().filter(|c| c.is_element()).count())
            .max()
            .unwrap_or(1)
            .max(anchos.len())
            .max(1);
        anchos.resize(ncol, 0.0);
        let sin = anchos.iter().filter(|a| **a <= 0.0).count();
        if sin > 0 {
            let resto = ((marco.ancho - anchos.iter().sum::<f32>()) / sin as f32).max(10.0);
            anchos
                .iter_mut()
                .filter(|a| **a <= 0.0)
                .for_each(|a| *a = resto);
        }
        let alto_fila = (marco.alto / filas.len() as f32).max(8.0);
        let mut y = marco.y;
        for f in filas {
            let h = self
                .est
                .propiedad(
                    "table-row",
                    at(f, NS_TABLE, "style-name"),
                    "table-row-properties",
                    NS_STYLE,
                    "row-height",
                )
                .and_then(medida)
                .unwrap_or(alto_fila);
            let mut x = marco.x;
            for (k, c) in f
                .children()
                .filter(|c| {
                    es(*c, NS_TABLE, "table-cell") || es(*c, NS_TABLE, "covered-table-cell")
                })
                .enumerate()
            {
                let w = anchos.get(k).copied().unwrap_or(40.0);
                if es(c, NS_TABLE, "table-cell") && self.formas < MAX_FORMAS {
                    let span = at(c, NS_TABLE, "number-columns-spanned")
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(1)
                        .clamp(1, 256);
                    let ancho: f32 = anchos.iter().skip(k).take(span).sum();
                    let mut cel = Forma {
                        x,
                        y,
                        ancho,
                        alto: h,
                        ajustar: true,
                        margenes: [5.0, 3.0, 5.0, 3.0],
                        linea: Some(([0x80, 0x80, 0x80], 0.75)),
                        ..Default::default()
                    };
                    let est = at(c, NS_TABLE, "style-name");
                    let g = |a: &str, ns: &str| {
                        self.est
                            .propiedad("table-cell", est, "graphic-properties", ns, a)
                            .or_else(|| {
                                self.est.propiedad(
                                    "table-cell",
                                    est,
                                    "table-cell-properties",
                                    ns,
                                    a,
                                )
                            })
                    };
                    if let Some(col) = g("fill-color", NS_DRAW)
                        .or_else(|| g("background-color", NS_FO))
                        .and_then(color_hex)
                        && g("fill", NS_DRAW) != Some("none")
                    {
                        cel.relleno = Some(col);
                    }
                    let mut par = EstiloPar::default();
                    let mut car = EstiloCar {
                        tam: Some(18.0),
                        color: Some([0, 0, 0]),
                        ..Default::default()
                    };
                    self.est.aplicar("table-cell", est, &mut par, &mut car);
                    let mut ps = Vec::new();
                    self.parrafos(c, &par, &car, None, &mut ps, 0);
                    cel.parrafos = ps;
                    self.formas += 1;
                    o.push(cel);
                }
                x += w;
            }
            y += h;
        }
    }

    fn fondo(&self, nombre: Option<&str>) -> Option<Option<Rgb>> {
        let n = nombre?;
        let st = self
            .est
            .mapa
            .get(&("drawing-page".to_string(), n.to_string()))?;
        let p = hijo(st.nodo, NS_STYLE, "drawing-page-properties")?;
        match at(p, NS_DRAW, "fill") {
            Some("solid") => Some(at(p, NS_DRAW, "fill-color").and_then(color_hex)),
            Some("gradient") => Some(
                at(p, NS_DRAW, "fill-gradient-name")
                    .and_then(|g| self.est.gradientes.get(g))
                    .and_then(|g| at(*g, NS_DRAW, "start-color").and_then(color_hex)),
            ),
            Some("none") => Some(None),
            _ => None,
        }
    }
}

fn empujar(o: &mut Vec<Linea>, s: String, car: &EstiloCar) {
    if s.is_empty() {
        return;
    }
    if let Some(Linea::Texto(t, e)) = o.last_mut()
        && e == car
    {
        t.push_str(&s);
        return;
    }
    o.push(Linea::Texto(s, car.clone()));
}

pub fn odp_a_presentacion(bytes: &[u8]) -> Result<Presentacion, String> {
    let plano = bytes.trim_ascii_start().starts_with(b"<");
    let (mut zip, contenido, estilos) = if plano {
        (
            Paquete::abrir(&crate::zipw::Zip::nuevo().fin()?)?,
            String::from_utf8_lossy(bytes).into_owned(),
            String::new(),
        )
    } else {
        let mut z = Paquete::abrir(bytes)?;
        let c = z
            .texto("content.xml")
            .ok_or("al .odp le falta content.xml")?;
        let s = z.texto("styles.xml").unwrap_or_default();
        (z, c, s)
    };
    let dc = xml(&contenido)?;
    let ds = if estilos.is_empty() {
        None
    } else {
        Some(xml(&estilos)?)
    };
    let mut est = Estilos::default();
    if let Some(ds) = &ds {
        est.leer(ds);
    }
    est.leer(&dc);
    let pres = dc
        .descendants()
        .find(|n| es(*n, NS_OFFICE, "presentation") || es(*n, NS_OFFICE, "drawing"))
        .ok_or("el .odp no tiene diapositivas")?;
    let paginas: Vec<Node> = pres
        .children()
        .filter(|n| es(*n, NS_DRAW, "page"))
        .collect();
    // Tamaño: la disposición de la maestra de la primera página.
    let maestra_de = |p: Node| {
        at(p, NS_DRAW, "master-page-name")
            .and_then(|m| {
                est.maestras
                    .iter()
                    .find(|x| at(**x, NS_STYLE, "name") == Some(m))
                    .copied()
            })
            .or(est.maestras.first().copied())
    };
    let (mut ancho, mut alto) = (720.0, 540.0);
    if let Some(m) = paginas.first().and_then(|p| maestra_de(*p))
        && let Some(pl) = at(m, NS_STYLE, "page-layout-name").and_then(|n| est.disposiciones.get(n))
        && let Some(pp) = hijo(*pl, NS_STYLE, "page-layout-properties")
    {
        ancho = at(pp, NS_FO, "page-width")
            .and_then(medida)
            .unwrap_or(ancho);
        alto = at(pp, NS_FO, "page-height")
            .and_then(medida)
            .unwrap_or(alto);
    }
    let mut l = Lector {
        est: &est,
        zip: &mut zip,
        imagenes: HashMap::new(),
        formas: 0,
    };
    let mut diapositivas = Vec::new();
    for p in paginas.into_iter().take(5000) {
        let mut d = Diapositiva::default();
        let m = maestra_de(p);
        let fondo_pag = l.fondo(at(p, NS_DRAW, "style-name"));
        let fondo_m = m.and_then(|m| l.fondo(at(m, NS_DRAW, "style-name")));
        d.fondo = fondo_pag.or(fondo_m).flatten();
        let ver_fondo = at(p, NS_DRAW, "style-name")
            .and_then(|s| est.mapa.get(&("drawing-page".to_string(), s.to_string())))
            .and_then(|s| hijo(s.nodo, NS_STYLE, "drawing-page-properties"))
            .and_then(|pp| at(pp, NS_PRES, "background-objects-visible"))
            != Some("false");
        if ver_fondo && let Some(m) = m {
            l.formas(m, &mut d.formas, true, 0);
        }
        l.formas(p, &mut d.formas, false, 0);
        diapositivas.push(d);
    }
    Ok(Presentacion {
        ancho,
        alto,
        diapositivas,
        titulo: None,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn transformaciones() {
        let (g, x, y) = transformacion("rotate (1.5707963) translate (2cm 1cm)").unwrap();
        assert!((g + 90.0).abs() < 0.01);
        assert!((x - 56.69).abs() < 0.1 && (y - 28.35).abs() < 0.1);
    }

    #[test]
    fn basura() {
        assert!(odp_a_presentacion(b"PK\x03\x04basura").is_err());
        assert!(odp_a_presentacion(b"<x").is_err());
    }
}
