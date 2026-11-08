//! Lo común de OpenDocument: medidas, colores, estilos con herencia y sus propiedades de texto y
//! párrafo, para el texto (ODT), la hoja (ODS) y la presentación (ODP).

use std::collections::HashMap;

use roxmltree::{Document, Node};

use crate::modelo::*;

pub const NS_STYLE: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";
pub const NS_FO: &str = "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0";
pub const NS_TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
pub const NS_TABLE: &str = "urn:oasis:names:tc:opendocument:xmlns:table:1.0";
pub const NS_DRAW: &str = "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0";
pub const NS_SVG: &str = "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0";
pub const NS_XLINK: &str = "http://www.w3.org/1999/xlink";
pub const NS_OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
pub const NS_PRES: &str = "urn:oasis:names:tc:opendocument:xmlns:presentation:1.0";
pub const NS_NUMBER: &str = "urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0";

/// Opciones de roxmltree para documentos grandes (y con DTD inofensiva).
pub fn xml(s: &str) -> Result<Document<'_>, String> {
    let op = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: 50_000_000,
        ..Default::default()
    };
    Document::parse_with_options(s, op).map_err(|e| format!("XML dañado: {e}"))
}

pub fn at<'a>(n: Node<'a, '_>, ns: &str, nombre: &str) -> Option<&'a str> {
    n.attribute((ns, nombre))
}

pub fn es(n: Node, ns: &str, nombre: &str) -> bool {
    n.is_element() && n.tag_name().name() == nombre && n.tag_name().namespace() == Some(ns)
}

pub fn hijo<'a, 'i>(n: Node<'a, 'i>, ns: &str, nombre: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| es(*c, ns, nombre))
}

/// Una medida ODF (`2.5cm`, `1in`, `12pt`, `10mm`, `3pc`, `20px`) en puntos.
pub fn medida(v: &str) -> Option<f32> {
    let v = v.trim();
    let corte = v
        .find(|c: char| c.is_ascii_alphabetic() || c == '%')
        .unwrap_or(v.len());
    let n: f32 = v[..corte]
        .trim()
        .parse()
        .ok()
        .filter(|x: &f32| x.is_finite())?;
    let u = &v[corte..];
    let pt = match u {
        "in" | "inch" => n * 72.0,
        "cm" => n * 72.0 / 2.54,
        "mm" => n * 72.0 / 25.4,
        "pt" | "" => n,
        "pc" => n * 12.0,
        "px" => n * 0.75,
        "twip" => n / 20.0,
        _ => return None,
    };
    Some(pt.clamp(-20000.0, 20000.0))
}

pub fn porcentaje(v: &str) -> Option<f32> {
    v.trim()
        .strip_suffix('%')?
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|x| x.is_finite())
}

pub fn color(v: &str) -> Option<Rgb> {
    if v.trim() == "transparent" {
        None
    } else {
        color_hex(v)
    }
}

/// Un borde ODF (`0.5pt solid #000000`, `none`).
pub fn borde(v: &str) -> Option<Borde> {
    let v = v.trim();
    if v.is_empty() || v == "none" || v == "hidden" {
        return Some(Borde {
            grosor: 0.0,
            color: [0, 0, 0],
            tipo: TipoLinea::Simple,
        });
    }
    let mut b = Borde::fino();
    for p in v.split_whitespace() {
        if let Some(c) = color_hex(p).filter(|_| p.starts_with('#')) {
            b.color = c;
        } else if let Some(m) = medida(p).filter(|_| {
            p.chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit() || c == '.')
        }) {
            b.grosor = m.clamp(0.1, 12.0);
        } else {
            match p {
                "double" => b.tipo = TipoLinea::Doble,
                "dashed" | "dash" | "long-dash" => b.tipo = TipoLinea::Discontinua,
                "dotted" | "dot" => b.tipo = TipoLinea::Punteada,
                "none" | "hidden" => b.grosor = 0.0,
                _ => {}
            }
        }
    }
    Some(b)
}

