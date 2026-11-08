//! CSV y texto plano como página.

use std::fmt::Write;

use crate::comun::{a_texto, escapar, escapar_en, pagina_web};

/// El separador de un CSV: el que sale el mismo número de veces (y alguna) en más líneas.
pub fn separador(texto: &str) -> char {
    let candidatos = [',', ';', '\t', '|'];
    let lineas: Vec<&str> = texto.lines().filter(|l| !l.trim().is_empty()).take(30).collect();
    let mut mejor = (',', 0usize, 0usize);
    for &c in &candidatos {
        let cuentas: Vec<usize> = lineas.iter().map(|l| contar_fuera_de_comillas(l, c)).collect();
        let Some(&primera) = cuentas.first() else { continue };
        if primera == 0 {
            continue;
        }
        let iguales = cuentas.iter().filter(|&&n| n == primera).count();
        let p = (iguales, primera);
        if p > (mejor.1, mejor.2) {
            mejor = (c, iguales, primera);
        }
    }
    mejor.0
}

fn contar_fuera_de_comillas(l: &str, c: char) -> usize {
    let mut dentro = false;
    let mut n = 0;
    for ch in l.chars() {
        if ch == '"' {
            dentro = !dentro;
        } else if ch == c && !dentro {
            n += 1;
        }
    }
    n
}

/// Las filas de un CSV (comillas dobles a lo RFC 4180, saltos de línea dentro de comillas).
pub fn leer_csv(texto: &str, sep: char) -> Vec<Vec<String>> {
    let mut filas = Vec::new();
    let mut fila = Vec::new();
    let mut campo = String::new();
    let mut dentro = false;
    let mut cs = texto.chars().peekable();
    while let Some(c) = cs.next() {
        if dentro {
            if c == '"' {
                if cs.peek() == Some(&'"') {
                    cs.next();
                    campo.push('"');
                } else {
                    dentro = false;
                }
            } else {
                campo.push(c);
            }
        } else if c == '"' && campo.is_empty() {
            dentro = true;
        } else if c == sep {
            fila.push(std::mem::take(&mut campo));
        } else if c == '\n' || c == '\r' {
            if c == '\r' && cs.peek() == Some(&'\n') {
                cs.next();
            }
            fila.push(std::mem::take(&mut campo));
            if !(fila.len() == 1 && fila[0].is_empty()) {
                filas.push(std::mem::take(&mut fila));
            } else {
                fila.clear();
            }
        } else {
            campo.push(c);
        }
    }
    if !campo.is_empty() || !fila.is_empty() {
        fila.push(campo);
        filas.push(fila);
    }
    filas
}

fn es_numero(s: &str) -> bool {
    let t = s.trim().trim_start_matches(['-', '+']).trim_end_matches('%').replace([' ', '\u{a0}'], "");
    let t = t.trim_start_matches(['$', '€', '£']);
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') && t.chars().any(|c| c.is_ascii_digit())
}

const ESTILO_CSV: &str = r#"
.csv-caja{padding:16px;max-width:100%}
.csv-caja h1{font-size:18px;margin:0 0 4px}
.csv-caja .datos{color:var(--suave);font-size:13px;margin-bottom:12px}
.csv{overflow:auto;max-height:calc(100vh - 110px);border:1px solid var(--filete);border-radius:8px;background:var(--papel)}
.csv table{border-collapse:separate;border-spacing:0;font-size:14px;font-variant-numeric:tabular-nums}
.csv th,.csv td{padding:5px 10px;border-bottom:1px solid var(--filete);border-right:1px solid var(--filete);white-space:pre-wrap;vertical-align:top;max-width:28em}
.csv thead th{position:sticky;top:0;background:var(--papel);box-shadow:inset 0 -2px 0 var(--filete);text-align:left;z-index:1}
.csv td.n{text-align:right}
.csv td.i,.csv th.i{color:var(--suave);text-align:right;position:sticky;left:0;background:var(--papel);font-size:12px}
.csv tbody tr:hover td{background:var(--codigo)}
@media print{.csv{max-height:none;overflow:visible}}
"#;

