//! **OpenDocument de hoja de cálculo (`.ods`) a Excel**: valores con su tipo (número,
//! porcentaje, moneda, fecha, hora, lógico, texto), fórmulas (de OpenFormula a Excel, con su
//! valor calculado), formatos de número, celdas combinadas, anchos y altos, y el estilo de cada
//! celda (letra, colores, bordes, alineación). Lo escribe `ucx_ooxml::libro_a_xlsx`.

use std::collections::HashMap;

use pixpin_office::pagina::Color;
use roxmltree::Node;
use ucx_ooxml::{
    CeldaXlsx, EstiloBorde, EstiloXlsx, HojaXlsx, HorizontalXlsx, Libro, LineaXlsx, ValorXlsx,
    VerticalXlsx, ancho_de_puntos,
};

use crate::odf::*;
use crate::zipw::Paquete;

const MAX_FILAS: u32 = 1_048_576;
const MAX_COLS: u32 = 16_384;
/// Cuántas celdas como mucho en todo el libro.
const MAX_CELDAS: usize = 5_000_000;

fn color(c: crate::modelo::Rgb) -> Color {
    Color::rgb(c[0], c[1], c[2])
}

/// Un estilo de datos ODF (`number:*-style`) a un código de formato de Excel.
fn formato_de(n: Node, est: &Estilos, prof: u32) -> Option<String> {
    let mut o = String::new();
    let tipo = n.tag_name().name();
    for c in n.children().filter(|c| c.is_element()) {
        let largo = at(c, NS_NUMBER, "style") == Some("long");
        match c.tag_name().name() {
            "number" => {
                let dec = at(c, NS_NUMBER, "decimal-places")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(0)
                    .min(30);
                let min_dec = at(c, NS_NUMBER, "min-decimal-places")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(dec)
                    .min(dec);
                let ent = at(c, NS_NUMBER, "min-integer-digits")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1)
                    .min(30);
                let miles = at(c, NS_NUMBER, "grouping") == Some("true");
                let mut e = if miles {
                    if ent <= 1 {
                        "#,##0".to_string()
                    } else {
                        format!("#,{}", "0".repeat(ent))
                    }
                } else {
                    "0".repeat(ent.max(1))
                };
                if ent == 0 {
                    e = if miles { "#,###".into() } else { "#".into() };
                }
                o.push_str(&e);
                if dec > 0 {
                    o.push('.');
                    o.push_str(&"0".repeat(min_dec));
                    o.push_str(&"#".repeat(dec - min_dec));
                }
            }
            "scientific-number" => {
                let dec = at(c, NS_NUMBER, "decimal-places")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(2)
                    .min(30);
                o.push_str(&format!("0.{}E+00", "0".repeat(dec)));
            }
            "fraction" => o.push_str("# ?/?"),
            "text" => {
                let t = c.text().unwrap_or("");
                if !t.is_empty() {
                    if tipo == "percentage-style" && t.trim() == "%" {
                        o.push('%');
                    } else if t.chars().all(|ch| " -/.,:()".contains(ch)) {
                        o.push_str(t);
                    } else {
                        o.push('"');
                        o.push_str(&t.replace('"', ""));
                        o.push('"');
                    }
                }
            }
            "currency-symbol" => {
                let s = c.text().unwrap_or("$");
                o.push_str(&format!("[${s}]"));
            }
            "day" => o.push_str(if largo { "dd" } else { "d" }),
            "month" => o.push_str(if at(c, NS_NUMBER, "textual") == Some("true") {
                if largo { "mmmm" } else { "mmm" }
            } else if largo {
                "mm"
            } else {
                "m"
            }),
            "year" => o.push_str(if largo { "yyyy" } else { "yy" }),
            "day-of-week" => o.push_str(if largo { "dddd" } else { "ddd" }),
            "hours" => o.push_str(if largo { "hh" } else { "h" }),
            "minutes" => o.push_str(if largo { "mm" } else { "m" }),
            "seconds" => {
                o.push_str(if largo { "ss" } else { "s" });
                let dec = at(c, NS_NUMBER, "decimal-places")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(0)
                    .min(6);
                if dec > 0 {
                    o.push('.');
                    o.push_str(&"0".repeat(dec));
                }
            }
            "am-pm" => o.push_str("AM/PM"),
            "text-content" => o.push('@'),
            "fill-character" => {}
            _ => {}
        }
    }
    if tipo == "percentage-style" && !o.contains('%') {
        o.push('%');
    }
    // Mapas condicionales (negativos en rojo...): la parte positiva primero.
    if prof < 3 {
        for m in n.children().filter(|c| es(*c, NS_STYLE, "map")) {
            if let Some(otro) = at(m, NS_STYLE, "apply-style-name").and_then(|s| est.numeros.get(s))
                && let Some(f) = formato_de(*otro, est, prof + 1)
            {
                let cond = at(m, NS_STYLE, "condition").unwrap_or("");
                if cond.contains(">=0") || cond.contains(">0") {
                    let color_rojo = n
                        .children()
                        .find(|c| es(*c, NS_STYLE, "text-properties"))
                        .and_then(|t| at(t, NS_FO, "color"))
                        == Some("#ff0000");
                    let neg = if color_rojo {
                        format!("[RED]-{o}")
                    } else {
                        format!("-{o}")
                    };
                    return Some(format!("{f};{neg}"));
                }
            }
        }
    }
    if o.is_empty() {
        return None;
    }
    Some(o)
}

