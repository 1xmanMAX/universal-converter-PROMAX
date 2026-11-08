//! **Las fórmulas de una tabla de PixPin**, lo justo para enseñarla calculada: números, textos,
//! celdas y rangos (`B2:B9`), `+ - * / ^ &`, comparaciones y las funciones de siempre
//! (SUMA, PROMEDIO, MIN, MAX, CONTAR, CONTARA, PRODUCTO, REDONDEAR, ABS, SI, CONCATENAR, RAIZ,
//! ENTERO, y sus nombres en inglés). Lo que no se sabe calcular sale como `#¿NOMBRE?`.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub enum V {
    N(f64),
    T(String),
    B(bool),
    Vacio,
    Error(&'static str),
    Rango(Vec<V>),
}

impl V {
    fn num(&self) -> Result<f64, &'static str> {
        match self {
            V::N(n) => Ok(*n),
            V::B(b) => Ok(*b as i32 as f64),
            V::Vacio => Ok(0.0),
            V::T(s) => s.trim().replace(',', ".").parse().map_err(|_| "#¡VALOR!"),
            V::Error(e) => Err(e),
            V::Rango(v) => v.first().map(|x| x.num()).unwrap_or(Ok(0.0)),
        }
    }
    fn texto(&self) -> String {
        match self {
            V::N(n) => formatear(*n),
            V::T(s) => s.clone(),
            V::B(b) => if *b { "VERDADERO" } else { "FALSO" }.into(),
            V::Vacio => String::new(),
            V::Error(e) => (*e).into(),
            V::Rango(v) => v.first().map(|x| x.texto()).unwrap_or_default(),
        }
    }
    fn plano(self, o: &mut Vec<V>) {
        match self {
            V::Rango(v) => v.into_iter().for_each(|x| x.plano(o)),
            x => o.push(x),
        }
    }
}

pub fn formatear(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        let s = format!("{:.10}", n);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// `"B7"` → (columna 0.., fila 0..).
pub fn direccion(s: &str) -> Option<(usize, usize)> {
    let s = s.trim().trim_start_matches('$');
    let letras: String = s.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    if letras.is_empty() || letras.len() > 3 {
        return None;
    }
    let resto = s[letras.len()..].trim_start_matches('$');
    let fila: usize = resto.parse().ok().filter(|&f: &usize| f >= 1)?;
    let mut col = 0usize;
    for c in letras.chars() {
        col = col * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    Some((col - 1, fila - 1))
}

pub fn nombre_columna(mut c: usize) -> String {
    let mut s = Vec::new();
    loop {
        s.push((b'A' + (c % 26) as u8) as char);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    s.iter().rev().collect()
}

#[derive(Debug, Clone, PartialEq)]
enum Ficha {
    Num(f64),
    Txt(String),
    Ref(String),
    Fun(String),
    Op(char),
    Cmp(&'static str),
    Abre,
    Cierra,
    Sep,
    DosPuntos,
}

fn fichas(s: &str) -> Result<Vec<Ficha>, &'static str> {
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut v = Vec::new();
    while i < c.len() {
        let x = c[i];
        if x.is_whitespace() {
            i += 1;
        } else if x.is_ascii_digit() || x == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit()) {
            let ini = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.' || (c[i] == 'e' || c[i] == 'E') && c.get(i + 1).is_some_and(|d| d.is_ascii_digit() || *d == '-')) {
                i += 1;
            }
            let t: String = c[ini..i].iter().collect();
            v.push(Ficha::Num(t.parse().map_err(|_| "#¡VALOR!")?));
            if i < c.len() && c[i] == '%' {
                i += 1;
                if let Some(Ficha::Num(n)) = v.last_mut() {
                    *n /= 100.0;
                }
            }
        } else if x == '"' {
            i += 1;
            let mut t = String::new();
            while i < c.len() {
                if c[i] == '"' {
                    if c.get(i + 1) == Some(&'"') {
                        t.push('"');
                        i += 2;
                        continue;
                    }
                    break;
                }
                t.push(c[i]);
                i += 1;
            }
            i += 1;
            v.push(Ficha::Txt(t));
        } else if x.is_alphabetic() || x == '$' || x == '_' {
            let ini = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '$' || c[i] == '.' || c[i] == '_') {
                i += 1;
            }
            let t: String = c[ini..i].iter().collect();
            if c.get(i) == Some(&'(') {
                v.push(Ficha::Fun(t.to_uppercase()));
            } else if direccion(&t).is_some() {
                v.push(Ficha::Ref(t.to_uppercase()));
            } else {
                match t.to_uppercase().as_str() {
                    "VERDADERO" | "TRUE" => v.push(Ficha::Num(1.0)),
                    "FALSO" | "FALSE" => v.push(Ficha::Num(0.0)),
                    _ => return Err("#¿NOMBRE?"),
                }
            }
        } else {
            i += 1;
            v.push(match x {
                '(' => Ficha::Abre,
                ')' => Ficha::Cierra,
                ',' | ';' => Ficha::Sep,
                ':' => Ficha::DosPuntos,
                '+' | '-' | '*' | '/' | '^' | '&' => Ficha::Op(x),
                '=' => Ficha::Cmp("="),
                '<' | '>' => {
                    let sig = c.get(i).copied();
                    match (x, sig) {
                        ('<', Some('=')) => {
                            i += 1;
                            Ficha::Cmp("<=")
                        }
                        ('>', Some('=')) => {
                            i += 1;
                            Ficha::Cmp(">=")
                        }
                        ('<', Some('>')) => {
                            i += 1;
                            Ficha::Cmp("<>")
                        }
                        ('<', _) => Ficha::Cmp("<"),
                        _ => Ficha::Cmp(">"),
                    }
                }
                _ => return Err("#¡VALOR!"),
            });
        }
    }
    Ok(v)
}

