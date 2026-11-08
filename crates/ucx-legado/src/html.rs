//! **HTML y Markdown a Word**: un analizador de HTML tolerante (etiquetas sin cerrar, entidades,
//! juegos de caracteres) a un árbol pequeño, y el árbol al documento de flujo: títulos,
//! párrafos, listas anidadas, tablas con combinaciones, imágenes `data:`, código, citas y el CSS
//! en línea más común. Con límites de tamaño y profundidad: una entrada hostil no tumba nada.

use base64::Engine as _;

use crate::modelo::*;

/// Lo más grande que se lee (bytes de HTML).
const MAX_HTML: usize = 64 << 20;
/// Lo más hondo que se anida el árbol.
const MAX_PROF: usize = 200;
/// Cuántos nodos como mucho.
const MAX_NODOS: usize = 2_000_000;

#[derive(Debug, Clone)]
pub(crate) enum Nodo {
    Elem {
        tag: String,
        attrs: Vec<(String, String)>,
        hijos: Vec<Nodo>,
    },
    Texto(String),
}

impl Nodo {
    fn attr(&self, n: &str) -> Option<&str> {
        match self {
            Nodo::Elem { attrs, .. } => attrs.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str()),
            _ => None,
        }
    }
    fn texto_plano(&self, o: &mut String) {
        match self {
            Nodo::Texto(t) => o.push_str(t),
            Nodo::Elem { hijos, .. } => hijos.iter().for_each(|h| h.texto_plano(o)),
        }
    }
}

const VACIOS: &[&str] = &[
    "br", "img", "hr", "meta", "link", "input", "col", "area", "base", "wbr", "source", "embed",
    "param", "track", "keygen",
];
const BLOQUES: &[&str] = &[
    "p",
    "div",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "li",
    "table",
    "tr",
    "td",
    "th",
    "thead",
    "tbody",
    "tfoot",
    "blockquote",
    "pre",
    "hr",
    "section",
    "article",
    "header",
    "footer",
    "main",
    "nav",
    "aside",
    "figure",
    "figcaption",
    "center",
    "address",
    "dl",
    "dt",
    "dd",
    "form",
    "fieldset",
    "caption",
    "body",
    "html",
    "details",
    "summary",
];