/// Una fórmula de OpenFormula (`of:=SUMA([.A1:.B2])`) a Excel (`SUM(A1:B2)`).
pub(crate) fn formula(f: &str) -> String {
    let f = f.trim();
    let f = f
        .strip_prefix("of:")
        .or_else(|| f.strip_prefix("oooc:"))
        .or_else(|| f.strip_prefix("msoxl:"))
        .unwrap_or(f);
    let f = f.strip_prefix('=').unwrap_or(f);
    let mut o = String::with_capacity(f.len());
    let mut chars = f.chars().peekable();
    let mut en_texto = false;
    while let Some(c) = chars.next() {
        if c == '"' {
            en_texto = !en_texto;
            o.push(c);
            continue;
        }
        if en_texto {
            o.push(c);
            continue;
        }
        match c {
            '[' => {
                // Referencia: [.A1], [.A1:.B2], [$Hoja.A1], ['Hoja 1'.A1:.B2]
                let mut r = String::new();
                for d in chars.by_ref() {
                    if d == ']' {
                        break;
                    }
                    r.push(d);
                }
                let partes: Vec<String> = r
                    .split(':')
                    .map(|p| {
                        let p = p.trim();
                        match p.rfind('.') {
                            Some(i) if i > 0 => {
                                let hoja = p[..i].trim_start_matches('$');
                                let hoja = if hoja.starts_with('\'')
                                    || hoja.chars().all(|c| c.is_alphanumeric() || c == '_')
                                {
                                    hoja.to_string()
                                } else {
                                    format!("'{hoja}'")
                                };
                                format!("{hoja}!{}", &p[i + 1..])
                            }
                            Some(_) => p[1..].to_string(),
                            None => p.to_string(),
                        }
                    })
                    .collect();
                o.push_str(&partes.join(":"));
            }
            ';' => o.push(','),
            c => o.push(c),
        }
    }
    o
}

struct EstiloCelda {
    estilo: EstiloXlsx,
    /// Tiene algo visible aunque esté vacía (fondo o bordes).
    visible: bool,
}