/// La tabla con lo escrito y lo ya calculado.
pub struct Hoja<'a> {
    pub celdas: &'a HashMap<(usize, usize), String>,
    calculadas: HashMap<(usize, usize), V>,
    en_curso: Vec<(usize, usize)>,
}

impl<'a> Hoja<'a> {
    pub fn nueva(celdas: &'a HashMap<(usize, usize), String>) -> Hoja<'a> {
        Hoja { celdas, calculadas: HashMap::new(), en_curso: Vec::new() }
    }

    /// El valor de una celda (calculado si es una fórmula).
    pub fn valor(&mut self, d: (usize, usize)) -> V {
        if let Some(v) = self.calculadas.get(&d) {
            return v.clone();
        }
        let Some(s) = self.celdas.get(&d) else { return V::Vacio };
        let v = if let Some(f) = s.strip_prefix('=') {
            if self.en_curso.contains(&d) || self.en_curso.len() > 64 {
                return V::Error("#¡REF!");
            }
            self.en_curso.push(d);
            let r = fichas(f).and_then(|t| {
                let mut p = Analizador { t: &t, i: 0, hoja: self };
                let v = p.comparacion()?;
                if p.i < t.len() { Err("#¡VALOR!") } else { Ok(v) }
            });
            self.en_curso.pop();
            match r {
                Ok(V::Rango(v)) => v.into_iter().next().unwrap_or(V::Vacio),
                Ok(v) => v,
                Err(e) => V::Error(e),
            }
        } else if s.trim().is_empty() {
            V::Vacio
        } else if let Ok(n) = s.trim().parse::<f64>() {
            V::N(n)
        } else {
            V::T(s.clone())
        };
        self.calculadas.insert(d, v.clone());
        v
    }

    /// Lo que se enseña en una celda.
    pub fn texto(&mut self, d: (usize, usize)) -> (String, bool) {
        let v = self.valor(d);
        let es_num = matches!(v, V::N(_));
        (v.texto(), es_num)
    }
}

struct Analizador<'t, 'h, 'a> {
    t: &'t [Ficha],
    i: usize,
    hoja: &'h mut Hoja<'a>,
}

