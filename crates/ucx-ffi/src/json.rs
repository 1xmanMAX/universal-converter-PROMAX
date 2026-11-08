//! Un lector de JSON mínimo, solo para las opciones (unos pocos campos). Sin dependencias.

#[derive(Debug, Clone, PartialEq)]
pub enum Valor {
    Nulo,
    Bool(bool),
    Numero(f64),
    Cadena(String),
    Lista(Vec<Valor>),
    Objeto(Vec<(String, Valor)>),
}

impl Valor {
    pub fn campo(&self, clave: &str) -> Option<&Valor> {
        match self {
            Valor::Objeto(campos) => campos.iter().find(|(k, _)| k == clave).map(|(_, v)| v),
            _ => None,
        }
    }
}

pub fn leer(texto: &str) -> Result<Valor, String> {
    let mut l = Lector { b: texto.as_bytes(), i: 0 };
    l.espacios();
    let v = l.valor(0)?;
    l.espacios();
    if l.i != l.b.len() {
        return Err(format!("JSON: sobra texto en la posición {}", l.i));
    }
    Ok(v)
}

struct Lector<'a> {
    b: &'a [u8],
    i: usize,
}

impl Lector<'_> {
    fn espacios(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn ver(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn error<T>(&self, que: &str) -> Result<T, String> {
        Err(format!("JSON: {que} en la posición {}", self.i))
    }

    fn literal(&mut self, palabra: &str, v: Valor) -> Result<Valor, String> {
        if self.b[self.i..].starts_with(palabra.as_bytes()) {
            self.i += palabra.len();
            Ok(v)
        } else {
            self.error("valor inesperado")
        }
    }

    fn valor(&mut self, prof: usize) -> Result<Valor, String> {
        if prof > 64 {
            return self.error("demasiado anidado");
        }
        match self.ver() {
            None => self.error("fin inesperado"),
            Some(b'n') => self.literal("null", Valor::Nulo),
            Some(b't') => self.literal("true", Valor::Bool(true)),
            Some(b'f') => self.literal("false", Valor::Bool(false)),
            Some(b'"') => self.cadena().map(Valor::Cadena),
            Some(b'[') => {
                self.i += 1;
                let mut lista = Vec::new();
                self.espacios();
                if self.ver() == Some(b']') {
                    self.i += 1;
                    return Ok(Valor::Lista(lista));
                }
                loop {
                    self.espacios();
                    lista.push(self.valor(prof + 1)?);
                    self.espacios();
                    match self.ver() {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Valor::Lista(lista));
                        }
                        _ => return self.error("se esperaba ',' o ']'"),
                    }
                }
            }
            Some(b'{') => {
                self.i += 1;
                let mut campos = Vec::new();
                self.espacios();
                if self.ver() == Some(b'}') {
                    self.i += 1;
                    return Ok(Valor::Objeto(campos));
                }
                loop {
                    self.espacios();
                    if self.ver() != Some(b'"') {
                        return self.error("se esperaba una clave");
                    }
                    let k = self.cadena()?;
                    self.espacios();
                    if self.ver() != Some(b':') {
                        return self.error("se esperaba ':'");
                    }
                    self.i += 1;
                    self.espacios();
                    let v = self.valor(prof + 1)?;
                    campos.push((k, v));
                    self.espacios();
                    match self.ver() {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Valor::Objeto(campos));
                        }
                        _ => return self.error("se esperaba ',' o '}'"),
                    }
                }
            }
            Some(c) if c == b'-' || c.is_ascii_digit() => {
                let ini = self.i;
                while self.i < self.b.len() && matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                    self.i += 1;
                }
                let s = std::str::from_utf8(&self.b[ini..self.i]).unwrap_or("");
                s.parse::<f64>().map(Valor::Numero).or_else(|_| self.error("número no válido"))
            }
            _ => self.error("carácter inesperado"),
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let Some(h) = self.b.get(self.i..self.i + 4) else { return self.error("escape \\u incompleto") };
        let s = std::str::from_utf8(h).map_err(|_| "JSON: escape \\u no válido".to_string())?;
        let n = u32::from_str_radix(s, 16).map_err(|_| format!("JSON: escape \\u no válido en {}", self.i))?;
        self.i += 4;
        Ok(n)
    }

    fn cadena(&mut self) -> Result<String, String> {
        self.i += 1; // la comilla
        let mut s = String::new();
        loop {
            let ini = self.i;
            while self.i < self.b.len() && self.b[self.i] != b'"' && self.b[self.i] != b'\\' {
                self.i += 1;
            }
            s.push_str(std::str::from_utf8(&self.b[ini..self.i]).map_err(|_| "JSON: UTF-8 no válido".to_string())?);
            match self.ver() {
                None => return self.error("cadena sin cerrar"),
                Some(b'"') => {
                    self.i += 1;
                    return Ok(s);
                }
                _ => {
                    self.i += 1;
                    let Some(e) = self.ver() else { return self.error("escape incompleto") };
                    self.i += 1;
                    match e {
                        b'"' => s.push('"'),
                        b'\\' => s.push('\\'),
                        b'/' => s.push('/'),
                        b'b' => s.push('\u{8}'),
                        b'f' => s.push('\u{c}'),
                        b'n' => s.push('\n'),
                        b'r' => s.push('\r'),
                        b't' => s.push('\t'),
                        b'u' => {
                            let mut c = self.hex4()?;
                            if (0xD800..0xDC00).contains(&c) && self.b[self.i..].starts_with(b"\\u") {
                                self.i += 2;
                                let bajo = self.hex4()?;
                                c = 0x10000 + ((c - 0xD800) << 10) + (bajo.wrapping_sub(0xDC00) & 0x3FF);
                            }
                            s.push(char::from_u32(c).unwrap_or('\u{fffd}'));
                        }
                        _ => return self.error("escape desconocido"),
                    }
                }
            }
        }
    }
}

/// Escribe una cadena como literal JSON.
pub fn cadena(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lee_objetos_y_escapes() {
        let v = leer(r#" {"a": [1, 2.5, -3e2], "b": "x\"yé😀", "c": true, "d": null, "e": {}} "#).unwrap();
        assert_eq!(v.campo("a"), Some(&Valor::Lista(vec![Valor::Numero(1.0), Valor::Numero(2.5), Valor::Numero(-300.0)])));
        assert_eq!(v.campo("b"), Some(&Valor::Cadena("x\"yé😀".into())));
        assert_eq!(v.campo("c"), Some(&Valor::Bool(true)));
        assert_eq!(v.campo("d"), Some(&Valor::Nulo));
        assert!(leer("{\"a\":1,}").is_err());
        assert!(leer("[1 2]").is_err());
        assert!(leer("\"sin cerrar").is_err());
    }

    #[test]
    fn escribe_cadenas() {
        assert_eq!(cadena("a\"b\\\n\u{1}"), r#""a\"b\\\n\u0001""#);
    }
}
