//! Un lector de JSON pequeño **que conserva el orden de las claves** (para enseñar un JSON tal
//! como viene y para leer los lienzos de Excalidraw y el proyecto de PixPin sin traer `serde`),
//! y el JSON como página: árbol plegable.

use std::fmt::Write;

use crate::comun::{escapar, escapar_en, pagina_web};

#[derive(Debug, Clone, PartialEq)]
pub enum Valor {
    Nulo,
    Bool(bool),
    Num(f64),
    Texto(String),
    Lista(Vec<Valor>),
    Objeto(Vec<(String, Valor)>),
}

static NULO: Valor = Valor::Nulo;

impl Valor {
    /// El campo de un objeto (o `Nulo`).
    pub fn get(&self, k: &str) -> &Valor {
        match self {
            Valor::Objeto(v) => v.iter().find(|(c, _)| c == k).map(|(_, x)| x).unwrap_or(&NULO),
            _ => &NULO,
        }
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            Valor::Num(n) => Some(*n),
            Valor::Texto(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
    pub fn f(&self, defecto: f64) -> f64 {
        self.num().filter(|n| n.is_finite()).unwrap_or(defecto)
    }
    pub fn texto(&self) -> Option<&str> {
        match self {
            Valor::Texto(s) => Some(s),
            _ => None,
        }
    }
    pub fn str_o<'a>(&'a self, d: &'a str) -> &'a str {
        self.texto().unwrap_or(d)
    }
    pub fn lista(&self) -> &[Valor] {
        match self {
            Valor::Lista(v) => v,
            _ => &[],
        }
    }
    pub fn objeto(&self) -> &[(String, Valor)] {
        match self {
            Valor::Objeto(v) => v,
            _ => &[],
        }
    }
    pub fn es_nulo(&self) -> bool {
        matches!(self, Valor::Nulo)
    }
    pub fn bool(&self) -> Option<bool> {
        match self {
            Valor::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

struct Lector<'a> {
    b: &'a [u8],
    i: usize,
    prof: u32,
}

impl Lector<'_> {
    fn blancos(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }
    fn error<T>(&self, que: &str) -> Result<T, String> {
        Err(format!("JSON no válido: {que} (byte {})", self.i))
    }
    fn valor(&mut self) -> Result<Valor, String> {
        self.blancos();
        self.prof += 1;
        if self.prof > 512 {
            return self.error("demasiado anidado");
        }
        let r = match self.b.get(self.i) {
            None => self.error("se acabó"),
            Some(b'{') => {
                self.i += 1;
                let mut v = Vec::new();
                self.blancos();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                } else {
                    loop {
                        self.blancos();
                        if self.b.get(self.i) != Some(&b'"') {
                            return self.error("se esperaba una clave");
                        }
                        let k = self.cadena()?;
                        self.blancos();
                        if self.b.get(self.i) != Some(&b':') {
                            return self.error("se esperaba «:»");
                        }
                        self.i += 1;
                        let x = self.valor()?;
                        v.push((k, x));
                        self.blancos();
                        match self.b.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b'}') => {
                                self.i += 1;
                                break;
                            }
                            _ => return self.error("se esperaba «,» o «}»"),
                        }
                    }
                }
                Ok(Valor::Objeto(v))
            }
            Some(b'[') => {
                self.i += 1;
                let mut v = Vec::new();
                self.blancos();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                } else {
                    loop {
                        v.push(self.valor()?);
                        self.blancos();
                        match self.b.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b']') => {
                                self.i += 1;
                                break;
                            }
                            _ => return self.error("se esperaba «,» o «]»"),
                        }
                    }
                }
                Ok(Valor::Lista(v))
            }
            Some(b'"') => self.cadena().map(Valor::Texto),
            Some(b't') if self.b[self.i..].starts_with(b"true") => {
                self.i += 4;
                Ok(Valor::Bool(true))
            }
            Some(b'f') if self.b[self.i..].starts_with(b"false") => {
                self.i += 5;
                Ok(Valor::Bool(false))
            }
            Some(b'n') if self.b[self.i..].starts_with(b"null") => {
                self.i += 4;
                Ok(Valor::Nulo)
            }
            Some(c) if *c == b'-' || c.is_ascii_digit() => {
                let ini = self.i;
                self.i += 1;
                while self.i < self.b.len() && matches!(self.b[self.i], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
                    self.i += 1;
                }
                let s = std::str::from_utf8(&self.b[ini..self.i]).unwrap_or("");
                match s.parse::<f64>() {
                    Ok(n) => Ok(Valor::Num(n)),
                    Err(_) => self.error("número"),
                }
            }
            Some(_) => self.error("carácter inesperado"),
        };
        self.prof -= 1;
        r
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let s = self.b.get(self.i..self.i + 4).and_then(|x| std::str::from_utf8(x).ok()).and_then(|x| u32::from_str_radix(x, 16).ok());
        match s {
            Some(v) => {
                self.i += 4;
                Ok(v)
            }
            None => self.error("\\u"),
        }
    }
    fn cadena(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut o: Vec<u8> = Vec::new();
        loop {
            let Some(&c) = self.b.get(self.i) else { return self.error("cadena sin cerrar") };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.b.get(self.i) else { return self.error("escape") };
                    self.i += 1;
                    let ch = match e {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'/' => '/',
                        b'\\' => '\\',
                        b'"' => '"',
                        b'u' => {
                            let mut v = self.hex4()?;
                            if (0xD800..0xDC00).contains(&v) && self.b.get(self.i..self.i + 2) == Some(b"\\u") {
                                self.i += 2;
                                let w = self.hex4()?;
                                v = 0x10000 + ((v - 0xD800) << 10) + (w.wrapping_sub(0xDC00) & 0x3FF);
                            }
                            char::from_u32(v).unwrap_or('\u{FFFD}')
                        }
                        _ => return self.error("escape desconocido"),
                    };
                    let mut b = [0u8; 4];
                    o.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
                }
                c => o.push(c),
            }
        }
        Ok(String::from_utf8(o).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
    }
}