fn estilo_celda(
    nombre: Option<&str>,
    est: &Estilos,
    cache: &mut HashMap<String, std::rc::Rc<EstiloCelda>>,
) -> std::rc::Rc<EstiloCelda> {
    let clave = nombre.unwrap_or("Default").to_string();
    if let Some(e) = cache.get(&clave) {
        return e.clone();
    }
    let cadena = est.cadena("table-cell", Some(&clave));
    let mut e = EstiloXlsx::default();
    let mut car = crate::modelo::EstiloCar::default();
    let mut visible = false;
    let mut datos: Option<&str> = None;
    for n in &cadena {
        if let Some(d) = at(*n, NS_STYLE, "data-style-name") {
            datos = Some(d);
        }
        if let Some(t) = hijo(*n, NS_STYLE, "text-properties") {
            est.texto(t, &mut car);
        }
        if let Some(p) = hijo(*n, NS_STYLE, "paragraph-properties")
            && let Some(a) = at(p, NS_FO, "text-align")
        {
            e.alineacion = match a {
                "center" => HorizontalXlsx::Centro,
                "end" | "right" => HorizontalXlsx::Derecha,
                "justify" => HorizontalXlsx::Justificada,
                "start" | "left" => HorizontalXlsx::Izquierda,
                _ => e.alineacion,
            };
        }
        if let Some(p) = hijo(*n, NS_STYLE, "table-cell-properties") {
            if let Some(c) = at(p, NS_FO, "background-color") {
                e.fondo = crate::odf::color(c).map(color);
            }
            let linea = |v: &str| {
                borde(v).filter(|b| b.grosor > 0.0).map(|b| LineaXlsx {
                    estilo: match b.tipo {
                        crate::modelo::TipoLinea::Doble => EstiloBorde::Doble,
                        crate::modelo::TipoLinea::Punteada => EstiloBorde::Punteado,
                        crate::modelo::TipoLinea::Discontinua => EstiloBorde::Discontinuo,
                        _ => EstiloBorde::de_grosor(b.grosor),
                    },
                    color: color(b.color),
                })
            };
            if let Some(v) = at(p, NS_FO, "border") {
                let l = linea(v);
                e.borde = [l; 4];
            }
            // Orden de EstiloXlsx: arriba, derecha, abajo, izquierda.
            for (i, lado) in ["border-top", "border-right", "border-bottom", "border-left"]
                .iter()
                .enumerate()
            {
                if let Some(v) = at(p, NS_FO, lado) {
                    e.borde[i] = linea(v);
                }
            }
            if let Some(v) = at(p, NS_STYLE, "vertical-align") {
                e.vertical = match v {
                    "top" => VerticalXlsx::Arriba,
                    "middle" => VerticalXlsx::Centro,
                    _ => VerticalXlsx::Abajo,
                };
            }
            if let Some(v) = at(p, NS_FO, "wrap-option") {
                e.ajustar = v == "wrap";
            }
            if let Some(v) = at(p, NS_STYLE, "rotation-angle")
                .and_then(|v| v.trim_end_matches("deg").parse::<f32>().ok())
            {
                let g = v.rem_euclid(360.0) as u16;
                e.giro = if g <= 90 {
                    g
                } else if g >= 270 {
                    90 + (360 - g)
                } else {
                    0
                };
            }
        }
    }
    e.negrita = car.negrita.unwrap_or(false);
    e.cursiva = car.cursiva.unwrap_or(false);
    e.subrayado = car.subrayado.unwrap_or(false);
    e.tachado = car.tachado.unwrap_or(false);
    e.tam = car.tam;
    e.color = car.color.map(color);
    e.familia = car.fuente;
    if let Some(d) = datos.and_then(|d| est.numeros.get(d)) {
        e.formato_numero = formato_de(*d, est, 0);
    }
    visible |= e.fondo.is_some() || e.borde.iter().any(|b| b.is_some());
    let r = std::rc::Rc::new(EstiloCelda { estilo: e, visible });
    cache.insert(clave, r.clone());
    r
}

/// Días desde el 30/12/1899 (la serie de Excel) de una fecha ISO (`2024-03-15T10:30:00`).
fn serie(v: &str) -> Option<f64> {
    let (fecha, hora) = v.split_once('T').unwrap_or((v, ""));
    let mut p = fecha.split('-');
    let y: i64 = p.next()?.parse().ok()?;
    let m: u32 = p.next()?.parse().ok()?;
    let d: u32 = p.next()?.parse().ok()?;
    let mut s = ucx_ooxml::xlsx::serie_de_fecha(y, m, d)?;
    if !hora.is_empty() {
        let h: Vec<f64> = hora
            .trim_end_matches('Z')
            .split(':')
            .filter_map(|x| x.parse().ok())
            .collect();
        s += ((h.first().copied().unwrap_or(0.0) * 3600.0
            + h.get(1).copied().unwrap_or(0.0) * 60.0
            + h.get(2).copied().unwrap_or(0.0))
            / 86400.0)
            .clamp(0.0, 1.0);
    }
    Some(s)
}

