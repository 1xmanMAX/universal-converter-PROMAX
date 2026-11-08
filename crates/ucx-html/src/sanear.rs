//! **HTML de fuera, sin peligro**: se rehace etiqueta por etiqueta con una lista de las que se
//! dejan (lo que se lee: párrafos, títulos, listas, tablas, imágenes, enlaces…). Fuera los
//! `<script>`, `<style>`, `<iframe>` y compañía *con lo que llevan dentro*, los atributos `on…`
//! y `style`, y los enlaces que no son a sitios seguros. Como `EpubAHtml.kt` de PixPin: los
//! capítulos no pasan por un analizador de XML, se tratan como texto.

use crate::comun::escapar_en;

/// Etiquetas que se quitan con todo su contenido.
const FUERA_CON_TODO: &[&str] = &["script", "style", "iframe", "object", "embed", "noscript", "applet", "template", "head", "title", "frameset", "frame", "math-script", "form", "select", "textarea", "button", "audio", "video", "canvas", "foreignobject"];

/// Las que se dejan.
const PERMITIDAS: &[&str] = &[
    "p", "div", "span", "a", "img", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "dl", "dt", "dd", "table", "thead", "tbody", "tfoot", "tr", "td", "th", "caption", "colgroup", "col",
    "blockquote", "pre", "code", "em", "strong", "b", "i", "u", "s", "strike", "sub", "sup", "br", "hr", "figure", "figcaption", "section", "article", "aside", "nav", "header", "footer", "main", "small",
    "big", "mark", "abbr", "cite", "q", "dfn", "kbd", "samp", "var", "del", "ins", "ruby", "rt", "rp", "rb", "time", "center", "font", "wbr", "bdi", "bdo", "details", "summary", "svg", "g", "image", "rect",
    "circle", "ellipse", "line", "polyline", "polygon", "path", "text", "tspan", "picture", "source",
];

const VACIAS: &[&str] = &["br", "hr", "img", "col", "wbr", "source", "image", "rect", "circle", "ellipse", "line", "polyline", "polygon", "path"];

const ATRIBUTOS: &[&str] = &[
    "id", "class", "href", "src", "alt", "title", "colspan", "rowspan", "lang", "dir", "width", "height", "viewbox", "preserveaspectratio", "start", "type", "value", "reversed", "headers", "scope",
    "datetime", "cite", "x", "y", "cx", "cy", "r", "rx", "ry", "x1", "y1", "x2", "y2", "points", "d", "fill", "stroke", "stroke-width", "transform", "align", "valign", "open", "span",
];

/// Qué hacer con un atributo que lleva una dirección (`href`, `src`) o un `id`:
/// `(etiqueta, atributo, valor)` → el valor nuevo, o `None` para quitarlo.
pub type Direcciones<'a> = dyn FnMut(&str, &str, &str) -> Option<String> + 'a;

fn descodificar(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut o = String::with_capacity(s.len());
    let mut resto = s;
    while let Some(i) = resto.find('&') {
        o.push_str(&resto[..i]);
        let t = &resto[i..];
        let fin = t.find(';').filter(|&f| f < 12);
        match fin {
            Some(f) => {
                let ent = &t[1..f];
                let c = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some('\u{a0}'),
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
                    _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
                    _ => None,
                };
                match c {
                    Some(c) => {
                        o.push(c);
                        resto = &t[f + 1..];
                    }
                    None => {
                        o.push('&');
                        resto = &t[1..];
                    }
                }
            }
            None => {
                o.push('&');
                resto = &t[1..];
            }
        }
    }
    o.push_str(resto);
    o
}

/// Los atributos de dentro de una etiqueta: `(nombre, valor)`.
fn atributos(s: &str) -> Vec<(String, Option<String>)> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut v = Vec::new();
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let ini = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' && b[i] != b'>' {
            i += 1;
        }
        if i == ini {
            i += 1;
            continue;
        }
        let nombre = s[ini..i].to_string();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let valor = if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let j = s[i + 1..].find(q as char).map(|k| i + 1 + k).unwrap_or(b.len());
                let val = &s[(i + 1).min(s.len())..j];
                i = j + 1;
                val
            } else {
                let j = s[i..].find(|c: char| c.is_ascii_whitespace() || c == '>').map(|k| i + k).unwrap_or(b.len());
                let val = &s[i..j];
                i = j;
                val
            };
            v.push((nombre, Some(descodificar(valor))));
        } else {
            v.push((nombre, None));
        }
    }
    v
}

/// El nombre local en minúsculas (`xhtml:p` → `p`, `svg:image` → `image`).
fn local(n: &str) -> String {
    n.rsplit(':').next().unwrap_or(n).to_ascii_lowercase()
}