/// Una entidad con nombre.
fn entidad(n: &str) -> Option<char> {
    Some(match n {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "hellip" => '…',
        "mdash" => '—',
        "ndash" => '–',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "laquo" => '«',
        "raquo" => '»',
        "bull" => '•',
        "middot" => '·',
        "euro" => '€',
        "pound" => '£',
        "yen" => '¥',
        "cent" => '¢',
        "deg" => '°',
        "plusmn" => '±',
        "times" => '×',
        "divide" => '÷',
        "sect" => '§',
        "para" => '¶',
        "iexcl" => '¡',
        "iquest" => '¿',
        "ordf" => 'ª',
        "ordm" => 'º',
        "micro" => 'µ',
        "frac12" => '½',
        "frac14" => '¼',
        "frac34" => '¾',
        "sup2" => '²',
        "sup3" => '³',
        "shy" => '\u{ad}',
        "larr" => '←',
        "rarr" => '→',
        "uarr" => '↑',
        "darr" => '↓',
        "le" => '≤',
        "ge" => '≥',
        "ne" => '≠',
        "infin" => '∞',
        "szlig" => 'ß',
        "check" => '✓',
        "ensp" => '\u{2002}',
        "emsp" => '\u{2003}',
        "thinsp" => '\u{2009}',
        "zwj" => '\u{200d}',
        "zwnj" => '\u{200c}',
        _ => {
            // Letras latinas acentuadas: Aacute, ntilde, uuml...
            let mut it = n.chars();
            let letra = it.next()?;
            let resto: String = it.collect();
            let tabla: &[(&str, &str, &str)] = &[
                ("acute", "aeiouyAEIOUY", "áéíóúýÁÉÍÓÚÝ"),
                ("grave", "aeiouAEIOU", "àèìòùÀÈÌÒÙ"),
                ("circ", "aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
                ("uml", "aeiouyAEIOU", "äëïöüÿÄËÏÖÜ"),
                ("tilde", "anoANO", "ãñõÃÑÕ"),
                ("cedil", "cC", "çÇ"),
                ("ring", "aA", "åÅ"),
                ("slash", "oO", "øØ"),
                ("lig", "", ""),
            ];
            for (suf, de, a) in tabla {
                if resto == *suf {
                    let i = de.chars().position(|c| c == letra)?;
                    return a.chars().nth(i);
                }
            }
            match n {
                "aelig" => 'æ',
                "AElig" => 'Æ',
                "oelig" => 'œ',
                "OElig" => 'Œ',
                _ => return None,
            }
        }
    })
}

/// Decodifica las entidades de un texto.
pub(crate) fn entidades(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut o = String::with_capacity(s.len());
    let mut resto = s;
    while let Some(i) = resto.find('&') {
        o.push_str(&resto[..i]);
        resto = &resto[i..];
        let fin = resto
            .char_indices()
            .take(34)
            .find(|(_, c)| *c == ';' || c.is_whitespace())
            .map(|(j, _)| j);
        let mut hecho = false;
        if let Some(f) = fin.filter(|&f| resto.as_bytes().get(f) == Some(&b';')) {
            let nombre = &resto[1..f];
            let c = if let Some(num) = nombre.strip_prefix('#') {
                let v = if let Some(h) = num.strip_prefix(['x', 'X']) {
                    u32::from_str_radix(h, 16).ok()
                } else {
                    num.parse::<u32>().ok()
                };
                v.map(|v| match v {
                    0 | 0xD800..=0xDFFF => '\u{fffd}',
                    // Windows-1252 en referencias numéricas (&#150; etc.).
                    0x80..=0x9F => encoding_rs::WINDOWS_1252
                        .decode_without_bom_handling(&[v as u8])
                        .0
                        .chars()
                        .next()
                        .unwrap_or('\u{fffd}'),
                    v => char::from_u32(v).unwrap_or('\u{fffd}'),
                })
            } else {
                entidad(nombre)
            };
            if let Some(c) = c {
                o.push(c);
                resto = &resto[f + 1..];
                hecho = true;
            }
        }
        if !hecho {
            o.push('&');
            resto = &resto[1..];
        }
    }
    o.push_str(resto);
    o
}

/// Los bytes de un HTML a texto: UTF-8, o lo que diga `<meta charset>`, o Windows-1252.
pub(crate) fn decodificar(b: &[u8]) -> String {
    let b = &b[..b.len().min(MAX_HTML)];
    if let Some((enc, n)) = encoding_rs::Encoding::for_bom(b) {
        return enc.decode_without_bom_handling(&b[n..]).0.into_owned();
    }
    if let Ok(s) = std::str::from_utf8(b) {
        return s.to_string();
    }
    let cabeza = String::from_utf8_lossy(&b[..b.len().min(4096)]).to_ascii_lowercase();
    let enc = cabeza
        .find("charset=")
        .and_then(|i| {
            let r = cabeza[i + 8..].trim_start_matches(['"', '\'']);
            let f = r
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                .unwrap_or(r.len());
            encoding_rs::Encoding::for_label(&r.as_bytes()[..f])
        })
        .unwrap_or(encoding_rs::WINDOWS_1252);
    enc.decode_without_bom_handling(b).0.into_owned()
}

/// Analiza HTML a una lista de nodos (la raíz).
pub(crate) fn analizar(s: &str) -> Vec<Nodo> {
    // Pila de elementos abiertos: (tag, attrs, hijos).
    let mut pila: Vec<(String, Vec<(String, String)>, Vec<Nodo>)> =
        vec![(String::new(), Vec::new(), Vec::new())];
    let mut nodos = 0usize;
    let b = s.as_bytes();
    let mut i = 0usize;
    let mut texto_ini = 0usize;
    fn cerrar_hasta(pila: &mut Vec<(String, Vec<(String, String)>, Vec<Nodo>)>, idx: usize) {
        while pila.len() > idx.max(1) {
            let (tag, attrs, hijos) = pila.pop().unwrap();
            if let Some(p) = pila.last_mut() {
                p.2.push(Nodo::Elem { tag, attrs, hijos });
            }
        }
    }
    fn buscar(
        pila: &[(String, Vec<(String, String)>, Vec<Nodo>)],
        tags: &[&str],
        frontera: &[&str],
    ) -> Option<usize> {
        for (k, e) in pila.iter().enumerate().rev() {
            if tags.contains(&e.0.as_str()) {
                return Some(k);
            }
            if frontera.contains(&e.0.as_str()) {
                return None;
            }
        }
        None
    }
    let empujar_texto =
        |pila: &mut Vec<(String, Vec<(String, String)>, Vec<Nodo>)>, t: &str, nodos: &mut usize| {
            if t.is_empty() || *nodos > MAX_NODOS {
                return;
            }
            *nodos += 1;
            let t = entidades(t);
            if let Some(p) = pila.last_mut() {
                if let Some(Nodo::Texto(x)) = p.2.last_mut() {
                    x.push_str(&t);
                } else {
                    p.2.push(Nodo::Texto(t));
                }
            }
        };
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        // ¿Empieza una etiqueta?
        let sig = b.get(i + 1).copied().unwrap_or(0);
        if !(sig.is_ascii_alphabetic() || sig == b'/' || sig == b'!' || sig == b'?') {
            i += 1;
            continue;
        }
        empujar_texto(&mut pila, &s[texto_ini..i], &mut nodos);
        if s[i..].starts_with("<!--") {
            i = s[i + 4..]
                .find("-->")
                .map(|f| i + 4 + f + 3)
                .unwrap_or(b.len());
            texto_ini = i;
            continue;
        }
        if sig == b'!' || sig == b'?' {
            // <![CDATA[ ... ]]>
            if s[i..].starts_with("<![CDATA[") {
                let f = s[i + 9..].find("]]>").map(|f| i + 9 + f).unwrap_or(b.len());
                let t = s[i + 9..f].to_string();
                if let Some(p) = pila.last_mut() {
                    p.2.push(Nodo::Texto(t));
                }
                i = (f + 3).min(b.len());
            } else {
                i = s[i..].find('>').map(|f| i + f + 1).unwrap_or(b.len());
            }
            texto_ini = i;
            continue;
        }
        let cierre = sig == b'/';
        let mut j = i + 1 + cierre as usize;
        let ini_nombre = j;
        while j < b.len()
            && (b[j].is_ascii_alphanumeric() || b[j] == b'-' || b[j] == b':' || b[j] == b'_')
        {
            j += 1;
        }
        let tag = s[ini_nombre..j].to_ascii_lowercase();
        // Atributos.
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut auto_cierre = false;
        loop {
            while j < b.len() && (b[j].is_ascii_whitespace() || b[j] == b'/') {
                if b[j] == b'/' {
                    auto_cierre = true;
                }
                j += 1;
            }
            if j >= b.len() || b[j] == b'>' {
                break;
            }
            auto_cierre = false;
            let k0 = j;
            while j < b.len()
                && !b[j].is_ascii_whitespace()
                && b[j] != b'='
                && b[j] != b'>'
                && !(b[j] == b'/' && b.get(j + 1) == Some(&b'>'))
            {
                j += 1;
            }
            let clave = s[k0..j].to_ascii_lowercase();
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            let mut valor = String::new();
            if j < b.len() && b[j] == b'=' {
                j += 1;
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < b.len() && (b[j] == b'"' || b[j] == b'\'') {
                    let q = b[j];
                    let v0 = j + 1;
                    j = s[v0..]
                        .bytes()
                        .position(|c| c == q)
                        .map(|p| v0 + p)
                        .unwrap_or(b.len());
                    valor = entidades(&s[v0..j]);
                    j = (j + 1).min(b.len());
                } else {
                    let v0 = j;
                    while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'>' {
                        j += 1;
                    }
                    valor = entidades(&s[v0..j]);
                }
            }
            if attrs.len() < 64 && !clave.is_empty() {
                attrs.push((clave, valor));
            }
        }
        i = (j + 1).min(b.len());
        texto_ini = i;
        if tag.is_empty() {
            continue;
        }
        if cierre {
            let frontera: &[&str] = match tag.as_str() {
                "li" => &["ul", "ol"],
                "td" | "th" | "tr" => &["table"],
                _ => &[],
            };
            if let Some(k) = buscar(&pila, &[tag.as_str()], frontera) {
                cerrar_hasta(&mut pila, k);
            } else if tag == "p" {
                // </p> sin abrir: un párrafo vacío.
                if let Some(p) = pila.last_mut() {
                    p.2.push(Nodo::Elem {
                        tag: "p".into(),
                        attrs: Vec::new(),
                        hijos: Vec::new(),
                    });
                }
            }
            continue;
        }
        // Contenido crudo: script, style, textarea, title.
        if matches!(
            tag.as_str(),
            "script" | "style" | "textarea" | "title" | "xmp" | "noscript" | "template"
        ) {
            let fin_tag = format!("</{tag}");
            let resto = &s[i..];
            let f = resto
                .to_ascii_lowercase()
                .find(&fin_tag)
                .map(|f| i + f)
                .unwrap_or(b.len());
            if matches!(tag.as_str(), "title" | "textarea" | "xmp" | "style") {
                let t = if tag == "xmp" {
                    s[i..f].to_string()
                } else {
                    entidades(&s[i..f])
                };
                if let Some(p) = pila.last_mut() {
                    p.2.push(Nodo::Elem {
                        tag: tag.clone(),
                        attrs,
                        hijos: vec![Nodo::Texto(t)],
                    });
                }
            }
            i = s[f..].find('>').map(|x| f + x + 1).unwrap_or(b.len());
            texto_ini = i;
            continue;
        }
        // Cierres implícitos.
        let implicito: Option<(&[&str], &[&str])> = match tag.as_str() {
            "p" | "div" | "ul" | "ol" | "table" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
            | "pre" | "blockquote" | "hr" | "dl" | "section" => Some((
                &["p"],
                &[
                    "div",
                    "td",
                    "th",
                    "li",
                    "blockquote",
                    "body",
                    "table",
                    "section",
                    "article",
                ],
            )),
            "li" => Some((&["li"], &["ul", "ol", "table"])),
            "dt" | "dd" => Some((&["dt", "dd"], &["dl", "table"])),
            "td" | "th" => Some((&["td", "th"], &["tr", "table"])),
            "tr" => Some((&["tr"], &["table"])),
            "thead" | "tbody" | "tfoot" => Some((&["thead", "tbody", "tfoot"], &["table"])),
            "option" => Some((&["option"], &["select"])),
            _ => None,
        };
        if let Some((t, fr)) = implicito
            && let Some(k) = buscar(&pila, t, fr)
        {
            cerrar_hasta(&mut pila, k);
        }
        nodos += 1;
        if nodos > MAX_NODOS {
            break;
        }
        if VACIOS.contains(&tag.as_str())
            || auto_cierre && !BLOQUES.contains(&tag.as_str()) && tag != "a"
        {
            if let Some(p) = pila.last_mut() {
                p.2.push(Nodo::Elem {
                    tag,
                    attrs,
                    hijos: Vec::new(),
                });
            }
        } else if pila.len() >= MAX_PROF {
            // Demasiado hondo: el contenido se queda en el padre.
        } else {
            pila.push((tag, attrs, Vec::new()));
        }
    }
    empujar_texto(&mut pila, &s[texto_ini.min(s.len())..], &mut nodos);
    cerrar_hasta(&mut pila, 1);
    pila.pop().map(|r| r.2).unwrap_or_default()
}

// ---------------------------------------------------------------- CSS en línea