/// Una duración ISO (`PT10H30M00S`) en días.
fn duracion(v: &str) -> Option<f64> {
    let neg = v.starts_with('-');
    let r = v.trim_start_matches('-').strip_prefix('P')?;
    let (dias, t) = r.split_once('T').unwrap_or((r, ""));
    let mut total = 0.0;
    if let Some(d) = dias.strip_suffix('D') {
        total += d.parse::<f64>().ok()? * 86400.0;
    }
    let mut num = String::new();
    for c in t.chars() {
        match c {
            'H' => {
                total += num.parse::<f64>().ok()? * 3600.0;
                num.clear();
            }
            'M' => {
                total += num.parse::<f64>().ok()? * 60.0;
                num.clear();
            }
            'S' => {
                total += num.parse::<f64>().ok()?;
                num.clear();
            }
            c => num.push(c),
        }
    }
    let d = total / 86400.0;
    Some(if neg { -d } else { d })
}

fn texto_celda(c: Node) -> String {
    let mut o = String::new();
    for (i, p) in c.children().filter(|p| es(*p, NS_TEXT, "p")).enumerate() {
        if i > 0 {
            o.push('\n');
        }
        fn rec(n: Node, o: &mut String, prof: u32) {
            if prof > 32 {
                return;
            }
            for c in n.children() {
                if c.is_text() {
                    o.push_str(c.text().unwrap_or(""));
                } else if es(c, NS_TEXT, "s") {
                    let k = at(c, NS_TEXT, "c")
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(1)
                        .min(256);
                    o.push_str(&" ".repeat(k));
                } else if es(c, NS_TEXT, "tab") {
                    o.push('\t');
                } else if es(c, NS_TEXT, "line-break") {
                    o.push('\n');
                } else if c.is_element() && c.tag_name().namespace() != Some(NS_OFFICE) {
                    rec(c, o, prof + 1);
                }
            }
        }
        rec(p, &mut o, 0);
    }
    o
}