/// Un estilo leído: familia, padre y sus nodos de propiedades.
#[derive(Clone)]
pub struct Estilo<'a, 'i> {
    pub padre: Option<String>,
    pub nodo: Node<'a, 'i>,
}

/// Los estilos de un documento ODF por (familia, nombre), más los de por defecto por familia.
#[derive(Default)]
pub struct Estilos<'a, 'i> {
    pub mapa: HashMap<(String, String), Estilo<'a, 'i>>,
    pub defecto: HashMap<String, Node<'a, 'i>>,
    /// Nombre de fuente (`style:font-face`) → familia.
    pub fuentes: HashMap<String, String>,
    /// Estilos de lista por nombre.
    pub listas: HashMap<String, Node<'a, 'i>>,
    /// Estilos de número (formatos de ODS) por nombre.
    pub numeros: HashMap<String, Node<'a, 'i>>,
    pub disposiciones: HashMap<String, Node<'a, 'i>>,
    pub maestras: Vec<Node<'a, 'i>>,
    pub esquema: Option<Node<'a, 'i>>,
    /// Degradados (`draw:gradient`) por nombre.
    pub gradientes: HashMap<String, Node<'a, 'i>>,
}

impl<'a, 'i> Estilos<'a, 'i> {
    /// Añade los estilos de un documento (los que se añaden después mandan).
    pub fn leer(&mut self, d: &'a Document<'i>) {
        for n in d.descendants().filter(|n| n.is_element()) {
            let ns = n.tag_name().namespace();
            let nombre = n.tag_name().name();
            match (ns, nombre) {
                (Some(NS_STYLE), "style") => {
                    let fam = at(n, NS_STYLE, "family").unwrap_or("").to_string();
                    let nom = at(n, NS_STYLE, "name").unwrap_or("").to_string();
                    self.mapa.insert(
                        (fam, nom),
                        Estilo {
                            padre: at(n, NS_STYLE, "parent-style-name").map(String::from),
                            nodo: n,
                        },
                    );
                }
                (Some(NS_STYLE), "default-style") => {
                    self.defecto
                        .insert(at(n, NS_STYLE, "family").unwrap_or("").to_string(), n);
                }
                (Some(NS_STYLE), "font-face") => {
                    if let Some(nom) = at(n, NS_STYLE, "name") {
                        let fam = at(n, NS_SVG, "font-family")
                            .unwrap_or(nom)
                            .trim()
                            .trim_matches(['\'', '"'])
                            .to_string();
                        self.fuentes.insert(
                            nom.to_string(),
                            if fam.is_empty() { nom.to_string() } else { fam },
                        );
                    }
                }
                (Some(NS_TEXT), "list-style") => {
                    if let Some(nom) = at(n, NS_STYLE, "name") {
                        self.listas.insert(nom.to_string(), n);
                    }
                }
                (Some(NS_TEXT), "outline-style") => self.esquema = Some(n),
                (Some(NS_NUMBER), _) if nombre.ends_with("-style") => {
                    if let Some(nom) = at(n, NS_STYLE, "name") {
                        self.numeros.insert(nom.to_string(), n);
                    }
                }
                (Some(NS_STYLE), "page-layout") => {
                    if let Some(nom) = at(n, NS_STYLE, "name") {
                        self.disposiciones.insert(nom.to_string(), n);
                    }
                }
                (Some(NS_STYLE), "master-page") => self.maestras.push(n),
                (Some(NS_DRAW), "gradient") => {
                    if let Some(nom) = at(n, NS_DRAW, "name") {
                        self.gradientes.insert(nom.to_string(), n);
                    }
                }
                _ => {}
            }
        }
    }