pub(crate) fn color_css(v: &str) -> Option<Rgb> {
    let v = v.trim().to_ascii_lowercase();
    if v.starts_with('#') {
        return color_hex(&v);
    }
    if let Some(r) = v.strip_prefix("rgba(").or_else(|| v.strip_prefix("rgb(")) {
        let n: Vec<f32> = r
            .trim_end_matches(')')
            .split([',', ' ', '/'])
            .filter(|x| !x.is_empty())
            .filter_map(|x| {
                if let Some(p) = x.strip_suffix('%') {
                    p.parse::<f32>().ok().map(|p| p * 2.55)
                } else {
                    x.parse::<f32>().ok()
                }
            })
            .collect();
        if n.len() >= 3 {
            if n.len() >= 4 && n[3] == 0.0 {
                return None;
            }
            return Some([
                n[0].clamp(0.0, 255.0) as u8,
                n[1].clamp(0.0, 255.0) as u8,
                n[2].clamp(0.0, 255.0) as u8,
            ]);
        }
        return None;
    }
    Some(match v.as_str() {
        "black" => [0, 0, 0],
        "white" => [255, 255, 255],
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "blue" => [0, 0, 255],
        "yellow" => [255, 255, 0],
        "orange" => [255, 165, 0],
        "purple" => [128, 0, 128],
        "gray" | "grey" => [128, 128, 128],
        "silver" => [192, 192, 192],
        "maroon" => [128, 0, 0],
        "navy" => [0, 0, 128],
        "teal" => [0, 128, 128],
        "olive" => [128, 128, 0],
        "lime" => [0, 255, 0],
        "aqua" | "cyan" => [0, 255, 255],
        "fuchsia" | "magenta" => [255, 0, 255],
        "brown" => [165, 42, 42],
        "pink" => [255, 192, 203],
        "gold" => [255, 215, 0],
        "darkred" => [139, 0, 0],
        "darkgreen" => [0, 100, 0],
        "darkblue" => [0, 0, 139],
        "darkgray" | "darkgrey" => [169, 169, 169],
        "lightgray" | "lightgrey" => [211, 211, 211],
        "lightblue" => [173, 216, 230],
        "lightgreen" => [144, 238, 144],
        "lightyellow" => [255, 255, 224],
        "whitesmoke" => [245, 245, 245],
        "gainsboro" => [220, 220, 220],
        "steelblue" => [70, 130, 180],
        "royalblue" => [65, 105, 225],
        "crimson" => [220, 20, 60],
        "tomato" => [255, 99, 71],
        "coral" => [255, 127, 80],
        "salmon" => [250, 128, 114],
        "indigo" => [75, 0, 130],
        "violet" => [238, 130, 238],
        "beige" => [245, 245, 220],
        "ivory" => [255, 255, 240],
        "khaki" => [240, 230, 140],
        "darkorange" => [255, 140, 0],
        "skyblue" => [135, 206, 235],
        "slategray" | "slategrey" => [112, 128, 144],
        "dimgray" | "dimgrey" => [105, 105, 105],
        "aliceblue" => [240, 248, 255],
        "honeydew" => [240, 255, 240],
        "lavender" => [230, 230, 250],
        "mintcream" => [245, 255, 250],
        "seashell" => [255, 245, 238],
        "linen" => [250, 240, 230],
        "cornsilk" => [255, 248, 220],
        "forestgreen" => [34, 139, 34],
        "seagreen" => [46, 139, 87],
        "firebrick" => [178, 34, 34],
        "chocolate" => [210, 105, 30],
        "tan" => [210, 180, 140],
        _ => return None,
    })
}

/// Una longitud CSS en puntos (`em` y `%` respecto a `base`).
pub(crate) fn longitud(v: &str, base: f32) -> Option<f32> {
    let v = v.trim().to_ascii_lowercase();
    let num = |s: &str| s.trim().parse::<f32>().ok().filter(|x| x.is_finite());
    let r = if let Some(n) = v.strip_suffix("pt") {
        num(n)?
    } else if let Some(n) = v.strip_suffix("px") {
        num(n)? * 0.75
    } else if let Some(n) = v.strip_suffix("rem") {
        num(n)? * 12.0
    } else if let Some(n) = v.strip_suffix("em") {
        num(n)? * base
    } else if let Some(n) = v.strip_suffix('%') {
        num(n)? * base / 100.0
    } else if let Some(n) = v.strip_suffix("cm") {
        num(n)? * 72.0 / 2.54
    } else if let Some(n) = v.strip_suffix("mm") {
        num(n)? * 72.0 / 25.4
    } else if let Some(n) = v.strip_suffix("in") {
        num(n)? * 72.0
    } else if let Some(n) = v.strip_suffix("pc") {
        num(n)? * 12.0
    } else if v == "0" {
        0.0
    } else {
        num(&v)? * 0.75
    };
    Some(r.clamp(-5000.0, 5000.0))
}

fn declaraciones(style: &str) -> impl Iterator<Item = (String, String)> + '_ {
    style.split(';').filter_map(|d| {
        let (k, v) = d.split_once(':')?;
        let v = v.trim().trim_end_matches("!important").trim();
        Some((k.trim().to_ascii_lowercase(), v.to_string()))
    })
}

fn borde_css(v: &str) -> Option<Borde> {
    let v = v.to_ascii_lowercase();
    if v.contains("none") || v.contains("hidden") || v.trim() == "0" {
        return Some(Borde {
            grosor: 0.0,
            color: [0, 0, 0],
            tipo: TipoLinea::Simple,
        });
    }
    let mut b = Borde::fino();
    for p in v.split_whitespace() {
        if let Some(c) = color_css(p) {
            b.color = c;
        } else if let Some(l) = longitud(p, 12.0) {
            b.grosor = l.clamp(0.25, 6.0);
        } else {
            match p {
                "double" => b.tipo = TipoLinea::Doble,
                "dashed" => b.tipo = TipoLinea::Discontinua,
                "dotted" => b.tipo = TipoLinea::Punteada,
                "thin" => b.grosor = 0.75,
                "medium" => b.grosor = 2.25,
                "thick" => b.grosor = 3.75,
                _ => {}
            }
        }
    }
    Some(b)
}

// ---------------------------------------------------------------- Árbol a documento

#[derive(Clone, Default)]
struct Ctx {
    car: EstiloCar,
    par: EstiloPar,
    titulo: Option<u8>,
    lista: Option<(usize, u8)>,
    pre: bool,
    /// Profundidad de listas.
    nivel: u8,
}

struct Flujo {
    out: Vec<Bloque>,
    cur: Vec<Linea>,
    /// Lo del párrafo abierto.
    par: EstiloPar,
    car: EstiloCar,
    titulo: Option<u8>,
    lista: Option<(usize, u8)>,
}

impl Flujo {
    fn nuevo(ctx: &Ctx) -> Flujo {
        Flujo {
            out: Vec::new(),
            cur: Vec::new(),
            par: ctx.par.clone(),
            car: ctx.car.clone(),
            titulo: ctx.titulo,
            lista: ctx.lista,
        }
    }
    fn tiene_contenido(&self) -> bool {
        self.cur.iter().any(|l| match l {
            Linea::Texto(t, _) => !t.trim().is_empty(),
            _ => true,
        })
    }
    /// Cierra el párrafo abierto (si tiene algo).
    fn cerrar(&mut self, forzar: bool) {
        // Quita los blancos del final.
        while let Some(Linea::Texto(t, _)) = self.cur.last_mut() {
            let n = t.trim_end_matches(' ').len();
            t.truncate(n);
            if t.is_empty() {
                self.cur.pop();
            } else {
                break;
            }
        }
        if self.tiene_contenido() || forzar {
            let p = Parrafo {
                estilo: self.par.clone(),
                car: self.car.clone(),
                contenido: std::mem::take(&mut self.cur),
                titulo: self.titulo,
                lista: self.lista.take(),
                clase: None,
            };
            self.out.push(Bloque::Parrafo(p));
        }
        self.cur.clear();
    }
    fn empujar_texto(&mut self, t: &str, e: &EstiloCar, pre: bool) {
        if pre {
            for (i, l) in t.split('\n').enumerate() {
                if i > 0 {
                    self.cur.push(Linea::Salto);
                }
                let l = l.trim_end_matches('\r');
                if !l.is_empty() {
                    self.cur.push(Linea::Texto(l.to_string(), e.clone()));
                }
            }
            return;
        }
        let mut s = String::with_capacity(t.len());
        let mut blanco = false;
        for c in t.chars() {
            if c.is_ascii_whitespace() || c == '\u{c}' {
                blanco = true;
            } else {
                if blanco {
                    s.push(' ');
                }
                blanco = false;
                s.push(c);
            }
        }
        if blanco {
            s.push(' ');
        }
        // Sin blanco al principio del párrafo ni dos seguidos.
        let previo_blanco = match self.cur.last() {
            None | Some(Linea::Salto) => true,
            Some(Linea::Texto(x, _)) => x.ends_with(' '),
            _ => false,
        };
        if previo_blanco {
            s = s.trim_start_matches(' ').to_string();
        }
        if s.is_empty() {
            return;
        }
        if let Some(Linea::Texto(x, e0)) = self.cur.last_mut()
            && e0 == e
        {
            x.push_str(&s);
            return;
        }
        self.cur.push(Linea::Texto(s, e.clone()));
    }
}

/// Una regla de CSS sencilla: (etiqueta, clases, id) → declaraciones, con su especificidad.
struct Regla {
    tag: Option<String>,
    clases: Vec<String>,
    id: Option<String>,
    especificidad: u32,
    orden: usize,
    decl: String,
}