/// Rehace un HTML con solo lo permitido. `direcciones` decide los `href` y `src`.
pub fn sanear(html: &str, direcciones: &mut Direcciones) -> String {
    let mut o = String::with_capacity(html.len());
    let mut i = 0;
    let b = html.as_bytes();
    let mut abiertas: Vec<String> = Vec::new();
    while i < b.len() {
        let Some(k) = html[i..].find('<') else {
            o.push_str(&html[i..]);
            break;
        };
        o.push_str(&html[i..i + k]);
        i += k;
        let t = &html[i..];
        if t.starts_with("<!--") {
            i += t.find("-->").map(|f| f + 3).unwrap_or(t.len());
            continue;
        }
        if t.starts_with("<![CDATA[") {
            let f = t.find("]]>").unwrap_or(t.len());
            escapar_en(&mut o, &t[9..f.max(9)]);
            i += (f + 3).min(t.len());
            continue;
        }
        if t.starts_with("<!") || t.starts_with("<?") {
            i += t.find('>').map(|f| f + 1).unwrap_or(t.len());
            continue;
        }
        let cierre = t.starts_with("</");
        let ini_nombre = if cierre { 2 } else { 1 };
        let nombre_fin = t[ini_nombre..].find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/').map(|f| f + ini_nombre).unwrap_or(t.len());
        let nombre_crudo = &t[ini_nombre..nombre_fin];
        if nombre_crudo.is_empty() || !nombre_crudo.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            o.push_str("&lt;");
            i += 1;
            continue;
        }
        // El final de la etiqueta, saltando lo que va entre comillas.
        let mut j = nombre_fin;
        let tb = t.as_bytes();
        let mut q: Option<u8> = None;
        while j < tb.len() {
            match (q, tb[j]) {
                (None, b'"' | b'\'') => q = Some(tb[j]),
                (Some(c), x) if c == x => q = None,
                (None, b'>') => break,
                _ => {}
            }
            j += 1;
        }
        let etiqueta = &t[..j.min(t.len())];
        i += (j + 1).min(t.len());
        let nombre = local(nombre_crudo);
        if cierre {
            if PERMITIDAS.contains(&nombre.as_str()) && !VACIAS.contains(&nombre.as_str()) {
                if let Some(p) = abiertas.iter().rposition(|x| *x == nombre) {
                    while abiertas.len() > p {
                        let x = abiertas.pop().unwrap();
                        o.push_str("</");
                        o.push_str(&x);
                        o.push('>');
                    }
                }
            }
            continue;
        }
        let auto = etiqueta.trim_end().ends_with('/');
        if FUERA_CON_TODO.contains(&nombre.as_str()) {
            if !auto {
                // Hasta su cierre (sin anidar: un `<script>` no anida).
                let resto = &html[i..];
                let bajo = resto.to_ascii_lowercase();
                let buscado = format!("</{}", nombre_crudo.to_ascii_lowercase());
                let alt = format!("</{nombre}");
                let f = bajo.find(&buscado).or_else(|| bajo.find(&alt));
                match f {
                    Some(f) => i += f + resto[f..].find('>').map(|x| x + 1).unwrap_or(resto.len() - f),
                    None => i = b.len(),
                }
            }
            continue;
        }
        if !PERMITIDAS.contains(&nombre.as_str()) {
            continue;
        }
        o.push('<');
        o.push_str(&nombre);
        for (a, v) in atributos(&etiqueta[nombre_fin..]) {
            let an = a.to_ascii_lowercase();
            let al = local(&an);
            if al.starts_with("on") || !ATRIBUTOS.contains(&al.as_str()) {
                continue;
            }
            let Some(v) = v else {
                o.push(' ');
                o.push_str(&al);
                continue;
            };
            let v = if al == "href" || al == "src" || al == "id" {
                match direcciones(&nombre, &al, &v) {
                    Some(n) => n,
                    None => continue,
                }
            } else if v.to_ascii_lowercase().contains("javascript:") || v.contains("url(") && !v.contains("url(#") {
                continue;
            } else {
                v
            };
            o.push(' ');
            o.push_str(&al);
            o.push_str("=\"");
            escapar_en(&mut o, &v);
            o.push('"');
        }
        o.push('>');
        if VACIAS.contains(&nombre.as_str()) {
            continue;
        }
        if auto {
            o.push_str("</");
            o.push_str(&nombre);
            o.push('>');
        } else {
            abiertas.push(nombre);
        }
    }
    while let Some(x) = abiertas.pop() {
        o.push_str("</");
        o.push_str(&x);
        o.push('>');
    }
    o
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn s(h: &str) -> String {
        sanear(h, &mut |_, _, v| crate::comun::enlace_seguro(v).then(|| v.to_string()))
    }

    #[test]
    fn fuera_los_guiones() {
        assert_eq!(s("<p onclick=\"x()\" style=\"color:red\">hola<script>alert('<p>')</script></p>"), "<p>hola</p>");
        assert_eq!(s("<a href=\"javascript:alert(1)\">x</a>"), "<a>x</a>");
        assert_eq!(s("<A HREF='https://a.b/?x=1&amp;y=2'>x</A>"), "<a href=\"https://a.b/?x=1&amp;y=2\">x</a>");
        assert_eq!(s("<iframe src=x></iframe><b>ok</b>"), "<b>ok</b>");
        assert_eq!(s("<blink>raro</blink>"), "raro");
        assert_eq!(s("<a id=\"n1\"/>tras"), "<a id=\"n1\"></a>tras");
        assert_eq!(s("<!-- c --><br/><img src=\"a.png\" onerror=\"x\">"), "<br><img src=\"a.png\">");
        assert_eq!(s("<div><p>sin cerrar"), "<div><p>sin cerrar</p></div>");
        assert_eq!(s("<scr<script>x</script>ipt>alert(1)</script>"), "xipt>alert(1)");
    }
}