    /// La cadena de herencia de un estilo, de la raíz a la hoja (con el de por defecto primero).
    pub fn cadena(&self, familia: &str, nombre: Option<&str>) -> Vec<Node<'a, 'i>> {
        let mut v = Vec::new();
        let mut actual = nombre.map(String::from);
        let mut vistos = 0;
        while let Some(n) = actual {
            vistos += 1;
            if vistos > 32 {
                break;
            }
            match self.mapa.get(&(familia.to_string(), n)) {
                Some(e) => {
                    v.push(e.nodo);
                    actual = e.padre.clone();
                }
                None => break,
            }
        }
        if let Some(d) = self.defecto.get(familia) {
            v.push(*d);
        }
        v.reverse();
        v
    }

    pub fn propiedad(
        &self,
        familia: &str,
        nombre: Option<&str>,
        props: &str,
        ns: &str,
        attr: &str,
    ) -> Option<&'a str> {
        let mut r = None;
        for n in self.cadena(familia, nombre) {
            if let Some(p) = hijo(n, NS_STYLE, props)
                && let Some(v) = at(p, ns, attr)
            {
                r = Some(v);
            }
        }
        r
    }

    pub fn fuente(&self, nombre: &str) -> String {
        self.fuentes
            .get(nombre)
            .cloned()
            .unwrap_or_else(|| nombre.to_string())
    }

    /// Aplica las propiedades de texto de un nodo `style:text-properties` sobre `e`.
    pub fn texto(&self, p: Node, e: &mut EstiloCar) {
        if let Some(f) = at(p, NS_STYLE, "font-name") {
            e.fuente = Some(self.fuente(f));
        } else if let Some(f) = at(p, NS_FO, "font-family") {
            e.fuente = Some(f.trim().trim_matches(['\'', '"']).to_string());
        }
        if let Some(t) = at(p, NS_FO, "font-size") {
            if let Some(pc) = porcentaje(t) {
                e.tam = Some((e.tam.unwrap_or(12.0) * pc / 100.0).clamp(1.0, 1600.0));
            } else if let Some(m) = medida(t) {
                e.tam = Some(m.clamp(1.0, 1600.0));
            }
        }
        if let Some(w) = at(p, NS_FO, "font-weight") {
            e.negrita = Some(w == "bold" || w.parse::<u32>().map(|x| x >= 600).unwrap_or(false));
        }
        if let Some(s) = at(p, NS_FO, "font-style") {
            e.cursiva = Some(s == "italic" || s == "oblique");
        }
        if let Some(u) = at(p, NS_STYLE, "text-underline-style") {
            e.subrayado = Some(u != "none");
        }
        if let Some(u) = at(p, NS_STYLE, "text-line-through-style") {
            e.tachado = Some(u != "none");
        }
        if let Some(c) = at(p, NS_FO, "color") {
            e.color = color_hex(c);
        }
        if let Some(c) = at(p, NS_FO, "background-color") {
            e.fondo = color(c);
        }
        if let Some(v) = at(p, NS_STYLE, "text-position") {
            let primero = v.split_whitespace().next().unwrap_or("");
            e.vertical = if primero == "super" || porcentaje(primero).is_some_and(|x| x > 0.0) {
                1
            } else if primero == "sub" || porcentaje(primero).is_some_and(|x| x < 0.0) {
                -1
            } else {
                0
            };
        }
        if let Some(v) = at(p, NS_FO, "font-variant") {
            e.versalitas = v == "small-caps";
        }
        if let Some(v) = at(p, NS_FO, "text-transform") {
            e.mayusculas = v == "uppercase";
        }
        if let Some(v) = at(p, NS_TEXT, "display") {
            e.oculto = v == "none";
        }
        if let Some(v) = at(p, NS_FO, "letter-spacing") {
            e.espaciado = if v == "normal" { None } else { medida(v) };
        }
    }

    /// Aplica las propiedades de párrafo de un nodo `style:paragraph-properties` sobre `e`.
    pub fn parrafo(&self, p: Node, e: &mut EstiloPar, tam_letra: f32) {
        if let Some(a) = at(p, NS_FO, "text-align") {
            e.alineacion = Some(match a {
                "center" => Alineacion::Centro,
                "end" | "right" => Alineacion::Derecha,
                "justify" => Alineacion::Justificada,
                _ => Alineacion::Izquierda,
            });
        }
        let pct = |v: &str, base: Option<f32>| {
            porcentaje(v)
                .map(|x| base.unwrap_or(0.0) * x / 100.0)
                .or_else(|| medida(v))
        };
        if let Some(v) = at(p, NS_FO, "margin-left") {
            e.sangria_izq = pct(v, e.sangria_izq);
        }
        if let Some(v) = at(p, NS_FO, "margin-right") {
            e.sangria_der = pct(v, e.sangria_der);
        }
        if let Some(v) = at(p, NS_FO, "text-indent") {
            e.primera = pct(v, e.primera);
        }
        if let Some(v) = at(p, NS_FO, "margin-top") {
            e.antes = pct(v, e.antes);
        }
        if let Some(v) = at(p, NS_FO, "margin-bottom") {
            e.despues = pct(v, e.despues);
        }
        if let Some(v) = at(p, NS_FO, "line-height") {
            e.interlineado = if let Some(x) = porcentaje(v) {
                Some(Interlineado::Multiple((x / 100.0).clamp(0.25, 10.0)))
            } else if v == "normal" {
                Some(Interlineado::Multiple(1.0))
            } else {
                medida(v).map(|m| Interlineado::Exacto(m.max(1.0)))
            };
        }
        if let Some(v) = at(p, NS_STYLE, "line-height-at-least").and_then(medida) {
            e.interlineado = Some(Interlineado::Minimo(v));
        }
        if let Some(v) = at(p, NS_STYLE, "line-spacing").and_then(medida) {
            // Interlineado «proporcional + espacio»: aproximado como mínimo.
            e.interlineado = Some(Interlineado::Minimo(tam_letra * 1.17 + v));
        }
        if let Some(v) = at(p, NS_FO, "background-color") {
            e.fondo = color(v);
        }
        if let Some(b) = at(p, NS_FO, "border").and_then(borde) {
            e.bordes = [Some(b); 4];
        }
        for (i, lado) in ["border-top", "border-left", "border-bottom", "border-right"]
            .iter()
            .enumerate()
        {
            if let Some(b) = at(p, NS_FO, lado).and_then(borde) {
                e.bordes[i] = Some(b);
            }
        }
        if let Some(v) = at(p, NS_FO, "break-before") {
            e.salto_antes = v == "page";
        }
        if let Some(v) = at(p, NS_FO, "keep-with-next") {
            e.con_siguiente = v == "always";
        }
        if let Some(v) = at(p, NS_STYLE, "contextual-spacing") {
            e.contextual = v == "true";
        }
        if let Some(v) = at(p, NS_FO, "keep-together") {
            e.juntas = v == "always";
        }
        if let Some(t) = hijo(p, NS_STYLE, "tab-stops") {
            e.tabs = t
                .children()
                .filter(|c| es(*c, NS_STYLE, "tab-stop"))
                .filter_map(|c| {
                    let pos = medida(at(c, NS_STYLE, "position")?)?;
                    let tipo = match at(c, NS_STYLE, "type").unwrap_or("left") {
                        "center" => TipoTab::Centro,
                        "right" => TipoTab::Derecha,
                        "char" => TipoTab::Decimal,
                        _ => TipoTab::Izquierda,
                    };
                    Some((pos, tipo))
                })
                .take(64)
                .collect();
        }
    }

    /// El formato de texto resuelto de un estilo (con toda su herencia) sobre `base`.
    pub fn car(&self, familia: &str, nombre: Option<&str>, base: &EstiloCar) -> EstiloCar {
        let mut e = base.clone();
        for n in self.cadena(familia, nombre) {
            if let Some(p) = hijo(n, NS_STYLE, "text-properties") {
                self.texto(p, &mut e);
            }
        }
        e
    }

    /// El formato de párrafo y de texto resuelto de un estilo de párrafo.
    pub fn par(&self, familia: &str, nombre: Option<&str>) -> (EstiloPar, EstiloCar) {
        let mut e = EstiloPar::default();
        let mut c = EstiloCar::default();
        for n in self.cadena(familia, nombre) {
            if let Some(p) = hijo(n, NS_STYLE, "text-properties") {
                self.texto(p, &mut c);
            }
            if let Some(p) = hijo(n, NS_STYLE, "paragraph-properties") {
                self.parrafo(p, &mut e, c.tam.unwrap_or(12.0));
            }
        }
        (e, c)
    }
}