impl Analizador<'_, '_, '_> {
    fn ver(&self) -> Option<&Ficha> {
        self.t.get(self.i)
    }
    fn comparacion(&mut self) -> Result<V, &'static str> {
        let a = self.concatenar()?;
        if let Some(Ficha::Cmp(op)) = self.ver().cloned() {
            self.i += 1;
            let b = self.concatenar()?;
            let r = match (a.num(), b.num()) {
                (Ok(x), Ok(y)) if !matches!((&a, &b), (V::T(_), _) | (_, V::T(_))) => match op {
                    "=" => x == y,
                    "<>" => x != y,
                    "<" => x < y,
                    ">" => x > y,
                    "<=" => x <= y,
                    _ => x >= y,
                },
                _ => {
                    let (x, y) = (a.texto().to_lowercase(), b.texto().to_lowercase());
                    match op {
                        "=" => x == y,
                        "<>" => x != y,
                        "<" => x < y,
                        ">" => x > y,
                        "<=" => x <= y,
                        _ => x >= y,
                    }
                }
            };
            return Ok(V::B(r));
        }
        Ok(a)
    }
    fn concatenar(&mut self) -> Result<V, &'static str> {
        let mut a = self.suma()?;
        while self.ver() == Some(&Ficha::Op('&')) {
            self.i += 1;
            let b = self.suma()?;
            a = V::T(a.texto() + &b.texto());
        }
        Ok(a)
    }
    fn suma(&mut self) -> Result<V, &'static str> {
        let mut a = self.producto()?;
        while let Some(Ficha::Op(o @ ('+' | '-'))) = self.ver().cloned() {
            self.i += 1;
            let b = self.producto()?;
            a = V::N(if o == '+' { a.num()? + b.num()? } else { a.num()? - b.num()? });
        }
        Ok(a)
    }
    fn producto(&mut self) -> Result<V, &'static str> {
        let mut a = self.potencia()?;
        while let Some(Ficha::Op(o @ ('*' | '/'))) = self.ver().cloned() {
            self.i += 1;
            let b = self.potencia()?;
            a = if o == '*' {
                V::N(a.num()? * b.num()?)
            } else {
                let d = b.num()?;
                if d == 0.0 { V::Error("#¡DIV/0!") } else { V::N(a.num()? / d) }
            };
            if let V::Error(e) = a {
                return Err(e);
            }
        }
        Ok(a)
    }
    fn potencia(&mut self) -> Result<V, &'static str> {
        let a = self.unario()?;
        if self.ver() == Some(&Ficha::Op('^')) {
            self.i += 1;
            let b = self.potencia()?;
            return Ok(V::N(a.num()?.powf(b.num()?)));
        }
        Ok(a)
    }
    fn unario(&mut self) -> Result<V, &'static str> {
        match self.ver() {
            Some(Ficha::Op('-')) => {
                self.i += 1;
                Ok(V::N(-self.unario()?.num()?))
            }
            Some(Ficha::Op('+')) => {
                self.i += 1;
                self.unario()
            }
            _ => self.atomo(),
        }
    }
    fn atomo(&mut self) -> Result<V, &'static str> {
        let f = self.ver().cloned().ok_or("#¡VALOR!")?;
        self.i += 1;
        match f {
            Ficha::Num(n) => Ok(V::N(n)),
            Ficha::Txt(s) => Ok(V::T(s)),
            Ficha::Abre => {
                let v = self.comparacion()?;
                if self.ver() != Some(&Ficha::Cierra) {
                    return Err("#¡VALOR!");
                }
                self.i += 1;
                Ok(v)
            }
            Ficha::Ref(r) => {
                let a = direccion(&r).ok_or("#¡REF!")?;
                if self.ver() == Some(&Ficha::DosPuntos) {
                    self.i += 1;
                    let Some(Ficha::Ref(r2)) = self.ver().cloned() else { return Err("#¡REF!") };
                    self.i += 1;
                    let b = direccion(&r2).ok_or("#¡REF!")?;
                    let (c0, c1) = (a.0.min(b.0), a.0.max(b.0));
                    let (f0, f1) = (a.1.min(b.1), a.1.max(b.1));
                    if (c1 - c0 + 1) * (f1 - f0 + 1) > 200_000 {
                        return Err("#¡REF!");
                    }
                    let mut v = Vec::new();
                    for f in f0..=f1 {
                        for c in c0..=c1 {
                            v.push(self.hoja.valor((c, f)));
                        }
                    }
                    return Ok(V::Rango(v));
                }
                match self.hoja.valor(a) {
                    V::Error(e) => Err(e),
                    v => Ok(v),
                }
            }
            Ficha::Fun(nombre) => {
                if self.ver() != Some(&Ficha::Abre) {
                    return Err("#¡VALOR!");
                }
                self.i += 1;
                let mut args = Vec::new();
                if self.ver() != Some(&Ficha::Cierra) {
                    loop {
                        args.push(self.comparacion()?);
                        match self.ver() {
                            Some(Ficha::Sep) => self.i += 1,
                            Some(Ficha::Cierra) => break,
                            _ => return Err("#¡VALOR!"),
                        }
                    }
                }
                self.i += 1;
                funcion(&nombre, args)
            }
            _ => Err("#¡VALOR!"),
        }
    }
}