/// Lee un JSON entero.
pub fn leer(b: &[u8]) -> Result<Valor, String> {
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
    let mut l = Lector { b, i: 0, prof: 0 };
    let v = l.valor()?;
    l.blancos();
    if l.i < b.len() {
        return l.error("sobra algo al final");
    }
    Ok(v)
}

/// Lee un JSON por líneas (`.jsonl`): las líneas que no se leen se saltan.
pub fn leer_lineas(b: &[u8]) -> Vec<Valor> {
    b.split(|&c| c == b'\n').filter(|l| !l.iter().all(|c| c.is_ascii_whitespace())).filter_map(|l| leer(l).ok()).collect()
}

fn arbol(o: &mut String, v: &Valor, clave: Option<&str>, prof: usize) {
    let poner_clave = |o: &mut String| {
        if let Some(k) = clave {
            o.push_str("<span class=\"k\">\"");
            escapar_en(o, k);
            o.push_str("\"</span>: ");
        }
    };
    match v {
        Valor::Objeto(x) if !x.is_empty() => {
            let _ = write!(o, "<details{}><summary>", if prof < 3 { " open" } else { "" });
            poner_clave(o);
            let _ = write!(o, "<span class=\"p\">{{</span><span class=\"n\">{} {}</span></summary>\n", x.len(), if x.len() == 1 { "clave" } else { "claves" });
            for (k, y) in x {
                o.push_str("<div class=\"h\">");
                arbol(o, y, Some(k), prof + 1);
                o.push_str("</div>\n");
            }
            o.push_str("<span class=\"p\">}</span></details>");
        }
        Valor::Lista(x) if !x.is_empty() => {
            let _ = write!(o, "<details{}><summary>", if prof < 3 { " open" } else { "" });
            poner_clave(o);
            let _ = write!(o, "<span class=\"p\">[</span><span class=\"n\">{} {}</span></summary>\n", x.len(), if x.len() == 1 { "elemento" } else { "elementos" });
            for y in x {
                o.push_str("<div class=\"h\">");
                arbol(o, y, None, prof + 1);
                o.push_str("</div>\n");
            }
            o.push_str("<span class=\"p\">]</span></details>");
        }
        hoja => {
            o.push_str("<div class=\"hoja\">");
            poner_clave(o);
            match hoja {
                Valor::Objeto(_) => o.push_str("<span class=\"p\">{}</span>"),
                Valor::Lista(_) => o.push_str("<span class=\"p\">[]</span>"),
                Valor::Nulo => o.push_str("<span class=\"z\">null</span>"),
                Valor::Bool(b) => {
                    let _ = write!(o, "<span class=\"b\">{b}</span>");
                }
                Valor::Num(n) => {
                    let _ = write!(o, "<span class=\"num\">{n}</span>");
                }
                Valor::Texto(s) => {
                    o.push_str("<span class=\"s\">\"");
                    escapar_en(o, s);
                    o.push_str("\"</span>");
                }
            }
            o.push_str("</div>");
        }
    }
}