/// Un `text:list-style` a una lista de Word.
pub fn lista_de(n: Node, est: &Estilos) -> Lista {
    let mut l = Lista {
        niveles: (0..9).map(NivelLista::vineta).collect(),
    };
    for c in n.children().filter(|c| c.is_element()) {
        let Some(nivel) = at(c, NS_TEXT, "level")
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|n| (1..=10).contains(n))
        else {
            continue;
        };
        if nivel > 9 {
            continue;
        }
        let mut nv = NivelLista::vineta(nivel as u8 - 1);
        let mut car = EstiloCar::default();
        if let Some(tp) = hijo(c, NS_STYLE, "text-properties") {
            est.texto(tp, &mut car);
        }
        match c.tag_name().name() {
            "list-level-style-bullet" => {
                let b = at(c, NS_TEXT, "bullet-char").unwrap_or("•");
                nv.texto = b
                    .chars()
                    .next()
                    .map(String::from)
                    .unwrap_or_else(|| "•".into());
                nv.fuente = car.fuente.clone().or_else(|| {
                    if nv.texto == "•" {
                        Some("Symbol".into())
                    } else {
                        None
                    }
                });
                if nv.fuente.as_deref() == Some("Symbol") && nv.texto == "•" {
                    nv.texto = "\u{F0B7}".into();
                }
                if nv.fuente.as_deref() == Some("OpenSymbol") {
                    nv.fuente = None;
                }
            }
            "list-level-style-number" => {
                let fmt = at(c, NS_STYLE, "num-format").unwrap_or("1");
                nv.formato = match fmt {
                    "1" => "decimal",
                    "a" => "lowerLetter",
                    "A" => "upperLetter",
                    "i" => "lowerRoman",
                    "I" => "upperRoman",
                    "" => "none",
                    _ => "decimal",
                }
                .into();
                let pre = at(c, NS_STYLE, "num-prefix").unwrap_or("");
                let suf = at(c, NS_STYLE, "num-suffix").unwrap_or("");
                let mostrar = at(c, NS_TEXT, "display-levels")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, nivel);
                let mut t = String::from(pre);
                for k in (nivel + 1 - mostrar)..=nivel {
                    if k > nivel + 1 - mostrar {
                        t.push('.');
                    }
                    t.push_str(&format!("%{k}"));
                }
                t.push_str(suf);
                nv.texto = if fmt.is_empty() { String::new() } else { t };
                nv.inicio = at(c, NS_TEXT, "start-value")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1);
                nv.fuente = car.fuente.clone();
            }
            "list-level-style-image" => {}
            _ => continue,
        }
        car.fuente = None;
        nv.car = car;
        if let Some(lp) = hijo(c, NS_STYLE, "list-level-properties") {
            if let Some(al) = hijo(lp, NS_STYLE, "list-level-label-alignment") {
                let ml = at(al, NS_FO, "margin-left").and_then(medida).unwrap_or(0.0);
                let ti = at(al, NS_FO, "text-indent").and_then(medida).unwrap_or(0.0);
                nv.sangria = ml;
                nv.colgante = -ti;
            } else {
                let sb = at(lp, NS_TEXT, "space-before")
                    .and_then(medida)
                    .unwrap_or(0.0);
                let mw = at(lp, NS_TEXT, "min-label-width")
                    .and_then(medida)
                    .unwrap_or(0.0);
                nv.sangria = sb + mw;
                nv.colgante = mw;
            }
        }
        l.niveles[nivel - 1] = nv;
    }
    l
}