fn funcion(nombre: &str, args: Vec<V>) -> Result<V, &'static str> {
    let mut planos = Vec::new();
    for a in args.iter().cloned() {
        a.plano(&mut planos);
    }
    let numeros = || -> Result<Vec<f64>, &'static str> {
        let mut v = Vec::new();
        for x in &planos {
            match x {
                V::N(n) => v.push(*n),
                V::B(b) => v.push(*b as i32 as f64),
                V::Error(e) => return Err(e),
                _ => {}
            }
        }
        Ok(v)
    };
    let arg = |i: usize| args.get(i).cloned().unwrap_or(V::Vacio);
    Ok(match nombre {
        "SUMA" | "SUM" => V::N(numeros()?.iter().sum()),
        "PROMEDIO" | "AVERAGE" => {
            let v = numeros()?;
            if v.is_empty() {
                return Err("#¡DIV/0!");
            }
            V::N(v.iter().sum::<f64>() / v.len() as f64)
        }
        "MIN" | "MINIMO" => V::N(numeros()?.into_iter().reduce(f64::min).unwrap_or(0.0)),
        "MAX" | "MAXIMO" => V::N(numeros()?.into_iter().reduce(f64::max).unwrap_or(0.0)),
        "CONTAR" | "COUNT" => V::N(planos.iter().filter(|x| matches!(x, V::N(_))).count() as f64),
        "CONTARA" | "COUNTA" => V::N(planos.iter().filter(|x| !matches!(x, V::Vacio)).count() as f64),
        "PRODUCTO" | "PRODUCT" => V::N(numeros()?.iter().product()),
        "ABS" => V::N(arg(0).num()?.abs()),
        "RAIZ" | "SQRT" => {
            let n = arg(0).num()?;
            if n < 0.0 {
                return Err("#¡NUM!");
            }
            V::N(n.sqrt())
        }
        "ENTERO" | "INT" => V::N(arg(0).num()?.floor()),
        "REDONDEAR" | "ROUND" => {
            let k = 10f64.powi(arg(1).num()? as i32);
            V::N((arg(0).num()? * k).round() / k)
        }
        "SI" | "IF" => {
            let c = match arg(0) {
                V::T(s) => !s.is_empty(),
                v => v.num()? != 0.0,
            };
            if c { args.get(1).cloned().unwrap_or(V::B(true)) } else { args.get(2).cloned().unwrap_or(V::B(false)) }
        }
        "CONCATENAR" | "CONCAT" | "CONCATENATE" => V::T(planos.iter().map(|x| x.texto()).collect()),
        "Y" | "AND" => V::B(numeros()?.iter().all(|n| *n != 0.0)),
        "O" | "OR" => V::B(numeros()?.iter().any(|n| *n != 0.0)),
        "NO" | "NOT" => V::B(arg(0).num()? == 0.0),
        "PI" => V::N(std::f64::consts::PI),
        "POTENCIA" | "POWER" => V::N(arg(0).num()?.powf(arg(1).num()?)),
        "MAYUSC" | "UPPER" => V::T(arg(0).texto().to_uppercase()),
        "MINUSC" | "LOWER" => V::T(arg(0).texto().to_lowercase()),
        "LARGO" | "LEN" => V::N(arg(0).texto().chars().count() as f64),
        _ => return Err("#¿NOMBRE?"),
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn formulas() {
        let mut c = HashMap::new();
        for (k, v) in [("A1", "2"), ("A2", "3"), ("A3", "=SUMA(A1:A2)*2"), ("B1", "=A3/A1"), ("B2", "=SI(A1>1;\"sí\";\"no\")"), ("B3", "=B3+1"), ("C1", "=PROMEDIO(A1:A2)"), ("C2", "=FOO(1)"), ("C3", "=A1&\"x\"")] {
            c.insert(direccion(k).unwrap(), v.to_string());
        }
        let mut h = Hoja::nueva(&c);
        assert_eq!(h.texto(direccion("A3").unwrap()).0, "10");
        assert_eq!(h.texto(direccion("B1").unwrap()).0, "5");
        assert_eq!(h.texto(direccion("B2").unwrap()).0, "sí");
        assert_eq!(h.texto(direccion("B3").unwrap()).0, "#¡REF!");
        assert_eq!(h.texto(direccion("C1").unwrap()).0, "2.5");
        assert_eq!(h.texto(direccion("C2").unwrap()).0, "#¿NOMBRE?");
        assert_eq!(h.texto(direccion("C3").unwrap()).0, "2x");
        assert_eq!(nombre_columna(27), "AB");
        assert_eq!(direccion("AB12"), Some((27, 11)));
    }
}