const ESTILO_JSON: &str = r#"
.json{font:13.5px/1.55 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;max-width:none;padding:20px 16px 60px;word-break:break-word}
.json .s{white-space:pre-wrap}
.json details>summary{cursor:pointer;list-style:none}
.json details>summary::-webkit-details-marker{display:none}
.json details>summary::before{content:"▸";display:inline-block;width:1.1em;color:var(--suave)}
.json details[open]>summary::before{content:"▾"}
.json details:not([open])>summary .n{display:inline}
.json .n{display:none;color:var(--suave);margin-left:.6em;font-size:.9em}
.json .h{padding-left:1.4em;border-left:1px dotted var(--filete);margin-left:.4em}
.json .hoja{padding-left:1.1em}
.json .k{color:#9333ea}.json .s{color:#15803d}.json .num{color:#c2410c}.json .b{color:#2563eb}.json .z{color:var(--suave)}
@media (prefers-color-scheme:dark){.json .k{color:#c084fc}.json .s{color:#86efac}.json .num{color:#fdba74}.json .b{color:#93c5fd}}
.json-barra{position:sticky;top:0;background:var(--fondo);padding:10px 16px;border-bottom:1px solid var(--filete);display:flex;gap:8px;align-items:center;flex-wrap:wrap}
.json-barra button{font:inherit;padding:4px 10px;border-radius:8px;border:1px solid var(--filete);background:var(--papel);color:inherit;cursor:pointer}
.json-barra h1{font-size:16px;margin:0 auto 0 0}
.json-error{color:#dc2626}
"#;

const GUION_JSON: &str = r#"function ucxPlegar(a){document.querySelectorAll('.json details').forEach(function(d){d.open=a})}"#;

/// Un JSON como página: árbol plegable con colores. Si no se lee, el texto tal cual y el error.
pub fn json_a_html(bytes: &[u8], titulo: &str) -> String {
    let mut c = String::new();
    let _ = write!(
        c,
        "<div class=\"json-barra no-imprimir\"><h1>{}</h1><button onclick=\"ucxPlegar(true)\">Desplegar todo</button><button onclick=\"ucxPlegar(false)\">Plegar todo</button></div>\n<div class=\"json lectura\">",
        escapar(if titulo.is_empty() { "JSON" } else { titulo })
    );
    match leer(bytes) {
        Ok(v) => arbol(&mut c, &v, None, 0),
        Err(e) => {
            // Quizá es JSON por líneas.
            let lineas = leer_lineas(bytes);
            if lineas.len() > 1 {
                arbol(&mut c, &Valor::Lista(lineas), None, 0);
            } else {
                let _ = write!(c, "<p class=\"json-error\">{}</p><pre>{}</pre>", escapar(&e), escapar(&crate::comun::a_texto(bytes)));
            }
        }
    }
    c.push_str("</div>");
    pagina_web(titulo, "", ESTILO_JSON, &c, GUION_JSON)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_lee_con_su_orden() {
        let v = leer(r#"{"b":1,"a":[true,null,"xé😀"],"c":{"d":-2.5e1}}"#.as_bytes()).unwrap();
        assert_eq!(v.objeto()[0].0, "b");
        assert_eq!(v.get("a").lista()[2].texto(), Some("xé😀"));
        assert_eq!(v.get("c").get("d").num(), Some(-25.0));
        assert!(leer(b"{\"a\":}").is_err());
        assert!(leer(b"[1,2] x").is_err());
    }

    #[test]
    fn el_arbol_escapa_y_pliega() {
        let h = json_a_html(br#"{"<script>":"</script>","n":[1,2]}"#, "datos.json");
        assert!(h.contains("&lt;script&gt;"));
        assert!(!h.contains("<script>\""));
        assert!(h.contains("<details open>"));
        assert!(h.contains("2 elementos"));
    }
}