/// Un CSV (separador `,` `;` tabulador o `|`, adivinado) como tabla.
pub fn csv_a_html(bytes: &[u8], titulo: &str) -> String {
    let texto = a_texto(bytes);
    let sep = separador(&texto);
    let filas = leer_csv(&texto, sep);
    let nc = filas.iter().map(|f| f.len()).max().unwrap_or(0);
    // La primera fila es la cabecera si no tiene números y la segunda sí, o si no tiene vacíos.
    let cabecera = filas.len() > 1 && filas[0].iter().all(|c| !es_numero(c)) && filas[0].iter().filter(|c| !c.trim().is_empty()).count() * 2 >= filas[0].len();
    let mut o = String::with_capacity(texto.len() * 2 + 1024);
    let nombre_sep = match sep {
        '\t' => "tabulador",
        ';' => "punto y coma",
        '|' => "barra",
        _ => "coma",
    };
    let _ = write!(
        o,
        "<div class=\"csv-caja\"><h1>{}</h1><div class=\"datos\">{} filas · {} columnas · separado por {nombre_sep}</div><div class=\"csv\"><table>\n",
        escapar(if titulo.is_empty() { "Tabla" } else { titulo }),
        filas.len().saturating_sub(cabecera as usize),
        nc
    );
    let mut resto = &filas[..];
    if cabecera {
        o.push_str("<thead><tr><th class=\"i\">#</th>");
        for c in 0..nc {
            o.push_str("<th>");
            escapar_en(&mut o, filas[0].get(c).map(|s| s.as_str()).unwrap_or(""));
            o.push_str("</th>");
        }
        o.push_str("</tr></thead>\n");
        resto = &filas[1..];
    }
    o.push_str("<tbody>\n");
    for (i, f) in resto.iter().enumerate() {
        let _ = write!(o, "<tr><td class=\"i\">{}</td>", i + 1);
        for c in 0..nc {
            let v = f.get(c).map(|s| s.as_str()).unwrap_or("");
            o.push_str(if es_numero(v) { "<td class=\"n\">" } else { "<td>" });
            escapar_en(&mut o, v);
            o.push_str("</td>");
        }
        o.push_str("</tr>\n");
    }
    o.push_str("</tbody></table></div></div>");
    pagina_web(titulo, "", ESTILO_CSV, &o, "")
}

/// Escapa un texto y convierte en enlace lo que empieza por `http://` o `https://`.
pub fn con_enlaces(o: &mut String, s: &str) {
    let mut resto = s;
    while let Some(i) = resto.find("http://").into_iter().chain(resto.find("https://")).min() {
        escapar_en(o, &resto[..i]);
        let u = &resto[i..];
        let fin = u.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | ')' | ']')).unwrap_or(u.len());
        let url = u[..fin].trim_end_matches(['.', ',', ';', ':']);
        o.push_str("<a href=\"");
        escapar_en(o, url);
        o.push_str("\" rel=\"noopener\">");
        escapar_en(o, url);
        o.push_str("</a>");
        resto = &u[url.len()..];
    }
    escapar_en(o, resto);
}

const ESTILO_TEXTO: &str = r#"
.texto{white-space:pre-wrap;word-wrap:break-word;font:15px/1.6 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;background:var(--papel);border:1px solid var(--filete);border-radius:8px;padding:18px 20px;max-width:60rem;margin:20px auto;tab-size:4}
@media (max-width:640px){.texto{margin:0;border-radius:0;border-left:0;border-right:0;font-size:14px}}
"#;

/// Un texto plano como página (se respetan los saltos y los espacios; las direcciones web se
/// pueden tocar).
pub fn texto_a_html(texto: &str, titulo: &str) -> String {
    let mut o = String::with_capacity(texto.len() + 256);
    o.push_str("<pre class=\"texto\">");
    con_enlaces(&mut o, texto.trim_start_matches('\u{FEFF}'));
    o.push_str("</pre>");
    pagina_web(titulo, "", ESTILO_TEXTO, &o, "")
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_separador_se_adivina() {
        assert_eq!(separador("a,b,c\n1,2,3\n"), ',');
        assert_eq!(separador("a;b;c\n1,5;2,5;3\n"), ';');
        assert_eq!(separador("a\tb\n1\t2\n"), '\t');
        assert_eq!(separador("\"x;y\",b\n1,2\n"), ',');
        assert_eq!(separador("solo"), ',');
    }

    #[test]
    fn comillas_y_saltos() {
        let f = leer_csv("a,\"b,\"\"c\"\"\nd\",e\r\n1,2,3\n", ',');
        assert_eq!(f, vec![vec!["a".to_string(), "b,\"c\"\nd".into(), "e".into()], vec!["1".into(), "2".into(), "3".into()]]);
    }

    #[test]
    fn la_tabla_sale_con_cabecera() {
        let h = csv_a_html("nombre;importe\nPan;1,50\n<b>;2\n".as_bytes(), "gastos.csv");
        assert!(h.contains("<thead><tr><th class=\"i\">#</th><th>nombre</th><th>importe</th>"));
        assert!(h.contains("<td class=\"n\">1,50</td>"));
        assert!(h.contains("&lt;b&gt;"));
        assert!(h.contains("separado por punto y coma"));
    }

    #[test]
    fn texto_con_enlaces() {
        let h = texto_a_html("ver https://ejemplo.com/a?b=1. <no>", "t");
        assert!(h.contains("<a href=\"https://ejemplo.com/a?b=1\" rel=\"noopener\">https://ejemplo.com/a?b=1</a>. &lt;no&gt;"));
    }
}
