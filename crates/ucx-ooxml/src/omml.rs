//! **Fórmulas de Word (OMML)**: el árbol de [`Formula`] como `m:oMath` (Office Math Markup
//! Language, ECMA-376 parte 1, §22.1). Word las edita como ecuaciones de verdad y LibreOffice
//! las importa como objetos de fórmula.
//!
//! Cada letra va en un `m:r` con la letra «Cambria Math» y el tamaño del original (`w:sz`); los
//! índices los encoge Word solo. Las variables van en cursiva matemática (lo normal en `m:r`),
//! las palabras rectas («softmax») como texto normal (`m:nor`) y los números y signos en recta
//! (`m:sty p`).

use std::fmt::Write;

use ucx_modelo::Formula;

use crate::esc;

/// El espacio de nombres de OMML (va declarado en `w:document`).
pub const NS_M: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";

/// El contenido de un `m:oMath` (sin el elemento) para una fórmula aparte con letra de `tam`
/// puntos.
pub fn omml(f: &Formula, tam: f32) -> String {
    contenido(f, tam, false)
}

fn contenido(f: &Formula, tam: f32, en_linea: bool) -> String {
    let mut o = String::new();
    let rpr = format!(r#"<w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/><w:sz w:val="{0}"/><w:szCs w:val="{0}"/></w:rPr>"#, (tam * 2.0).round().max(2.0) as i32);
    escribir(f, &rpr, en_linea, &mut o);
    signos_en_el_borde(&o)
}

const RECTO: &str = r#"<m:rPr><m:sty m:val="p"/></m:rPr>"#;
const NORMAL: &str = "<m:rPr><m:nor/></m:rPr>";

/// LibreOffice exige dos lados a `=`, `<`, `>`, `/` y (detrás) `+`: si la fórmula, o una de sus
/// partes, empieza o acaba en uno («= 64», «x +»), pinta un «¿» donde falta el otro. En ese sitio
/// van como texto normal, que en Word se ve igual.
fn signos_en_el_borde(xml: &str) -> String {
    let abre = ["<m:e>", "<m:num>", "<m:den>", "<m:sub>", "<m:sup>", "<m:deg>"];
    let cierra = ["</m:e>", "</m:num>", "</m:den>", "</m:sub>", "</m:sup>", "</m:deg>"];
    let mut o = String::with_capacity(xml.len() + 64);
    let mut resto = xml;
    while let Some(i) = resto.find("<m:r>") {
        o.push_str(&resto[..i]);
        let fin = resto[i..].find("</m:r>").map_or(resto.len(), |j| i + j + "</m:r>".len());
        let run = &resto[i..fin];
        resto = &resto[fin..];
        let partes = run.strip_prefix("<m:r>").and_then(|x| x.strip_prefix(RECTO)).and_then(|x| x.strip_suffix("</m:t></m:r>")).and_then(|x| x.split_once(r#"<m:t xml:space="preserve">"#));
        let Some((rpr, texto)) = partes else {
            o.push_str(run);
            continue;
        };
        let mut texto = texto;
        let mut trozo = |mpr: &str, t: &str| {
            if !t.is_empty() {
                let _ = write!(o, r#"<m:r>{mpr}{rpr}<m:t xml:space="preserve">{t}</m:t></m:r>"#);
            }
        };
        let previo = &xml[..xml.len() - resto.len() - run.len()];
        if previo.is_empty() || abre.iter().any(|a| previo.ends_with(a)) {
            if let Some(g) = ["=", "&lt;", "&gt;", "/"].into_iter().find(|g| texto.starts_with(g)) {
                trozo(NORMAL, g);
                texto = &texto[g.len()..];
            }
        }
        let ultimo = resto.is_empty() || cierra.iter().any(|c| resto.starts_with(c));
        match ["=", "&lt;", "&gt;", "/", "+"].into_iter().find(|g| ultimo && texto.ends_with(g)) {
            Some(g) => {
                trozo(RECTO, &texto[..texto.len() - g.len()]);
                trozo(NORMAL, g);
            }
            None => trozo(RECTO, texto),
        }
    }
    o.push_str(resto);
    o
}

/// La fórmula en línea, dentro de un párrafo: `<m:oMath>…</m:oMath>`. Como en el texto de
/// LaTeX, las fracciones van en una línea (`1/√d_k`, que no cambia el alto del renglón) y los
/// límites de los operadores a la derecha.
pub fn omath(f: &Formula, tam: f32) -> String {
    format!("<m:oMath>{}</m:oMath>", contenido(f, tam, true))
}

fn escribir(f: &Formula, rpr: &str, en_linea: bool, o: &mut String) {
    let e = |f: &Formula, o: &mut String| {
        o.push_str("<m:e>");
        escribir(f, rpr, en_linea, o);
        o.push_str("</m:e>");
    };
    let parte = |etq: &str, f: &Formula, o: &mut String| {
        let _ = write!(o, "<m:{etq}>");
        escribir(f, rpr, en_linea, o);
        let _ = write!(o, "</m:{etq}>");
    };
    match f {
        Formula::Fila(v) => v.iter().for_each(|x| escribir(x, rpr, en_linea, o)),
        Formula::Texto { s, italica } => run(s, *italica, rpr, o),
        Formula::Sub { base, sub } => {
            o.push_str("<m:sSub>");
            e(base, o);
            parte("sub", sub, o);
            o.push_str("</m:sSub>");
        }
        Formula::Sup { base, sup } => {
            o.push_str("<m:sSup>");
            e(base, o);
            parte("sup", sup, o);
            o.push_str("</m:sSup>");
        }
        Formula::SubSup { base, sub, sup } => {
            o.push_str("<m:sSubSup>");
            e(base, o);
            parte("sub", sub, o);
            parte("sup", sup, o);
            o.push_str("</m:sSubSup>");
        }
        Formula::Fraccion { num, den } => {
            o.push_str("<m:f>");
            if en_linea {
                o.push_str(r#"<m:fPr><m:type m:val="lin"/></m:fPr>"#);
            }
            parte("num", num, o);
            parte("den", den, o);
            o.push_str("</m:f>");
        }
        Formula::Raiz { radicando, indice } => {
            o.push_str("<m:rad>");
            match indice {
                Some(i) => parte("deg", i, o),
                None => o.push_str(r#"<m:radPr><m:degHide m:val="1"/></m:radPr><m:deg/>"#),
            }
            e(radicando, o);
            o.push_str("</m:rad>");
        }
        Formula::Delimitado { abre, cierra, contenido } => {
            o.push_str("<m:d>");
            if abre != "(" || cierra != ")" {
                let _ = write!(o, r#"<m:dPr><m:begChr m:val="{}"/><m:endChr m:val="{}"/></m:dPr>"#, esc(abre), esc(cierra));
            }
            e(contenido, o);
            o.push_str("</m:d>");
        }
        Formula::Operador { op, bajo, sobre, cuerpo } if en_linea => {
            // En línea, el signo con índices (no crece ni sube el renglón).
            let signo = Formula::texto_recto(op);
            let base = Box::new(signo);
            let con = match (bajo.clone(), sobre.clone()) {
                (Some(sub), Some(sup)) => Formula::SubSup { base, sub, sup },
                (Some(sub), None) => Formula::Sub { base, sub },
                (None, Some(sup)) => Formula::Sup { base, sup },
                (None, None) => *base,
            };
            escribir(&con, rpr, en_linea, o);
            escribir(cuerpo, rpr, en_linea, o);
        }
        Formula::Operador { op, bajo, sobre, cuerpo } => {
            // Las integrales llevan los límites a la derecha; las sumas, encima y debajo.
            let integral = op.chars().next().is_some_and(|c| matches!(c, '∫' | '∬' | '∭' | '∮'));
            let _ = write!(o, r#"<m:nary><m:naryPr><m:chr m:val="{}"/><m:limLoc m:val="{}"/>"#, esc(op), if integral { "subSup" } else { "undOvr" });
            if bajo.is_none() {
                o.push_str(r#"<m:subHide m:val="1"/>"#);
            }
            if sobre.is_none() {
                o.push_str(r#"<m:supHide m:val="1"/>"#);
            }
            o.push_str("</m:naryPr>");
            let vacio = Formula::Fila(Vec::new());
            parte("sub", bajo.as_deref().unwrap_or(&vacio), o);
            parte("sup", sobre.as_deref().unwrap_or(&vacio), o);
            e(cuerpo, o);
            o.push_str("</m:nary>");
        }
        Formula::Matriz { filas } => {
            o.push_str("<m:m>");
            for f in filas {
                o.push_str("<m:mr>");
                for c in f {
                    e(c, o);
                }
                o.push_str("</m:mr>");
            }
            o.push_str("</m:m>");
        }
    }
}

/// Lo que mide más o menos una fórmula en línea tal como se escribe (las fracciones en una
/// línea), en puntos, con letra de `tam` puntos: medio cuadratín por carácter y los índices a
/// un 70 %.
pub fn ancho_en_linea(f: &Formula, tam: f32) -> f32 {
    let indice = 0.7 * tam;
    match f {
        Formula::Fila(v) => v.iter().map(|x| ancho_en_linea(x, tam)).sum(),
        // (Los signos de relación llevan aire a los lados.)
        Formula::Texto { s, .. } => s.chars().map(|c| if "=<>≤≥≈≠∈→←|∣+−±×·".contains(c) { 1.0 } else if "()[]{}".contains(c) { 0.6 } else { 0.55 }).sum::<f32>() * tam,
        Formula::Sub { base, sub } => ancho_en_linea(base, tam) + ancho_en_linea(sub, indice),
        Formula::Sup { base, sup } => ancho_en_linea(base, tam) + ancho_en_linea(sup, indice),
        Formula::SubSup { base, sub, sup } => ancho_en_linea(base, tam) + ancho_en_linea(sub, indice).max(ancho_en_linea(sup, indice)),
        Formula::Fraccion { num, den } => ancho_en_linea(num, tam) + 0.5 * tam + ancho_en_linea(den, tam),
        Formula::Raiz { radicando, indice: i } => 0.8 * tam + ancho_en_linea(radicando, tam) + i.as_ref().map_or(0.0, |i| ancho_en_linea(i, indice)),
        Formula::Delimitado { contenido, .. } => tam + ancho_en_linea(contenido, tam),
        Formula::Operador { bajo, sobre, cuerpo, .. } => {
            tam + bajo.as_ref().map_or(0.0, |b| ancho_en_linea(b, indice)).max(sobre.as_ref().map_or(0.0, |s| ancho_en_linea(s, indice))) + ancho_en_linea(cuerpo, tam)
        }
        Formula::Matriz { filas } => filas.iter().map(|f| f.iter().map(|c| ancho_en_linea(c, tam) + 0.5 * tam).sum::<f32>()).fold(0.0, f32::max) + tam,
    }
}

fn run(s: &str, italica: bool, rpr: &str, o: &mut String) {
    if s.is_empty() {
        return;
    }
    if italica {
        let _ = write!(o, r#"<m:r>{rpr}<m:t xml:space="preserve">{}</m:t></m:r>"#, esc(s));
        return;
    }
    // Recto: las palabras y los espacios como texto normal (`m:nor`, recto y con sus espacios en
    // Word y en LibreOffice); los signos, números y letras sueltas, recto matemático (`m:sty p`).
    let mut trozos: Vec<(bool, String)> = Vec::new();
    for c in s.chars() {
        // La barra, como signo matemático: LibreOffice lee `|` como «o» y pinta «∨» (P(y∨x)).
        let c = if c == '|' { '∣' } else { c };
        // (Y los de su lenguaje de fórmulas, como texto: `a&b` saldría «a∧b», y `#` o `_`, nada.)
        let literal = matches!(c, '&' | '#' | '\\' | '_' | '^' | '"' | '~');
        let normal = c.is_alphabetic() || c == ' ' || literal;
        match trozos.last_mut() {
            Some((n, t)) if *n == normal => t.push(c),
            _ => trozos.push((normal, c.to_string())),
        }
    }
    for (normal, t) in trozos {
        let mpr = if normal && (t.chars().filter(|c| c.is_alphabetic()).count() > 1 || t.trim().is_empty() || t.chars().any(|c| !c.is_alphabetic() && c != ' ')) {
            NORMAL
        } else {
            RECTO
        };
        let _ = write!(o, r#"<m:r>{mpr}{rpr}<m:t xml:space="preserve">{}</m:t></m:r>"#, esc(&t));
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn fraccion_raiz_e_indices() {
        let f = Formula::Fila(vec![
            Formula::texto_recto("softmax"),
            Formula::Delimitado {
                abre: "(".into(),
                cierra: ")".into(),
                contenido: Box::new(Formula::Fraccion {
                    num: Box::new(Formula::Sup { base: Box::new(Formula::variable("K")), sup: Box::new(Formula::variable("T")) }),
                    den: Box::new(Formula::Raiz { radicando: Box::new(Formula::Sub { base: Box::new(Formula::variable("d")), sub: Box::new(Formula::variable("k")) }), indice: None }),
                }),
            },
        ]);
        let x = omml(&f, 10.0);
        assert!(x.starts_with(r#"<m:r><m:rPr><m:nor/></m:rPr><w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/><w:sz w:val="20"/>"#), "{x}");
        assert!(x.contains("<m:d><m:e><m:f><m:num><m:sSup><m:e><m:r>"));
        assert!(x.contains(r#"<m:den><m:rad><m:radPr><m:degHide m:val="1"/></m:radPr><m:deg/><m:e><m:sSub>"#));
        // Bien anidado: tantas aperturas como cierres.
        for etq in ["m:d", "m:f", "m:e", "m:r", "m:rad", "m:sSub", "m:sSup", "m:num", "m:den"] {
            assert_eq!(x.matches(&format!("<{etq}>")).count() + x.matches(&format!("<{etq} ")).count(), x.matches(&format!("</{etq}>")).count(), "{etq}");
        }
    }

    #[test]
    fn los_signos_del_borde_van_como_texto() {
        // «y = » y «|» sueltos: LibreOffice pintaría «y = ¿» y «∨».
        let x = omml(&Formula::Fila(vec![Formula::variable("y"), Formula::texto_recto("=")]), 10.0);
        assert!(x.ends_with(r#"<m:t xml:space="preserve">=</m:t></m:r>"#) && x.contains("<m:nor/>"), "{x}");
        let x = omml(&Formula::Fila(vec![Formula::variable("y"), Formula::texto_recto("="), Formula::variable("x")]), 10.0);
        assert!(!x.contains("<m:nor/>"), "{x}");
        let x = omml(&Formula::texto_recto("=2"), 10.0);
        assert!(x.contains(">=</m:t>") && x.contains(">2</m:t>"), "{x}");
        let x = omml(&Formula::Fila(vec![Formula::variable("y"), Formula::texto_recto("|"), Formula::variable("x")]), 10.0);
        assert!(x.contains('∣') && !x.contains('|'), "{x}");
    }

    #[test]
    fn suma_con_limites_y_escapes() {
        let f = Formula::Operador { op: "∑".into(), bajo: Some(Box::new(Formula::texto_recto("i<1"))), sobre: None, cuerpo: Box::new(Formula::variable("x")) };
        let x = omml(&f, 9.0);
        assert!(x.starts_with(r#"<m:nary><m:naryPr><m:chr m:val="∑"/><m:limLoc m:val="undOvr"/><m:supHide m:val="1"/></m:naryPr><m:sub>"#), "{x}");
        assert!(x.contains("i</m:t>") && x.contains("&lt;1") && x.contains(r#"<w:sz w:val="18"/>"#) && x.contains("<m:sup></m:sup><m:e>"));
        // En línea: el signo con índices y las fracciones en una línea.
        assert!(omath(&f, 9.0).starts_with(r#"<m:oMath><m:sSub><m:e><m:r><m:rPr><m:sty m:val="p"/></m:rPr>"#));
        let fr = Formula::Fraccion { num: Box::new(Formula::texto_recto("1")), den: Box::new(Formula::variable("n")) };
        assert!(omath(&fr, 10.0).starts_with(r#"<m:oMath><m:f><m:fPr><m:type m:val="lin"/></m:fPr><m:num>"#));
        assert!(omml(&fr, 10.0).starts_with("<m:f><m:num>"));
    }

    #[test]
    fn palabras_rectas_aparte_de_los_signos() {
        let x = omml(&Formula::texto_recto("Attention("), 10.0);
        assert!(x.contains(r#"<m:r><m:rPr><m:nor/></m:rPr>"#) && x.contains(">Attention</m:t>"));
        assert!(x.contains(r#"<m:rPr><m:sty m:val="p"/></m:rPr>"#) && x.contains(">(</m:t>"));
    }
}