pub fn ods_a_libro(bytes: &[u8]) -> Result<Libro, String> {
    let plano = bytes.trim_ascii_start().starts_with(b"<");
    let (contenido, estilos) = if plano {
        (String::from_utf8_lossy(bytes).into_owned(), String::new())
    } else {
        let mut z = Paquete::abrir(bytes)?;
        (
            z.texto("content.xml")
                .ok_or("al .ods le falta content.xml")?,
            z.texto("styles.xml").unwrap_or_default(),
        )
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
    let hoja_calc = dc
        .descendants()
        .find(|n| es(*n, NS_OFFICE, "spreadsheet"))
        .ok_or("el .ods no tiene hoja de cálculo")?;
    let mut libro = Libro::default();
    let mut cache: HashMap<String, std::rc::Rc<EstiloCelda>> = HashMap::new();
    let mut total = 0usize;
    for t in hoja_calc.children().filter(|n| es(*n, NS_TABLE, "table")) {
        let mut h = HojaXlsx {
            nombre: at(t, NS_TABLE, "name")
                .unwrap_or("Hoja")
                .chars()
                .filter(|c| !"[]:*?/\\".contains(*c))
                .take(31)
                .collect(),
            ..Default::default()
        };
        if h.nombre.is_empty() || libro.hojas.iter().any(|x| x.nombre == h.nombre) {
            h.nombre = format!("Hoja{}", libro.hojas.len() + 1);
        }
        h.oculta = est.propiedad(
            "table",
            at(t, NS_TABLE, "style-name"),
            "table-properties",
            NS_TABLE,
            "display",
        ) == Some("false");
        // Columnas (pueden ir en grupos).
        let mut cols: Vec<Node> = Vec::new();
        let mut filas: Vec<Node> = Vec::new();
        fn recoger<'a, 'i>(
            n: Node<'a, 'i>,
            cols: &mut Vec<Node<'a, 'i>>,
            filas: &mut Vec<Node<'a, 'i>>,
            prof: u32,
        ) {
            if prof > 8 {
                return;
            }
            for c in n
                .children()
                .filter(|c| c.is_element() && c.tag_name().namespace() == Some(NS_TABLE))
            {
                match c.tag_name().name() {
                    "table-column" => cols.push(c),
                    "table-row" => filas.push(c),
                    "table-columns"
                    | "table-header-columns"
                    | "table-column-group"
                    | "table-rows"
                    | "table-header-rows"
                    | "table-row-group" => recoger(c, cols, filas, prof + 1),
                    _ => {}
                }
            }
        }
        recoger(t, &mut cols, &mut filas, 0);
        let mut estilo_col: Vec<Option<&str>> = Vec::new();
        let mut c0 = 0u32;
        for c in &cols {
            let rep = at(*c, NS_TABLE, "number-columns-repeated")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(1)
                .clamp(1, MAX_COLS);
            let ancho = est
                .propiedad(
                    "table-column",
                    at(*c, NS_TABLE, "style-name"),
                    "table-column-properties",
                    NS_STYLE,
                    "column-width",
                )
                .and_then(medida);
            let def = at(*c, NS_TABLE, "default-cell-style-name");
            for k in 0..rep.min(1024) {
                if let Some(a) = ancho
                    && c0 + k < 1024
                {
                    h.anchos.push((c0 + k, ancho_de_puntos(a)));
                }
                if estilo_col.len() < 1024 {
                    estilo_col.push(def);
                }
            }
            c0 = c0.saturating_add(rep);
        }
        let mut fila = 0u32;
        for f in filas {
            let rep = at(f, NS_TABLE, "number-rows-repeated")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(1)
                .clamp(1, MAX_FILAS);
            let est_f = at(f, NS_TABLE, "style-name");
            let alto = est
                .propiedad(
                    "table-row",
                    est_f,
                    "table-row-properties",
                    NS_STYLE,
                    "row-height",
                )
                .and_then(medida);
            let def_f = at(f, NS_TABLE, "default-cell-style-name");
            let tiene_contenido = f
                .descendants()
                .any(|c| es(c, NS_TEXT, "p") || at(c, NS_OFFICE, "value-type").is_some());
            // Filas vacías repetidas muchas veces (el relleno del final): solo se cuentan.
            let rep_real = if !tiene_contenido && rep > 64 {
                0
            } else {
                rep.min(10_000)
            };
            for r in 0..rep_real {
                let fi = fila + r;
                if fi >= MAX_FILAS || total > MAX_CELDAS {
                    break;
                }
                if let Some(a) = alto {
                    h.altos.push((fi, a));
                }
                let mut col = 0u32;
                for c in f
                    .children()
                    .filter(|c| c.is_element() && c.tag_name().namespace() == Some(NS_TABLE))
                {
                    let nombre = c.tag_name().name();
                    if nombre != "table-cell" && nombre != "covered-table-cell" {
                        continue;
                    }
                    let rep_c = at(c, NS_TABLE, "number-columns-repeated")
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(1)
                        .clamp(1, MAX_COLS);
                    let tipo = at(c, NS_OFFICE, "value-type");
                    let tiene_texto = c.children().any(|x| es(x, NS_TEXT, "p"));
                    let est_explicito = at(c, NS_TABLE, "style-name");
                    let nombre_est = est_explicito
                        .or(def_f)
                        .or_else(|| estilo_col.get(col as usize).copied().flatten());
                    let e = estilo_celda(nombre_est, &est, &mut cache);
                    let vacia =
                        tipo.is_none() && !tiene_texto && at(c, NS_TABLE, "formula").is_none();
                    if vacia && (nombre == "covered-table-cell" || !e.visible || rep_c > 256) {
                        col = col.saturating_add(rep_c);
                        if col >= MAX_COLS {
                            break;
                        }
                        continue;
                    }
                    let texto = texto_celda(c);
                    let num = |a: &str| {
                        at(c, NS_OFFICE, a)
                            .and_then(|v| v.trim().parse::<f64>().ok())
                            .filter(|v| v.is_finite())
                    };
                    let valor = match tipo {
                        Some("float") | Some("percentage") | Some("currency") => num("value")
                            .map(ValorXlsx::Numero)
                            .unwrap_or(ValorXlsx::Texto(texto.clone())),
                        Some("date") => at(c, NS_OFFICE, "date-value")
                            .and_then(serie)
                            .map(ValorXlsx::Fecha)
                            .unwrap_or(ValorXlsx::Texto(texto.clone())),
                        Some("time") => at(c, NS_OFFICE, "time-value")
                            .and_then(duracion)
                            .map(ValorXlsx::Fecha)
                            .unwrap_or(ValorXlsx::Texto(texto.clone())),
                        Some("boolean") => {
                            ValorXlsx::Logico(at(c, NS_OFFICE, "boolean-value") == Some("true"))
                        }
                        Some(_) | None if texto.is_empty() => ValorXlsx::Vacio,
                        _ => {
                            if texto.starts_with('#') && texto.ends_with(['!', '?', 'A']) {
                                ValorXlsx::Error(texto.clone())
                            } else {
                                ValorXlsx::Texto(texto.clone())
                            }
                        }
                    };
                    let valor = match at(c, NS_TABLE, "formula") {
                        Some(fo) => {
                            let f2 = formula(fo);
                            match &valor {
                                ValorXlsx::Numero(v) | ValorXlsx::Fecha(v) => {
                                    ValorXlsx::Formula(f2, Some(*v))
                                }
                                ValorXlsx::Logico(b) => {
                                    ValorXlsx::Formula(f2, Some(if *b { 1.0 } else { 0.0 }))
                                }
                                ValorXlsx::Texto(t) => ValorXlsx::FormulaTexto(f2, t.clone()),
                                _ => ValorXlsx::Formula(f2, None),
                            }
                        }
                        None => valor,
                    };
                    let mut estilo = e.estilo.clone();
                    if estilo.formato_numero.is_none() {
                        estilo.formato_numero = match tipo {
                            Some("percentage") => Some("0.00%".into()),
                            Some("date") => Some(
                                if at(c, NS_OFFICE, "date-value").is_some_and(|v| v.contains('T')) {
                                    "dd/mm/yyyy hh:mm".into()
                                } else {
                                    "dd/mm/yyyy".into()
                                },
                            ),
                            Some("time") => Some("hh:mm:ss".into()),
                            _ => None,
                        };
                    }
                    if texto.contains('\n') {
                        estilo.ajustar = true;
                    }
                    let cs = at(c, NS_TABLE, "number-columns-spanned")
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(1)
                        .clamp(1, MAX_COLS);
                    let rs = at(c, NS_TABLE, "number-rows-spanned")
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(1)
                        .clamp(1, MAX_FILAS);
                    for k in 0..rep_c.min(1024) {
                        let ck = col + k;
                        if ck >= MAX_COLS {
                            break;
                        }
                        if (cs > 1 || rs > 1) && h.combinadas.len() < 100_000 {
                            h.combinadas.push((
                                fi,
                                ck,
                                (fi + rs - 1).min(MAX_FILAS - 1),
                                (ck + cs - 1).min(MAX_COLS - 1),
                            ));
                        }
                        total += 1;
                        h.celdas.push(CeldaXlsx {
                            fila: fi,
                            col: ck,
                            valor: valor.clone(),
                            estilo: estilo.clone(),
                        });
                    }
                    col = col.saturating_add(rep_c);
                    if col >= MAX_COLS {
                        break;
                    }
                }
            }
            fila = fila.saturating_add(rep);
        }
        // Anchos solo hasta la última columna usada (más alguna).
        let ult = h.celdas.iter().map(|c| c.col).max().unwrap_or(0) + 2;
        h.anchos.retain(|(c, _)| *c <= ult);
        libro.hojas.push(h);
    }
    if libro.hojas.is_empty() {
        libro.hojas.push(HojaXlsx {
            nombre: "Hoja1".into(),
            ..Default::default()
        });
    }
    Ok(libro)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn formulas() {
        assert_eq!(formula("of:=SUM([.B2:.B4])*2"), "SUM(B2:B4)*2");
        assert_eq!(
            formula("of:=IF([.A1]>0;\"a;b\";[$Hoja2.C3])"),
            "IF(A1>0,\"a;b\",Hoja2!C3)"
        );
        assert_eq!(formula("of:=['Mi hoja'.A1]"), "'Mi hoja'!A1");
    }

    #[test]
    fn fechas() {
        assert_eq!(serie("2023-03-15"), Some(45000.0));
        assert!((duracion("PT12H00M00S").unwrap() - 0.5).abs() < 1e-9);
    }
}