/// Lee las reglas de las hojas `<style>`: solo selectores simples (`p`, `.c`, `p.c`, `#id`);
/// de un selector compuesto (`div p`) se toma el último tramo.
fn reglas_css(css: &str) -> Vec<Regla> {
    let mut v = Vec::new();
    // Sin comentarios ni @media/@font-face (bloques anidados).
    let mut limpio = String::with_capacity(css.len());
    let mut resto = css;
    while let Some(i) = resto.find("/*") {
        limpio.push_str(&resto[..i]);
        resto = resto[i + 2..]
            .find("*/")
            .map(|f| &resto[i + 2 + f + 2..])
            .unwrap_or("");
    }
    limpio.push_str(resto);
    let mut prof = 0i32;
    let mut sel = String::new();
    let mut decl = String::new();
    let mut en_at = false;
    for c in limpio.chars() {
        match c {
            '{' => {
                prof += 1;
                if prof == 1 && sel.trim_start().starts_with('@') {
                    en_at = !sel.trim_start().starts_with("@media screen")
                        && !sel.trim_start().starts_with("@media all");
                    if !en_at {
                        prof = 0;
                    }
                    sel.clear();
                }
            }
            '}' => {
                if prof == 1 && !en_at {
                    for s in sel.split(',') {
                        let ult = s
                            .split_whitespace()
                            .last()
                            .unwrap_or("")
                            .split(['>', '+', '~'])
                            .next_back()
                            .unwrap_or("")
                            .trim();
                        if ult.is_empty() || ult.contains([':', '[', '*']) {
                            continue;
                        }
                        let (mut tag, mut clases, mut id) = (None, Vec::new(), None);
                        let mut actual = String::new();
                        let mut tipo = 't';
                        for ch in ult.chars().chain(std::iter::once('.')) {
                            if ch == '.' || ch == '#' {
                                if !actual.is_empty() {
                                    match tipo {
                                        't' => tag = Some(actual.to_ascii_lowercase()),
                                        '.' => clases.push(actual.clone()),
                                        _ => id = Some(actual.clone()),
                                    }
                                }
                                actual.clear();
                                tipo = ch;
                            } else {
                                actual.push(ch);
                            }
                        }
                        let especificidad = id.is_some() as u32 * 100
                            + clases.len() as u32 * 10
                            + tag.is_some() as u32;
                        if v.len() < 10_000 {
                            v.push(Regla {
                                tag,
                                clases,
                                id,
                                especificidad,
                                orden: v.len(),
                                decl: decl.clone(),
                            });
                        }
                    }
                }
                prof -= 1;
                if prof <= 0 {
                    prof = 0;
                    en_at = false;
                    sel.clear();
                    decl.clear();
                }
            }
            _ if prof == 0 => sel.push(c),
            _ if prof == 1 && !en_at => decl.push(c),
            _ => {}
        }
    }
    v.sort_by_key(|r| (r.especificidad, r.orden));
    v
}

struct Conv {
    reglas: Vec<Regla>,
    listas: Vec<Lista>,
    titulo: Option<String>,
    ancho_util: f32,
    imagenes: usize,
}

const ANCHO_UTIL: f32 = 595.3 - 2.0 * 70.87;

fn es_bloque(tag: &str) -> bool {
    BLOQUES.contains(&tag)
}

impl Conv {
    /// Aplica los atributos y el estilo en línea de un elemento al contexto.
    fn estilo(&self, n: &Nodo, ctx: &mut Ctx) {
        let Nodo::Elem { tag, .. } = n else { return };
        let base = ctx.car.tam.unwrap_or(11.0);
        match tag.as_str() {
            "b" | "strong" => ctx.car.negrita = Some(true),
            "i" | "em" | "cite" | "var" | "dfn" => ctx.car.cursiva = Some(true),
            "u" | "ins" => ctx.car.subrayado = Some(true),
            "s" | "strike" | "del" => ctx.car.tachado = Some(true),
            "sup" => ctx.car.vertical = 1,
            "sub" => ctx.car.vertical = -1,
            "small" => ctx.car.tam = Some(base * 0.83),
            "big" => ctx.car.tam = Some(base * 1.2),
            "mark" => ctx.car.fondo = Some([255, 255, 0]),
            "code" | "kbd" | "samp" | "tt" => {
                ctx.car.fuente = Some("Consolas".into());
                ctx.car.tam = Some((base * 0.95).max(6.0));
                if !ctx.pre {
                    ctx.car.fondo = Some([0xF2, 0xF2, 0xF2]);
                }
            }
            "a" if n.attr("href").is_some() => {
                ctx.car.color = Some([0x05, 0x63, 0xC1]);
                ctx.car.subrayado = Some(true);
            }
            "center" => ctx.par.alineacion = Some(Alineacion::Centro),
            "th" => {
                ctx.car.negrita = Some(true);
                ctx.par.alineacion = Some(Alineacion::Centro);
            }
            "font" => {
                if let Some(c) = n.attr("color").and_then(color_css) {
                    ctx.car.color = Some(c);
                }
                if let Some(f) = n.attr("face") {
                    ctx.car.fuente = f
                        .split(',')
                        .next()
                        .map(|f| f.trim().trim_matches(['"', '\'']).to_string())
                        .filter(|f| !f.is_empty());
                }
                if let Some(t) = n.attr("size").and_then(|s| s.trim().parse::<i32>().ok()) {
                    ctx.car.tam = Some(
                        [7.5, 10.0, 12.0, 13.5, 18.0, 24.0, 36.0][(t.clamp(1, 7) - 1) as usize],
                    );
                }
            }
            _ => {}
        }
        if let Some(a) = n.attr("align") {
            ctx.par.alineacion = match a.to_ascii_lowercase().as_str() {
                "center" | "middle" => Some(Alineacion::Centro),
                "right" => Some(Alineacion::Derecha),
                "justify" => Some(Alineacion::Justificada),
                "left" => Some(Alineacion::Izquierda),
                _ => ctx.par.alineacion,
            };
        }
        // CSS de las hojas que casan con el elemento, y después el estilo en línea.
        let mut combinado = String::new();
        if !self.reglas.is_empty() {
            let clases: Vec<&str> = n
                .attr("class")
                .map(|c| c.split_whitespace().collect())
                .unwrap_or_default();
            let id = n.attr("id");
            for r in &self.reglas {
                if r.tag.as_deref().is_some_and(|t| t != tag)
                    || r.id.as_deref().is_some_and(|i| Some(i) != id)
                    || !r.clases.iter().all(|c| clases.contains(&c.as_str()))
                {
                    continue;
                }
                if r.tag.is_none() && r.id.is_none() && r.clases.is_empty() {
                    continue;
                }
                combinado.push_str(&r.decl);
                combinado.push(';');
            }
        }
        if let Some(st) = n.attr("style") {
            combinado.push_str(st);
        }
        if combinado.is_empty() {
            return;
        }
        let st = combinado.as_str();
        let bloque = es_bloque(tag);
        for (k, v) in declaraciones(st) {
            let vl = v.to_ascii_lowercase();
            match k.as_str() {
                "color" => ctx.car.color = color_css(&v).or(ctx.car.color),
                "background-color" | "background" if !bloque || tag == "span" => {
                    if let Some(c) = vl.split_whitespace().find_map(color_css) {
                        ctx.car.fondo = Some(c);
                    }
                }
                "background-color" | "background" => {
                    if let Some(c) = vl.split_whitespace().find_map(color_css) {
                        ctx.par.fondo = Some(c);
                    }
                }
                "font-size" => {
                    let t = match vl.as_str() {
                        "xx-small" => Some(7.0),
                        "x-small" => Some(7.5),
                        "small" => Some(10.0),
                        "medium" => Some(12.0),
                        "large" => Some(13.5),
                        "x-large" => Some(18.0),
                        "xx-large" => Some(24.0),
                        "smaller" => Some(base * 0.83),
                        "larger" => Some(base * 1.2),
                        _ => longitud(&vl, base),
                    };
                    if let Some(t) = t.filter(|t| *t >= 1.0) {
                        ctx.car.tam = Some(t.min(400.0));
                    }
                }
                "font-weight" => {
                    ctx.car.negrita = Some(
                        vl == "bold"
                            || vl == "bolder"
                            || vl.parse::<u32>().map(|w| w >= 600).unwrap_or(false),
                    )
                }
                "font-style" => {
                    ctx.car.cursiva = Some(vl.contains("italic") || vl.contains("oblique"))
                }
                "text-decoration" | "text-decoration-line" => {
                    if vl.contains("underline") {
                        ctx.car.subrayado = Some(true);
                    }
                    if vl.contains("line-through") {
                        ctx.car.tachado = Some(true);
                    }
                    if vl.contains("none") {
                        ctx.car.subrayado = Some(false);
                        ctx.car.tachado = Some(false);
                    }
                }
                "font-family" => {
                    if let Some(f) = v
                        .split(',')
                        .next()
                        .map(|f| f.trim().trim_matches(['"', '\'']).to_string())
                        .filter(|f| !f.is_empty())
                    {
                        let f = match f.to_ascii_lowercase().as_str() {
                            "serif" => "Times New Roman".to_string(),
                            "sans-serif" | "system-ui" | "-apple-system" => "Arial".to_string(),
                            "monospace" => "Courier New".to_string(),
                            _ => f,
                        };
                        ctx.car.fuente = Some(f);
                    }
                }
                "font-variant" if vl.contains("small-caps") => ctx.car.versalitas = true,
                "text-transform" if vl == "uppercase" => ctx.car.mayusculas = true,
                "vertical-align" if vl == "super" => ctx.car.vertical = 1,
                "vertical-align" if vl == "sub" => ctx.car.vertical = -1,
                "letter-spacing" => ctx.car.espaciado = longitud(&vl, base),
                "text-align" => {
                    ctx.par.alineacion = match vl.as_str() {
                        "center" => Some(Alineacion::Centro),
                        "right" | "end" => Some(Alineacion::Derecha),
                        "justify" => Some(Alineacion::Justificada),
                        "left" | "start" => Some(Alineacion::Izquierda),
                        _ => ctx.par.alineacion,
                    }
                }
                "text-indent" => ctx.par.primera = longitud(&vl, base),
                "margin-left" | "padding-left" if bloque => {
                    if let Some(l) = longitud(&vl, base) {
                        ctx.par.sangria_izq =
                            Some(ctx.par.sangria_izq.unwrap_or(0.0) + l.clamp(0.0, 300.0));
                    }
                }
                "margin-right" if bloque => {
                    ctx.par.sangria_der = longitud(&vl, base).map(|l| l.clamp(0.0, 300.0))
                }
                "margin-top" if bloque => {
                    ctx.par.antes = longitud(&vl, base).map(|l| l.clamp(0.0, 300.0))
                }
                "margin-bottom" if bloque => {
                    ctx.par.despues = longitud(&vl, base).map(|l| l.clamp(0.0, 300.0))
                }
                "margin" if bloque => {
                    let p: Vec<f32> = vl
                        .split_whitespace()
                        .filter_map(|x| longitud(x, base))
                        .map(|l| l.clamp(0.0, 300.0))
                        .collect();
                    match p.len() {
                        1 => {
                            ctx.par.antes = Some(p[0]);
                            ctx.par.despues = Some(p[0]);
                        }
                        2 | 3 => {
                            ctx.par.antes = Some(p[0]);
                            ctx.par.despues = Some(*p.get(2).unwrap_or(&p[0]));
                        }
                        4 => {
                            ctx.par.antes = Some(p[0]);
                            ctx.par.despues = Some(p[2]);
                            ctx.par.sangria_izq = Some(ctx.par.sangria_izq.unwrap_or(0.0) + p[3]);
                        }
                        _ => {}
                    }
                }
                "line-height" => {
                    ctx.par.interlineado = if let Ok(m) = vl.parse::<f32>() {
                        Some(Interlineado::Multiple(m.clamp(0.5, 10.0)))
                    } else if let Some(p) = vl
                        .strip_suffix('%')
                        .and_then(|p| p.trim().parse::<f32>().ok())
                    {
                        Some(Interlineado::Multiple((p / 100.0).clamp(0.5, 10.0)))
                    } else if vl == "normal" {
                        Some(Interlineado::Multiple(1.0))
                    } else {
                        longitud(&vl, base).map(|l| Interlineado::Exacto(l.clamp(1.0, 1000.0)))
                    }
                }
                "border" if bloque && !matches!(tag.as_str(), "table" | "td" | "th") => {
                    if let Some(b) = borde_css(&v) {
                        ctx.par.bordes = [Some(b); 4];
                    }
                }
                "border-left" if bloque => ctx.par.bordes[1] = borde_css(&v),
                "border-bottom" if bloque && !matches!(tag.as_str(), "td" | "th") => {
                    ctx.par.bordes[2] = borde_css(&v)
                }
                "border-top" if bloque && !matches!(tag.as_str(), "td" | "th") => {
                    ctx.par.bordes[0] = borde_css(&v)
                }
                _ => {}
            }
        }
    }

    fn imagen(&mut self, n: &Nodo, f: &mut Flujo, ctx: &Ctx) {
        let src = n.attr("src").unwrap_or("");
        let datos = src.strip_prefix("data:").and_then(|r| {
            let (cab, d) = r.split_once(',')?;
            if cab.ends_with(";base64") {
                let limpio: String = d.chars().filter(|c| !c.is_whitespace()).collect();
                base64::engine::general_purpose::STANDARD
                    .decode(limpio.trim_end_matches('='))
                    .ok()
                    .or_else(|| {
                        base64::engine::general_purpose::STANDARD_NO_PAD
                            .decode(limpio.trim_end_matches('='))
                            .ok()
                    })
            } else {
                None
            }
        });
        let Some(d) = datos.filter(|d| matches!(tipo_imagen(d).0, "png" | "jpeg" | "gif" | "bmp"))
        else {
            if let Some(alt) = n.attr("alt").filter(|a| !a.trim().is_empty()) {
                f.empujar_texto(&format!("[{}]", alt.trim()), &ctx.car, false);
            }
            return;
        };
        self.imagenes += 1;
        if self.imagenes > 2000 {
            return;
        }
        let (pw, ph) = tam_imagen(&d)
            .map(|(w, h)| (w as f32, h as f32))
            .unwrap_or((200.0, 150.0));
        let estilo = n.attr("style").unwrap_or("");
        let mut w = n
            .attr("width")
            .and_then(|v| longitud(v, self.ancho_util / 0.75 * 100.0 / 100.0));
        let mut h = n.attr("height").and_then(|v| longitud(v, 100.0));
        for (k, v) in declaraciones(estilo) {
            match k.as_str() {
                "width" => w = longitud(&v, self.ancho_util).or(w),
                "height" => h = longitud(&v, 100.0).or(h),
                _ => {}
            }
        }
        // % en el atributo width: del ancho útil.
        if let Some(p) = n
            .attr("width")
            .and_then(|v| v.trim().strip_suffix('%'))
            .and_then(|p| p.parse::<f32>().ok())
        {
            w = Some(self.ancho_util * p / 100.0);
        }
        let (pw, ph) = (pw.max(1.0) * 0.75, ph.max(1.0) * 0.75);
        let (mut w, mut h) = match (w, h) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * ph / pw),
            (None, Some(h)) => (h * pw / ph, h),
            (None, None) => (pw, ph),
        };
        if w > self.ancho_util {
            h *= self.ancho_util / w;
            w = self.ancho_util;
        }
        f.cur.push(Linea::Imagen(Imagen {
            datos: d,
            ancho: w.max(1.0),
            alto: h.max(1.0),
        }));
    }

    fn hijos(&mut self, hijos: &[Nodo], ctx: &Ctx, f: &mut Flujo) {
        for h in hijos {
            self.nodo(h, ctx, f);
        }
    }

    fn nodo(&mut self, n: &Nodo, ctx: &Ctx, f: &mut Flujo) {
        let (tag, hijos) = match n {
            Nodo::Texto(t) => {
                f.empujar_texto(t, &ctx.car, ctx.pre);
                return;
            }
            Nodo::Elem { tag, hijos, .. } => (tag.as_str(), hijos),
        };
        let mut c = ctx.clone();
        match tag {
            "head" | "script" | "style" | "meta" | "link" | "noscript" | "template" | "select"
            | "option" | "button" | "iframe" | "object" | "svg" | "math" | "canvas" | "video"
            | "audio" => return,
            "title" => {
                let mut t = String::new();
                n.texto_plano(&mut t);
                if self.titulo.is_none() && !t.trim().is_empty() {
                    self.titulo = Some(t.trim().to_string());
                }
                return;
            }
            "br" => {
                f.cur.push(Linea::Salto);
                return;
            }
            "img" => {
                self.imagen(n, f, ctx);
                return;
            }
            "hr" => {
                f.cerrar(false);
                let par = EstiloPar {
                    bordes: [
                        None,
                        None,
                        Some(Borde {
                            grosor: 0.75,
                            color: [0xA0, 0xA0, 0xA0],
                            tipo: TipoLinea::Simple,
                        }),
                        None,
                    ],
                    despues: Some(8.0),
                    ..ctx.par.clone()
                };
                f.out.push(Bloque::Parrafo(Parrafo {
                    estilo: par,
                    car: EstiloCar {
                        tam: Some(4.0),
                        ..Default::default()
                    },
                    ..Default::default()
                }));
                return;
            }
            "table" => {
                f.cerrar(false);
                self.estilo(n, &mut c);
                let t = self.tabla(n, &c);
                if !t.filas.is_empty() {
                    f.out.push(Bloque::Tabla(t));
                }
                // Un párrafo tras la tabla para que dos tablas seguidas no se unan.
                return;
            }
            "input" => {
                if matches!(n.attr("type"), Some("checkbox")) {
                    let marcado = n.attr("checked").is_some();
                    f.empujar_texto(
                        if marcado { "\u{2611} " } else { "\u{2610} " },
                        &ctx.car,
                        false,
                    );
                }
                return;
            }
            _ => {}
        }
        if !es_bloque(tag) {
            // En línea.
            self.estilo(n, &mut c);
            if tag == "a"
                && let Some(href) = n.attr("href").filter(|h| {
                    !h.trim().is_empty()
                        && !h
                            .trim_start()
                            .to_ascii_lowercase()
                            .starts_with("javascript:")
                })
            {
                let mut sub = Flujo {
                    out: Vec::new(),
                    cur: Vec::new(),
                    par: f.par.clone(),
                    car: f.car.clone(),
                    titulo: f.titulo,
                    lista: f.lista,
                };
                self.hijos(hijos, &c, &mut sub);
                if sub.out.is_empty() {
                    if !sub.cur.is_empty() {
                        f.cur.push(Linea::Enlace(href.trim().to_string(), sub.cur));
                    }
                } else {
                    // Bloques dentro del enlace: se quedan sin enlace.
                    f.cerrar(false);
                    f.out.extend(sub.out);
                    f.cur = sub.cur;
                }
                return;
            }
            self.hijos(hijos, &c, f);
            return;
        }
        // En bloque.
        f.cerrar(false);
        let base = c.car.tam.unwrap_or(11.0);
        let _ = base;
        match tag {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                c.titulo = tag[1..].parse().ok();
                c.lista = None;
                // El tamaño heredado (de un `body { font-size }`) no aplasta el del título.
                let k =
                    [2.0, 1.5, 1.17, 1.0, 0.83, 0.67][(c.titulo.unwrap_or(1) as usize - 1).min(5)];
                c.car.tam = c.car.tam.map(|t| t * k);
                if c.car.tam.is_some() {
                    c.car.negrita = Some(true);
                }
            }
            "blockquote" => {
                c.par.sangria_izq = Some(c.par.sangria_izq.unwrap_or(0.0) + 28.0);
                c.par.bordes[1] = Some(Borde {
                    grosor: 2.25,
                    color: [0xC0, 0xC0, 0xC0],
                    tipo: TipoLinea::Simple,
                });
                c.car.color = c.car.color.or(Some([0x40, 0x40, 0x40]));
            }
            "pre" => {
                c.pre = true;
                c.car.fuente = Some("Consolas".into());
                c.car.tam = Some(10.0);
                c.par.fondo = Some([0xF4, 0xF4, 0xF4]);
                c.par.interlineado = Some(Interlineado::Multiple(1.0));
                c.par.despues = Some(8.0);
            }
            "dd" => c.par.sangria_izq = Some(c.par.sangria_izq.unwrap_or(0.0) + 36.0),
            "dt" => c.car.negrita = Some(true),
            "figcaption" | "caption" => {
                c.par.alineacion = Some(Alineacion::Centro);
                c.car.cursiva = Some(true);
            }
            "ul" | "ol" => {
                let ord = tag == "ol";
                let mut l = if ord {
                    Lista::numerada()
                } else {
                    Lista::vinetas()
                };
                let nivel = ctx.nivel.min(8);
                if ord {
                    let tipo = n.attr("type").unwrap_or("1");
                    let fmt = match tipo {
                        "a" => "lowerLetter",
                        "A" => "upperLetter",
                        "i" => "lowerRoman",
                        "I" => "upperRoman",
                        _ => "decimal",
                    };
                    let inicio = n
                        .attr("start")
                        .and_then(|s| s.trim().parse::<u32>().ok())
                        .unwrap_or(1)
                        .min(32767);
                    for nv in l.niveles.iter_mut() {
                        nv.formato = fmt.into();
                        nv.inicio = inicio;
                    }
                }
                if self.listas.len() < 5000 {
                    self.listas.push(l);
                }
                c.lista = Some((self.listas.len() - 1, nivel));
                c.nivel = nivel + 1;
                self.estilo(n, &mut c);
                let antes = std::mem::replace(&mut f.par, c.par.clone());
                self.hijos(hijos, &c, f);
                f.cerrar(false);
                f.par = antes;
                return;
            }
            "li" => {
                let mut c2 = c.clone();
                c2.par.despues = Some(0.0);
                c2.par.sangria_izq = None;
                self.estilo(n, &mut c2);
                let (pp, pc, pt, pl) = (
                    std::mem::replace(&mut f.par, c2.par.clone()),
                    std::mem::replace(&mut f.car, c2.car.clone()),
                    f.titulo.take(),
                    f.lista,
                );
                f.lista = c
                    .lista
                    .or(Some((self.listas.len().saturating_sub(1), 0)))
                    .filter(|_| !self.listas.is_empty());
                let mut c3 = c2.clone();
                // Lo de dentro del <li> (párrafos) no vuelve a llevar número.
                c3.lista = None;
                c3.par.sangria_izq = Some(36.0 * c.nivel as f32);
                self.hijos_li(hijos, &c3, f);
                f.cerrar(f.lista.is_some());
                f.par = pp;
                f.car = pc;
                f.titulo = pt;
                f.lista = pl;
                return;
            }
            _ => {}
        }
        self.estilo(n, &mut c);
        let (pp, pc, pt, pl) = (
            std::mem::replace(&mut f.par, c.par.clone()),
            std::mem::replace(&mut f.car, c.car.clone()),
            std::mem::replace(&mut f.titulo, c.titulo),
            f.lista.take(),
        );
        self.hijos(hijos, &c, f);
        let vacio = matches!(tag, "p") && !f.tiene_contenido() && f.out.last().is_none_or(|_| true);
        f.cerrar(vacio && hijos.is_empty());
        f.par = pp;
        f.car = pc;
        f.titulo = pt;
        f.lista = pl;
    }

    /// El contenido de un `<li>`: el primer párrafo lleva el número; los demás, sangrados.
    fn hijos_li(&mut self, hijos: &[Nodo], c: &Ctx, f: &mut Flujo) {
        for h in hijos {
            if let Nodo::Elem { tag, hijos: hh, .. } = h
                && tag == "p"
                && f.lista.is_some()
                && !f.tiene_contenido()
            {
                // <li><p>texto</p>: el texto en el párrafo numerado.
                let mut c2 = c.clone();
                self.estilo(h, &mut c2);
                self.hijos(hh, &c2, f);
                f.cerrar(true);
                continue;
            }
            if let Nodo::Elem { tag, .. } = h
                && es_bloque(tag)
                && f.lista.is_some()
            {
                f.cerrar(true);
            }
            self.nodo(h, c, f);
        }
    }

    fn tabla(&mut self, n: &Nodo, ctx: &Ctx) -> Tabla {
        // Las filas (de thead/tbody/tfoot o directas) y el título.
        let mut filas: Vec<(&Nodo, bool)> = Vec::new();
        let mut leyenda: Option<&Nodo> = None;
        if let Nodo::Elem { hijos, .. } = n {
            for h in hijos {
                if let Nodo::Elem { tag, hijos: hh, .. } = h {
                    match tag.as_str() {
                        "tr" => filas.push((h, false)),
                        "thead" | "tbody" | "tfoot" => {
                            for f in hh {
                                if matches!(f, Nodo::Elem { tag, .. } if tag == "tr") {
                                    filas.push((f, tag == "thead"));
                                }
                            }
                        }
                        "caption" => leyenda = Some(h),
                        _ => {}
                    }
                }
            }
        }
        filas.truncate(20_000);
        let con_borde = n.attr("border").map(|b| b.trim() != "0").unwrap_or(false)
            || n.attr("style")
                .map(|s| {
                    declaraciones(s).any(|(k, v)| {
                        k.starts_with("border") && !v.contains("none") && v.trim() != "0"
                    })
                })
                .unwrap_or(false);
        let borde_tabla = if con_borde {
            Some(Borde {
                grosor: 0.5,
                color: [0x80, 0x80, 0x80],
                tipo: TipoLinea::Simple,
            })
        } else {
            None
        };
        let fondo_tabla = n.attr("bgcolor").and_then(color_css);
        // Rejilla: ocupación por las combinaciones verticales.
        let mut ocupado: Vec<Vec<u32>> = Vec::new(); // filas restantes por columna
        let mut salida: Vec<Fila> = Vec::new();
        let mut pesos: Vec<f32> = Vec::new();
        let mut anchos_fijos: Vec<Option<f32>> = Vec::new();
        let mut ncol = 0usize;
        for (fi, (fila, cab)) in filas.iter().enumerate() {
            let Nodo::Elem { hijos, .. } = fila else {
                continue;
            };
            let mut c_fila = ctx.clone();
            self.estilo(fila, &mut c_fila);
            let fondo_fila = fila.attr("bgcolor").and_then(color_css).or_else(|| {
                fila.attr("style").and_then(|s| {
                    declaraciones(s)
                        .find(|(k, _)| k.starts_with("background"))
                        .and_then(|(_, v)| v.split_whitespace().find_map(color_css))
                })
            });
            if ocupado.len() <= fi {
                ocupado.push(vec![0; ncol]);
            }
            let mut celdas: Vec<Celda> = Vec::new();
            let mut col = 0usize;
            let continuar = |col: &mut usize, celdas: &mut Vec<Celda>, ocupado: &Vec<Vec<u32>>| {
                while ocupado
                    .get(fi)
                    .and_then(|o| o.get(*col))
                    .copied()
                    .unwrap_or(0)
                    > 0
                {
                    // Celda que continúa una combinación vertical de arriba.
                    let span = ocupado[fi]
                        .iter()
                        .skip(*col)
                        .take_while(|&&x| x > 0)
                        .count()
                        .max(1);
                    // Solo la anchura de la combinada (se guarda en la fila de arriba: aproximamos con 1).
                    let _ = span;
                    celdas.push(Celda {
                        columnas: 1,
                        combinar_v: Some(false),
                        ..Default::default()
                    });
                    *col += 1;
                }
            };
            for td in hijos
                .iter()
                .filter(|h| matches!(h, Nodo::Elem { tag, .. } if tag == "td" || tag == "th"))
            {
                continuar(&mut col, &mut celdas, &ocupado);
                let cs = td
                    .attr("colspan")
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, 1000);
                let rs = td
                    .attr("rowspan")
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, 65534)
                    .min(filas.len() - fi);
                let mut c = c_fila.clone();
                c.lista = None;
                c.titulo = None;
                c.nivel = 0;
                c.par.sangria_izq = None;
                c.par.despues = Some(0.0);
                c.par.antes = Some(0.0);
                c.par.interlineado = Some(Interlineado::Multiple(1.0));
                if *cab {
                    c.car.negrita = Some(true);
                }
                c.par.fondo = None;
                self.estilo(td, &mut c);
                let fondo = c
                    .par
                    .fondo
                    .take()
                    .or_else(|| td.attr("bgcolor").and_then(color_css))
                    .or(fondo_fila)
                    .or(fondo_tabla);
                let mut bordes = [None; 4];
                if let Some(b) = borde_tabla {
                    bordes = [Some(b); 4];
                }
                let mut vertical = Vertical::Arriba;
                if let Some(v) = td.attr("valign") {
                    vertical = match v.to_ascii_lowercase().as_str() {
                        "middle" | "center" => Vertical::Centro,
                        "bottom" => Vertical::Abajo,
                        _ => Vertical::Arriba,
                    };
                }
                let mut ancho_fijo = td.attr("width").and_then(|w| {
                    if let Some(p) = w.trim().strip_suffix('%') {
                        p.parse::<f32>().ok().map(|p| self.ancho_util * p / 100.0)
                    } else {
                        longitud(w, 12.0)
                    }
                });
                if let Some(st) = td.attr("style") {
                    for (k, v) in declaraciones(st) {
                        match k.as_str() {
                            "border" => {
                                if let Some(b) = borde_css(&v) {
                                    bordes = [Some(b); 4];
                                }
                            }
                            "border-top" => bordes[0] = borde_css(&v),
                            "border-left" => bordes[1] = borde_css(&v),
                            "border-bottom" => bordes[2] = borde_css(&v),
                            "border-right" => bordes[3] = borde_css(&v),
                            "vertical-align" => {
                                vertical = match v.trim() {
                                    "middle" => Vertical::Centro,
                                    "bottom" => Vertical::Abajo,
                                    _ => Vertical::Arriba,
                                }
                            }
                            "width" => {
                                if let Some(p) = v
                                    .trim()
                                    .strip_suffix('%')
                                    .and_then(|p| p.parse::<f32>().ok())
                                {
                                    ancho_fijo = Some(self.ancho_util * p / 100.0);
                                } else if let Some(l) = longitud(&v, 12.0) {
                                    ancho_fijo = Some(l);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                let Nodo::Elem { hijos: hh, .. } = td else {
                    continue;
                };
                let mut f = Flujo::nuevo(&c);
                let ancho_previo = self.ancho_util;
                self.ancho_util = (self.ancho_util / (ncol.max(1) as f32)).max(60.0);
                self.hijos(hh, &c, &mut f);
                self.ancho_util = ancho_previo;
                f.cerrar(false);
                let mut texto = String::new();
                td.texto_plano(&mut texto);
                let largo = texto
                    .split_whitespace()
                    .map(|p| p.chars().count())
                    .sum::<usize>() as f32
                    + texto.split_whitespace().count() as f32;
                if f.out.is_empty() {
                    f.out.push(Bloque::Parrafo(Parrafo {
                        estilo: c.par.clone(),
                        car: c.car.clone(),
                        ..Default::default()
                    }));
                }
                if col + cs > ncol {
                    ncol = col + cs;
                    for o in ocupado.iter_mut() {
                        o.resize(ncol, 0);
                    }
                    pesos.resize(ncol, 0.0);
                    anchos_fijos.resize(ncol, None);
                }
                for k in col..col + cs {
                    pesos[k] = pesos[k].max((largo / cs as f32).clamp(3.0, 40.0));
                    if cs == 1 && ancho_fijo.is_some() {
                        anchos_fijos[k] = ancho_fijo;
                    }
                }
                if rs > 1 {
                    for r in 1..rs {
                        while ocupado.len() <= fi + r {
                            ocupado.push(vec![0; ncol]);
                        }
                        for o in ocupado[fi + r][col..col + cs].iter_mut() {
                            *o = 1;
                        }
                    }
                }
                celdas.push(Celda {
                    columnas: cs as u32,
                    combinar_v: if rs > 1 { Some(true) } else { None },
                    bloques: f.out,
                    fondo,
                    bordes,
                    vertical,
                    margenes: Some([2.0, 5.4, 2.0, 5.4]),
                });
                col += cs;
            }
            continuar(&mut col, &mut celdas, &ocupado);
            // Las celdas que continúan heredan bordes y anchura de la de arriba.
            if let Some(arriba) = salida.last() {
                let mut ca = 0usize;
                let mut mapa: Vec<(usize, u32, [Option<Borde>; 4], Option<Rgb>)> = Vec::new();
                for c in &arriba.celdas {
                    mapa.push((ca, c.columnas.max(1), c.bordes, c.fondo));
                    ca += c.columnas.max(1) as usize;
                }
                let mut cc = 0usize;
                for c in celdas.iter_mut() {
                    if c.combinar_v == Some(false)
                        && let Some(m) = mapa.iter().find(|m| m.0 == cc)
                    {
                        c.columnas = m.1;
                        c.bordes = m.2;
                        c.fondo = m.3;
                    }
                    cc += c.columnas.max(1) as usize;
                }
                // Quitar las continuaciones duplicadas que cubrían columnas de una combinada ancha.
                let mut v2: Vec<Celda> = Vec::new();
                let mut cc = 0usize;
                let mut salto = 0usize;
                for c in celdas.into_iter() {
                    if salto > 0 && c.combinar_v == Some(false) {
                        salto -= 1;
                        continue;
                    }
                    let n = c.columnas.max(1) as usize;
                    if c.combinar_v == Some(false) && n > 1 {
                        salto = n - 1;
                    }
                    cc += n;
                    v2.push(c);
                }
                let _ = cc;
                celdas = v2;
            }
            if celdas.is_empty() {
                continue;
            }
            let alto = fila
                .attr("height")
                .and_then(|h| longitud(h, 12.0))
                .map(|h| (h, false));
            salida.push(Fila {
                alto,
                cabecera: *cab,
                celdas,
            });
        }
        // Anchos de columna: los fijos, y el resto repartido según el texto.
        let ncol = ncol.max(1);
        pesos.resize(ncol, 3.0);
        anchos_fijos.resize(ncol, None);
        let mut total_ancho = self.ancho_util;
        if let Some(w) = n.attr("width").or_else(|| {
            n.attr("style").and_then(|s| {
                s.split(';')
                    .find(|d| d.trim_start().starts_with("width"))
                    .and_then(|d| d.split_once(':'))
                    .map(|d| d.1)
            })
        }) {
            if let Some(p) = w
                .trim()
                .strip_suffix('%')
                .and_then(|p| p.trim().parse::<f32>().ok())
            {
                total_ancho = self.ancho_util * (p / 100.0).clamp(0.05, 1.0);
            } else if let Some(l) = longitud(w, 12.0) {
                total_ancho = l.clamp(20.0, self.ancho_util);
            }
        }
        let fijo: f32 = anchos_fijos.iter().flatten().sum();
        let libre_peso: f32 = pesos
            .iter()
            .zip(&anchos_fijos)
            .filter(|(_, f)| f.is_none())
            .map(|(p, _)| *p)
            .sum();
        let libre = (total_ancho - fijo).max(20.0 * ncol as f32);
        // Sin ancho explícito, una tabla de poco texto no ocupa toda la página.
        let natural: f32 = pesos.iter().map(|p| p * 7.0 + 18.0).sum();
        let libre =
            if n.attr("width").is_none() && !n.attr("style").is_some_and(|s| s.contains("width")) {
                libre.min(natural.max(libre * 0.3))
            } else {
                libre
            };
        let mut anchos: Vec<f32> = pesos
            .iter()
            .zip(&anchos_fijos)
            .map(|(p, f)| f.unwrap_or(libre * p / libre_peso.max(0.01)))
            .collect();
        let suma: f32 = anchos.iter().sum();
        if suma > self.ancho_util * 1.02 {
            let k = self.ancho_util / suma;
            anchos.iter_mut().for_each(|a| *a *= k);
        }
        if let Some(l) = leyenda {
            // El título de la tabla como una primera fila sin bordes.
            let mut c = ctx.clone();
            c.par.alineacion = Some(Alineacion::Centro);
            c.car.negrita = Some(true);
            let mut f = Flujo::nuevo(&c);
            if let Nodo::Elem { hijos, .. } = l {
                self.hijos(hijos, &c, &mut f);
            }
            f.cerrar(false);
            if !f.out.is_empty() {
                salida.insert(
                    0,
                    Fila {
                        alto: None,
                        cabecera: false,
                        celdas: vec![Celda {
                            columnas: ncol as u32,
                            bloques: f.out,
                            ..Default::default()
                        }],
                    },
                );
            }
        }
        let alineacion = match n.attr("align").map(|a| a.to_ascii_lowercase()) {
            Some(a) if a == "center" => Some(Alineacion::Centro),
            Some(a) if a == "right" => Some(Alineacion::Derecha),
            _ => None,
        };
        Tabla {
            anchos,
            filas: salida,
            alineacion,
            sangria: 0.0,
            bordes: None,
        }
    }
}

/// HTML (bytes en cualquier juego de caracteres) al documento de flujo.
pub fn html_a_doc(bytes: &[u8]) -> Doc {
    let s = decodificar(bytes);
    let raiz = analizar(&s);
    let mut doc = Doc::con_estilos_word();
    let mut css = String::new();
    fn hojas(v: &[Nodo], o: &mut String, prof: u32) {
        for n in v {
            if let Nodo::Elem { tag, hijos, .. } = n {
                if tag == "style" {
                    hijos.iter().for_each(|h| h.texto_plano(o));
                    o.push('\n');
                } else if prof < 64 && o.len() < (4 << 20) {
                    hojas(hijos, o, prof + 1);
                }
            }
        }
    }
    hojas(&raiz, &mut css, 0);
    let mut conv = Conv {
        reglas: reglas_css(&css),
        listas: Vec::new(),
        titulo: None,
        ancho_util: ANCHO_UTIL,
        imagenes: 0,
    };
    let ctx = Ctx::default();
    let mut f = Flujo::nuevo(&ctx);
    conv.hijos(&raiz, &ctx, &mut f);
    f.cerrar(false);
    doc.bloques = f.out;
    doc.listas = conv.listas;
    doc.titulo = conv.titulo;
    doc
}

/// Markdown (CommonMark con tablas, tachado y casillas) a HTML.
pub fn markdown_a_html(md: &str) -> String {
    use pulldown_cmark::{Options, Parser, html};
    let md = &md[..md.len().min(MAX_HTML)];
    let mut o = String::new();
    let op = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    html::push_html(&mut o, Parser::new_ext(md, op));
    o.replace("<table>", "<table border=\"1\" width=\"100%\">")
        .replace("<th>", "<th style=\"background-color:#F2F2F2\">")
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn entidades_basicas() {
        let r = reglas_css(
            "/* x */ p.nota, #a { color: red } @media print { p { color: blue } } div > span.b { font-weight: bold }",
        );
        assert_eq!(r.len(), 3);
        assert!(
            r.iter()
                .any(|x| x.tag.as_deref() == Some("span") && x.clases == ["b"])
        );
        assert_eq!(
            entidades("a &amp; b &lt;c&gt; &#233;&#xE9; &aacute;&ntilde; &zzz; &"),
            "a & b <c> éé áñ &zzz; &"
        );
    }

    #[test]
    fn arbol_tolerante() {
        let r = analizar("<p>uno<p>dos<ul><li>a<li>b</ul><table><tr><td>x<td>y</table>");
        let n = r
            .iter()
            .filter(|n| matches!(n, Nodo::Elem { tag, .. } if tag == "p"))
            .count();
        assert!(n >= 2);
    }

    #[test]
    fn documento() {
        let d = html_a_doc(b"<h1>T</h1><p style='color:red;font-size:14pt'>Hola <b>mundo</b></p><ol><li>a</li><li>b<ul><li>c</li></ul></li></ol><table border=1><tr><td colspan=2>x</td></tr><tr><td rowspan=2>a</td><td>b</td></tr><tr><td>c</td></tr></table>");
        assert!(matches!(&d.bloques[0], Bloque::Parrafo(p) if p.titulo == Some(1)));
        let Bloque::Parrafo(p) = &d.bloques[1] else {
            panic!()
        };
        assert_eq!(p.texto(), "Hola mundo");
        let t = d
            .bloques
            .iter()
            .find_map(|b| {
                if let Bloque::Tabla(t) = b {
                    Some(t)
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!(t.anchos.len(), 2);
        assert_eq!(t.filas[2].celdas[0].combinar_v, Some(false));
        assert!(
            d.bloques
                .iter()
                .filter(|b| matches!(b, Bloque::Parrafo(p) if p.lista.is_some()))
                .count()
                == 3
        );
    }

    #[test]
    fn hostil_no_entra_en_panico() {
        let mut s = String::new();
        for _ in 0..5000 {
            s.push_str("<div><span><table><tr><td>");
        }
        s.push_str("&#xFFFFFFFF; &#0; <img src='data:image/png;base64,iVBORw0KGgo='> <a href=javascript:x>y</a> <");
        let d = html_a_doc(s.as_bytes());
        let _ = crate::docx::escribir(&d).unwrap();
        for corte in [
            "<",
            "<a",
            "<a href='",
            "<!--",
            "<![CDATA[",
            "&#x",
            "<table><tr><td rowspan=999999 colspan=99999>",
        ] {
            let d = html_a_doc(corte.as_bytes());
            let _ = crate::docx::escribir(&d).unwrap();
        }
    }
}
