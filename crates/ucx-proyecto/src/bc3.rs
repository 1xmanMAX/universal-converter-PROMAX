//! **Los presupuestos de obra en BC3** (FIEBDC-3): el formato de intercambio que exportan S10, Presto,
//! Arquímedes (CYPE), TCQ, Delphin y casi todos los programas de costos y presupuestos. Se lee el árbol
//! (raíz → capítulos → partidas → sus recursos), con unidad, metrado, precio unitario y parcial, sus
//! mediciones (largo × ancho × alto, subtotales, fórmulas) y los textos largos. Port de `Presupuesto.kt`.
//!
//! | Registro | Qué es | Campos que se usan |
//! |---|---|---|
//! | `~V` | cabecera | programa, juego de caracteres (vacío o `850`: MS-DOS 850; `ANSI`: Windows-1252; `437`), **tipo de información** (3 = certificación) y su número |
//! | `~C` | un concepto | código (`##` raíz, `#` capítulo), unidad, resumen, precio, tipo (0 partida, 1 mano de obra, 2 maquinaria, 3 materiales) |
//! | `~D` / `~Y` | descomposición (la reemplaza / le añade) | campo 3 `hijo\factor\rendimiento\porcentajes;\` o, si no viene, el 2 `hijo\factor\rendimiento\` |
//! | `~M` / `~N` | mediciones (las reemplaza / les añade) | total, y por línea: tipo, comentario, unidades, largo, ancho, alto; la etiqueta |
//! | `~T` | texto largo | la descripción completa |
//!
//! Las reglas de la norma **FIEBDC-3/2024**: un código con y sin `#` es el mismo concepto; los **porcentajes**
//! (`%` o `&` en el código) son un tanto por uno sobre las líneas **anteriores** que empiezan por lo que va
//! antes del `%` (o, si las líneas nombran el porcentaje en su campo de porcentajes, solo esas); un
//! capítulo no lo cambian ni el factor ni el rendimiento; mediciones tipo 1 = subtotal parcial, 2 = subtotal
//! acumulado, 3 = fórmula en el comentario (`a b c d`, `p` = π, `+ - * / ^`, ABS, INT, ROUND, SQRT, SIN…
//! en grados); el precio de la raíz en `~C` viene «para su comprobación» y, si no cuadra con lo calculado
//! (más de un 0,5 %), se avisa. Y los casos de archivos reales: Arquímedes parte las descomposiciones en
//! varias líneas, Presto 8.8 llena el archivo de bytes nulos, TCQ deja vacío el primer campo de `~V`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ucx_fuentes::{Libreria, Medidor};
use ucx_modelo::{Color, Elemento, Hojas, Letra, Meta, Origen, Pagina, Rect, Recursos, Relleno, Texto, Trazo};

use crate::{Juego, esc, importe};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Concepto {
    pub codigo: String,
    pub unidad: String,
    pub resumen: String,
    pub precio: Option<f64>,
    pub tipo: String,
}

/// Una línea de descomposición. `porcentajes`: los conceptos porcentaje que se aplican a esta línea.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Hijo {
    pub codigo: String,
    pub factor: f64,
    pub rendimiento: f64,
    pub porcentajes: Vec<String>,
}

/// Una línea de medición. `tipo`: vacío, 1 subtotal parcial, 2 subtotal acumulado, 3 expresión.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Linea {
    pub comentario: String,
    pub unidades: Option<f64>,
    pub largo: Option<f64>,
    pub ancho: Option<f64>,
    pub alto: Option<f64>,
    pub parcial: Option<f64>,
    pub tipo: String,
}

/// La medición de una partida. `etiqueta`: el número que imprime el programa («2.10», «A-27b»).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Medicion {
    pub total: Option<f64>,
    pub lineas: Vec<Linea>,
    pub etiqueta: String,
}

/// Un nodo del árbol: capítulo, partida, recurso o porcentaje.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Nodo {
    pub codigo: String,
    pub resumen: String,
    pub unidad: String,
    pub cantidad: f64,
    pub precio: f64,
    pub es_capitulo: bool,
    pub hijos: Vec<Nodo>,
    pub medicion: Option<Medicion>,
    pub texto: String,
    /// El tipo del concepto (0 partida, 1 mano de obra, 2 maquinaria, 3 materiales…).
    pub tipo: String,
}

impl Nodo {
    pub fn importe(&self) -> f64 {
        self.cantidad * self.precio
    }
}

/// Un presupuesto (o una certificación: la valorización de lo ejecutado, `~V` tipo 3).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Obra {
    pub titulo: String,
    pub programa: String,
    pub raiz: Nodo,
    pub partidas: usize,
    pub certificacion: bool,
    pub numero_certificacion: String,
    /// El total que trae escrito el archivo (el precio de la raíz en `~C`), para comprobar el calculado.
    pub total_del_archivo: Option<f64>,
}

impl Obra {
    /// Si lo calculado no cuadra con lo que dice el archivo (más de un 0,5 %): la norma pide avisar.
    pub fn descuadre(&self) -> bool {
        self.total_del_archivo.is_some_and(|t| t > 0.0 && (self.raiz.importe() - t).abs() > t * 0.005)
    }
}

pub fn es_bc3(nombre: &str) -> bool {
    nombre.rsplit_once('.').is_some_and(|(_, e)| e.eq_ignore_ascii_case("bc3"))
}

fn n(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() { None } else { t.replace(',', ".").parse().ok() }
}

/// El juego de caracteres que dice la cabecera `~V` (ANSI = Windows-1252; 850 y 437 de MS-DOS; vacío = 850).
pub fn juego(bytes: &[u8]) -> Juego {
    let cab: String = bytes.iter().take(4000).filter(|b| **b != 0).map(|&b| b as char).collect();
    let v: Vec<&str> = cab.lines().find(|l| l.trim_start().starts_with("~V")).map(|l| l.split('|').collect()).unwrap_or_default();
    match v.get(5).map(|s| s.trim().to_uppercase()).as_deref() {
        Some("ANSI") | Some("1252") | Some("WINDOWS-1252") => Juego::Windows1252,
        Some("437") => Juego::Cp437,
        Some("UTF-8") | Some("UTF8") => Juego::Utf8,
        _ => Juego::Cp850,
    }
}

/// El código sin las marcas de raíz (`##`) y capítulo (`#`).
fn limpio(c: &str) -> String {
    c.trim().trim_end_matches('#').to_string()
}

/// Si el código es de un concepto porcentaje (`%` o `&`), lo que va antes (la máscara).
fn mascara(c: &str) -> Option<String> {
    c.find(['%', '&']).map(|i| c[..i].to_string())
}

fn lineas_d(campo: &str, con_porcentajes: bool, capitulos: &mut HashSet<String>) -> Vec<Hijo> {
    let partes: Vec<&str> = campo.split('\\').collect();
    let paso = if con_porcentajes { 4 } else { 3 };
    let mut v = Vec::new();
    for k in 0..partes.len() / paso {
        let bruto = partes[k * paso].trim();
        let cod = limpio(bruto);
        if cod.is_empty() {
            continue;
        }
        if bruto.ends_with('#') {
            capitulos.insert(cod.clone());
        }
        let pct = if con_porcentajes {
            partes[k * paso + 3].split(';').map(limpio).filter(|s| !s.is_empty()).collect()
        } else {
            Vec::new()
        };
        v.push(Hijo { codigo: cod, factor: n(partes[k * paso + 1]).unwrap_or(1.0), rendimiento: n(partes[k * paso + 2]).unwrap_or(1.0), porcentajes: pct });
    }
    v
}

/// Las líneas de medición: el parcial de cada una (producto de lo que trae, subtotales o la expresión).
fn lineas_m(campo: &str) -> Vec<Linea> {
    let datos: Vec<&str> = campo.split('\\').collect();
    let mut expresion: Option<String> = None;
    let (mut desde_subtotal, mut acumulado) = (0.0, 0.0);
    let mut v = Vec::new();
    for k in 0..datos.len() / 6 {
        let tipo = datos[k * 6].trim().to_string();
        let com = datos[k * 6 + 1].split('#').next().unwrap_or("").trim().to_string();
        let (u, l, a, h) = (n(datos[k * 6 + 2]), n(datos[k * 6 + 3]), n(datos[k * 6 + 4]), n(datos[k * 6 + 5]));
        if tipo == "3" {
            expresion = Some(com.clone());
        }
        let parcial = match tipo.as_str() {
            "1" => {
                let s = desde_subtotal;
                desde_subtotal = 0.0;
                Some(s)
            }
            "2" => Some(acumulado),
            _ => {
                let factores: Vec<f64> = [u, l, a, h].into_iter().flatten().collect();
                let val = match &expresion {
                    Some(e) if tipo == "3" || !factores.is_empty() => {
                        expresion_valor(e, u.unwrap_or(0.0), l.unwrap_or(0.0), a.unwrap_or(0.0), h.unwrap_or(0.0))
                    }
                    _ if factores.is_empty() => None,
                    _ => Some(factores.iter().product()),
                };
                if let Some(x) = val {
                    desde_subtotal += x;
                    acumulado += x;
                }
                val
            }
        };
        let linea = Linea { comentario: com, unidades: u, largo: l, ancho: a, alto: h, parcial, tipo };
        if !linea.comentario.is_empty() || linea.parcial.is_some() {
            v.push(linea);
        }
    }
    v
}

/// Los registros: cada uno empieza en un «~» al principio de una línea y puede ocupar varias.
fn registros(texto: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for linea in texto.split('\n') {
        let t = linea.trim_start();
        if let Some(r) = t.strip_prefix('~') {
            v.push(r.to_string());
        } else if let Some(u) = v.last_mut() {
            u.push('\n');
            u.push_str(linea);
        }
    }
    v.into_iter().map(|r| r.trim().to_string()).filter(|r| !r.is_empty()).collect()
}

struct Lector {
    conceptos: HashMap<String, Concepto>,
    capitulos: HashSet<String>,
    desc: HashMap<String, Vec<Hijo>>,
    med: HashMap<String, Medicion>,
    textos: HashMap<String, String>,
    raiz: String,
    hechos: HashMap<String, (Vec<Nodo>, f64)>,
    en_curso: HashSet<String>,
}

impl Lector {
    /// Los hijos de un concepto con su cantidad y precio; los porcentajes, sobre las líneas de antes. Se
    /// guarda por código: un recurso que sale en cien partidas se calcula una vez.
    fn calcula(&mut self, cod: &str) -> (Vec<Nodo>, f64) {
        if let Some(h) = self.hechos.get(cod) {
            return h.clone();
        }
        if !self.en_curso.insert(cod.to_string()) || self.en_curso.len() > 60 {
            // Un ciclo: no se sigue.
            return (Vec::new(), self.conceptos.get(cod).and_then(|c| c.precio).unwrap_or(0.0));
        }
        let lineas = self.desc.get(cod).cloned().unwrap_or_default();
        let mut hijos: Vec<Nodo> = Vec::new();
        for (i, h) in lineas.iter().enumerate() {
            let m = self.med.get(&format!("{cod}\\{}", h.codigo)).or_else(|| self.med.get(&format!("\\{}", h.codigo))).cloned();
            let con = self.conceptos.get(&h.codigo).cloned();
            let capitulo = self.capitulos.contains(&h.codigo);
            // Es porcentaje si su código lleva «%» o «&», o si una línea anterior lo nombra en sus
            // porcentajes (entonces su código es libre).
            let explicitas: Vec<usize> = lineas[..i].iter().enumerate().filter(|(_, l)| l.porcentajes.contains(&h.codigo)).map(|(k, _)| k).collect();
            let mas = mascara(&h.codigo).or_else(|| (!explicitas.is_empty()).then(String::new));
            let resumen = con.as_ref().map(|c| c.resumen.clone()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| h.codigo.clone());
            let texto = self.textos.get(&h.codigo).cloned().unwrap_or_default();
            let tipo = con.as_ref().map(|c| c.tipo.clone()).unwrap_or_default();
            let nodo = match mas {
                Some(mas) if !capitulo => {
                    // El porcentaje: su rendimiento (tanto por uno) sobre la suma de las líneas anteriores que
                    // lleven su código en «porcentajes» o, si ninguna lo lleva, las que empiecen por su máscara.
                    let sobre: f64 = if !explicitas.is_empty() {
                        explicitas.iter().map(|k| hijos[*k].importe()).sum()
                    } else {
                        hijos.iter().filter(|x| x.codigo.starts_with(&mas)).map(|x| x.importe()).sum()
                    };
                    Nodo {
                        codigo: h.codigo.clone(),
                        resumen,
                        unidad: con.as_ref().map(|c| c.unidad.clone()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "%".into()),
                        cantidad: h.factor * h.rendimiento,
                        precio: sobre,
                        texto,
                        tipo,
                        ..Default::default()
                    }
                }
                _ => {
                    let (sub, precio) = self.calcula(&h.codigo);
                    // Un capítulo no lo cambian ni el factor ni el rendimiento.
                    let cantidad = if capitulo { 1.0 } else { m.as_ref().and_then(|m| m.total).unwrap_or(h.factor * h.rendimiento) };
                    Nodo {
                        codigo: h.codigo.clone(),
                        resumen,
                        unidad: con.as_ref().map(|c| c.unidad.clone()).unwrap_or_default(),
                        cantidad,
                        precio,
                        es_capitulo: capitulo,
                        hijos: sub,
                        medicion: m,
                        texto,
                        tipo,
                    }
                }
            };
            hijos.push(nodo);
        }
        let propio = self.conceptos.get(cod).and_then(|c| c.precio);
        // Un capítulo vale lo suyo; una partida, su precio (el que se imprime) o, si no lo trae, su descomposición.
        let precio = match propio {
            Some(p) if !self.capitulos.contains(cod) && cod != self.raiz => p,
            _ => hijos.iter().map(|x| x.importe()).sum(),
        };
        self.en_curso.remove(cod);
        let r = (hijos, precio);
        self.hechos.insert(cod.to_string(), r.clone());
        r
    }
}

/// **Lee un BC3**: el árbol del presupuesto con sus importes calculados.
pub fn leer_bc3(bytes: &[u8]) -> Result<Obra, String> {
    // Presto 8.8 deja bytes nulos por todo el archivo, y el de fin de archivo de MS-DOS (0x1A) al final.
    let limpios: Vec<u8> = bytes.iter().copied().filter(|b| *b != 0 && *b != 0x1A).collect();
    let texto = crate::decodificar(&limpios, juego(&limpios));
    let mut l = Lector {
        conceptos: HashMap::new(),
        capitulos: HashSet::new(),
        desc: HashMap::new(),
        med: HashMap::new(),
        textos: HashMap::new(),
        raiz: String::new(),
        hechos: HashMap::new(),
        en_curso: HashSet::new(),
    };
    let mut orden_desc: Vec<String> = Vec::new();
    let mut raiz_cod: Option<String> = None;
    let mut programa = String::new();
    let mut certificacion = false;
    let mut numero_cert = String::new();
    for reg in registros(&texto) {
        let campos: Vec<String> = reg.split('|').map(|c| c.replace('\r', "").replace('\n', " ")).collect();
        let c = |i: usize| campos.get(i).map(|s| s.as_str()).unwrap_or("");
        match campos[0].trim() {
            "V" => {
                programa = c(3).split('\\').next().unwrap_or("").trim().to_string();
                certificacion = c(7).trim() == "3";
                numero_cert = c(8).trim().to_string();
            }
            "C" => {
                let codigos: Vec<&str> = c(1).split('\\').map(str::trim).filter(|s| !s.is_empty()).collect();
                let Some(primero) = codigos.first() else { continue };
                let con = Concepto {
                    codigo: limpio(primero),
                    unidad: c(2).trim().to_string(),
                    resumen: c(3).trim().to_string(),
                    precio: n(c(4).split('\\').next().unwrap_or("")),
                    tipo: c(6).trim().to_string(),
                };
                for cod in codigos {
                    l.conceptos.insert(limpio(cod), con.clone());
                    if cod.ends_with("##") {
                        raiz_cod.get_or_insert_with(|| limpio(cod));
                    } else if cod.ends_with('#') {
                        l.capitulos.insert(limpio(cod));
                    }
                }
            }
            // ~D cambia la descomposición entera; ~Y le añade líneas. Se lee el campo 3 (con los
            // porcentajes) y, si no viene, el 2.
            t @ ("D" | "Y") => {
                let padre = limpio(c(1));
                if padre.is_empty() {
                    continue;
                }
                let mut lineas = lineas_d(c(3), true, &mut l.capitulos);
                if lineas.is_empty() {
                    lineas = lineas_d(c(2), false, &mut l.capitulos);
                }
                if !l.desc.contains_key(&padre) {
                    orden_desc.push(padre.clone());
                }
                if t == "D" {
                    l.desc.insert(padre, lineas);
                } else {
                    l.desc.entry(padre).or_default().extend(lineas);
                }
            }
            // ~M pone la medición; ~N le añade líneas.
            t @ ("M" | "N") => {
                let par: Vec<String> = c(1).split('\\').map(limpio).collect();
                let clave = if par.len() >= 2 { format!("{}\\{}", par[0], par[1]) } else { format!("\\{}", par.first().cloned().unwrap_or_default()) };
                let nueva = Medicion { total: n(c(3)), lineas: lineas_m(c(4)), etiqueta: c(5).trim().to_string() };
                let m = match (t, l.med.remove(&clave)) {
                    ("N", Some(vieja)) => Medicion {
                        total: Some(vieja.total.unwrap_or(0.0) + nueva.total.unwrap_or(0.0)),
                        lineas: vieja.lineas.into_iter().chain(nueva.lineas).collect(),
                        etiqueta: if vieja.etiqueta.is_empty() { nueva.etiqueta } else { vieja.etiqueta },
                    },
                    _ => nueva,
                };
                l.med.insert(clave, m);
            }
            "T" => {
                l.textos.insert(limpio(c(1)), c(2).trim().to_string());
            }
            _ => {}
        }
    }
    let raiz = raiz_cod
        .filter(|r| l.desc.contains_key(r) || l.conceptos.contains_key(r))
        .or_else(|| orden_desc.iter().find(|k| !l.desc.values().any(|ls| ls.iter().any(|h| &h.codigo == *k))).cloned())
        .ok_or("El BC3 no tiene una raíz (un código que acabe en ##)")?;
    l.capitulos.remove(&raiz);
    l.raiz = raiz.clone();
    let (hijos, total) = l.calcula(&raiz);
    let con = l.conceptos.get(&raiz).cloned();
    let nodo_raiz = Nodo {
        codigo: raiz.clone(),
        resumen: con.as_ref().map(|c| c.resumen.clone()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| raiz.clone()),
        cantidad: 1.0,
        precio: total,
        es_capitulo: true,
        hijos,
        texto: l.textos.get(&raiz).cloned().unwrap_or_default(),
        ..Default::default()
    };
    // Las partidas: lo que cuelga de un capítulo y no es capítulo.
    fn cuenta(nd: &Nodo) -> usize {
        if !nd.es_capitulo { 1 } else { nd.hijos.iter().map(cuenta).sum() }
    }
    Ok(Obra {
        titulo: nodo_raiz.resumen.clone(),
        programa,
        partidas: nodo_raiz.hijos.iter().map(cuenta).sum(),
        certificacion,
        numero_certificacion: numero_cert,
        total_del_archivo: con.and_then(|c| c.precio),
        raiz: nodo_raiz,
    })
}

// ----------------------------------------------------------------------------- las expresiones

/// **Las expresiones de las mediciones** (`~M`, tipo 3): `+ - * / ^`, paréntesis, las variables `a b c d`
/// (unidades, largo, ancho, alto), `p` (π) y las funciones del anexo 2 de la norma (ABS, INT, ROUND, SQRT,
/// SIN, COS, TAN…, en grados). Lo que no se entiende vale `None`.
pub fn expresion_valor(e: &str, a: f64, b: f64, c: f64, d: f64) -> Option<f64> {
    let s: Vec<char> = e.to_lowercase().chars().collect();
    let mut p = Expr { s, i: 0, vars: [a, b, c, d] };
    let v = p.suma()?;
    (p.fin() && v.is_finite()).then_some(v)
}

struct Expr {
    s: Vec<char>,
    i: usize,
    vars: [f64; 4],
}

impl Expr {
    fn blancos(&mut self) {
        while self.i < self.s.len() && self.s[self.i] == ' ' {
            self.i += 1;
        }
    }
    fn fin(&mut self) -> bool {
        self.blancos();
        self.i >= self.s.len()
    }
    fn ve(&mut self, c: char) -> bool {
        self.blancos();
        if self.i < self.s.len() && self.s[self.i] == c {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn suma(&mut self) -> Option<f64> {
        let mut v = self.producto()?;
        loop {
            if self.ve('+') {
                v += self.producto()?;
            } else if self.ve('-') {
                v -= self.producto()?;
            } else {
                return Some(v);
            }
        }
    }
    fn producto(&mut self) -> Option<f64> {
        let mut v = self.potencia()?;
        loop {
            if self.ve('*') {
                v *= self.potencia()?;
            } else if self.ve('/') {
                v /= self.potencia()?;
            } else {
                return Some(v);
            }
        }
    }
    fn potencia(&mut self) -> Option<f64> {
        let b = self.unario()?;
        if self.ve('^') { Some(b.powf(self.potencia()?)) } else { Some(b) }
    }
    fn unario(&mut self) -> Option<f64> {
        if self.ve('-') {
            Some(-self.unario()?)
        } else if self.ve('+') {
            self.unario()
        } else {
            self.atomo()
        }
    }
    fn atomo(&mut self) -> Option<f64> {
        self.blancos();
        if self.ve('(') {
            let v = self.suma()?;
            return self.ve(')').then_some(v);
        }
        let ini = self.i;
        if self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || self.s[self.i] == '.') {
            while self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || self.s[self.i] == '.') {
                self.i += 1;
            }
            return self.s[ini..self.i].iter().collect::<String>().parse().ok();
        }
        while self.i < self.s.len() && self.s[self.i].is_alphanumeric() {
            self.i += 1;
        }
        let nombre: String = self.s[ini..self.i].iter().collect();
        if nombre.is_empty() {
            return None;
        }
        if self.ve('(') {
            let mut args = Vec::new();
            if !self.ve(')') {
                loop {
                    args.push(self.suma()?);
                    if !self.ve(',') {
                        break;
                    }
                }
                if !self.ve(')') {
                    return None;
                }
            }
            let x = *args.first()?;
            let g = std::f64::consts::PI / 180.0;
            return Some(match nombre.as_str() {
                "abs" => x.abs(),
                "int" => x.trunc(),
                "sqrt" => x.sqrt(),
                "round" => {
                    let k = 10f64.powi(args.get(1).copied().unwrap_or(0.0) as i32);
                    (x * k).round() / k
                }
                "sin" => (x * g).sin(),
                "cos" => (x * g).cos(),
                "tan" => (x * g).tan(),
                "asin" => x.asin() / g,
                "acos" => x.acos() / g,
                "atan" => x.atan() / g,
                "atan2" => args.get(1)?.atan2(x) / g,
                _ => return None,
            });
        }
        match nombre.as_str() {
            "a" => Some(self.vars[0]),
            "b" => Some(self.vars[1]),
            "c" => Some(self.vars[2]),
            "d" => Some(self.vars[3]),
            "p" => Some(std::f64::consts::PI),
            _ => None,
        }
    }
}

// ----------------------------------------------------------------------------- la página

fn m(v: Option<f64>, dec: usize) -> String {
    v.map(|x| importe(x, dec)).unwrap_or_default()
}

/// El número de cada fila: la etiqueta que imprimió el programa (la de `~M`) o una por orden.
fn numero_de(nd: &Nodo, calculado: &str) -> String {
    nd.medicion.as_ref().map(|m| m.etiqueta.trim().to_string()).filter(|e| !e.is_empty()).unwrap_or_else(|| calculado.to_string())
}

fn subtitulo(o: &Obra) -> String {
    let que = if o.certificacion {
        format!("Certificación{} (valorización)", if o.numero_certificacion.is_empty() { String::new() } else { format!(" n.º {}", o.numero_certificacion) })
    } else {
        "Presupuesto".into()
    };
    format!("{que} BC3{} · {} partidas", if o.programa.is_empty() { String::new() } else { format!(" · hecho con {}", o.programa) }, o.partidas)
}

/// **La página del presupuesto**: el total y cada capítulo, y el árbol con código, descripción, unidad,
/// metrado, precio unitario y parcial; debajo de cada partida, su medición y sus recursos, que se
/// despliegan tocando (`<details>`, sin JavaScript). Con modo noche.
pub fn obra_a_html(o: &Obra) -> String {
    let mut s = String::new();
    fn fila(s: &mut String, nd: &Nodo, nivel: usize, calculado: &str) {
        let numero = esc(&numero_de(nd, calculado));
        if nd.es_capitulo {
            s.push_str(&format!(
                r#"<tr class="cap n{nivel}"><td class="cod">{numero}</td><td class="des" colspan="4" style="padding-left:{}px">{}</td><td class="r">{}</td></tr>"#,
                6 + nivel * 14,
                esc(&nd.resumen),
                importe(nd.importe(), 2)
            ));
            s.push('\n');
            for (i, h) in nd.hijos.iter().enumerate() {
                let sub = if numero.is_empty() { format!("{}", i + 1) } else { format!("{numero}.{:02}", i + 1) };
                fila(s, h, nivel + 1, &sub);
            }
        } else {
            let mut detalle = String::new();
            if !nd.texto.trim().is_empty() {
                detalle.push_str(&format!(r#"<p class="txt">{}</p>"#, esc(&nd.texto)));
            }
            if let Some(med) = nd.medicion.as_ref().filter(|m| !m.lineas.is_empty()) {
                detalle.push_str(r#"<table class="med"><tr><th>Medición</th><th>Ud.</th><th>Largo</th><th>Ancho</th><th>Alto</th><th>Parcial</th></tr>"#);
                for l in &med.lineas {
                    let com = match l.tipo.as_str() {
                        "1" => "<i>Subtotal</i>".to_string(),
                        "2" => "<i>Subtotal acumulado</i>".to_string(),
                        _ => esc(&l.comentario),
                    };
                    detalle.push_str(&format!(
                        "<tr><td>{com}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                        m(l.unidades, 2),
                        m(l.largo, 2),
                        m(l.ancho, 2),
                        m(l.alto, 2),
                        m(l.parcial, 2)
                    ));
                }
                detalle.push_str("</table>");
            }
            if !nd.hijos.is_empty() {
                detalle.push_str(r#"<table class="med"><tr><th>Recurso</th><th>Ud.</th><th>Cantidad</th><th>Precio</th><th>Parcial</th></tr>"#);
                for h in &nd.hijos {
                    detalle.push_str(&format!(
                        "<tr><td>{} · {}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                        esc(&h.codigo),
                        esc(&h.resumen),
                        esc(&h.unidad),
                        importe(h.cantidad, 4),
                        importe(h.precio, 2),
                        importe(h.importe(), 2)
                    ));
                }
                detalle.push_str("</table>");
            }
            let desc = if detalle.is_empty() { esc(&nd.resumen) } else { format!("<details><summary>{}</summary>{detalle}</details>", esc(&nd.resumen)) };
            s.push_str(&format!(
                r#"<tr class="par"><td class="cod">{numero}</td><td class="des" style="padding-left:{}px">{desc}</td><td>{}</td><td class="r">{}</td><td class="r">{}</td><td class="r">{}</td></tr>"#,
                6 + nivel * 14,
                esc(&nd.unidad),
                importe(nd.cantidad, 2),
                importe(nd.precio, 2),
                importe(nd.importe(), 2)
            ));
            s.push('\n');
        }
    }
    for (i, h) in o.raiz.hijos.iter().enumerate() {
        fila(&mut s, h, 0, &format!("{:02}", i + 1));
    }
    let total = o.raiz.importe();
    let resumen: String = o
        .raiz
        .hijos
        .iter()
        .filter(|c| c.es_capitulo)
        .map(|c| {
            let pct = if total > 0.0 { c.importe() / total * 100.0 } else { 0.0 };
            format!(r#"<div class="cr"><span>{}</span><b>{}</b><i style="width:{pct:.1}%"></i></div>"#, esc(&c.resumen), importe(c.importe(), 2))
        })
        .collect();
    let aviso = if o.descuadre() {
        format!(r#"<span class="av">El archivo dice {}: alguna partida no trae su descomposición completa.</span>"#, m(o.total_del_archivo, 2))
    } else {
        String::new()
    };
    format!(
        r#"<!doctype html><html lang="es"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>{titulo}</title><style>
:root{{--tx:#1d1d22;--fondo:#fff;--suave:#6b6b76;--tot:#eef3ff;--cr:#f6f7fa;--cab:#eef0f6;--linea:#eceef3;--linea2:#d6d8e2;--cap:#f4f6fb;--cap0:#e8ecf8;--med:#fafbfd;--acento:#3b5bdb;--aviso:#b45309}}
@media (prefers-color-scheme:dark){{:root{{--tx:#e8e8ee;--fondo:#16171c;--suave:#9a9aa8;--tot:#1f2740;--cr:#22242c;--cab:#23252e;--linea:#2a2c35;--linea2:#373a46;--cap:#1d2029;--cap0:#232a3d;--med:#1b1d24;--acento:#8ea2ff;--aviso:#f0a35a}}}}
body{{font:14px/1.4 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;margin:0;padding:18px;color:var(--tx);background:var(--fondo)}}
h1{{font-size:22px;margin:0 0 4px}} .sub{{color:var(--suave);font-size:13px;margin-bottom:14px}}
.tot{{background:var(--tot);border-radius:14px;padding:14px 16px;margin-bottom:14px}} .tot b{{font-size:26px;display:block}} .tot span{{color:var(--suave);font-size:12px}} .tot .av{{display:block;color:var(--aviso);margin-top:4px}}
.cr{{position:relative;display:flex;justify-content:space-between;gap:10px;padding:7px 10px;margin:4px 0;border-radius:8px;background:var(--cr);overflow:hidden;font-size:13px}}
.cr i{{position:absolute;left:0;bottom:0;height:3px;background:var(--acento)}} .cr span{{flex:1}}
table{{border-collapse:collapse;width:100%}} th{{background:var(--cab);text-align:left;font-size:12px;padding:6px;border-bottom:1px solid var(--linea2);position:sticky;top:0}}
td{{padding:6px;border-bottom:1px solid var(--linea);vertical-align:top}} td.r{{text-align:right;white-space:nowrap}} td.cod{{color:var(--suave);font-size:12px;white-space:nowrap}}
tr.cap td{{font-weight:700;background:var(--cap)}} tr.cap.n0 td{{background:var(--cap0)}}
summary{{cursor:pointer}} details[open] summary{{font-weight:600}} .txt{{color:var(--suave);font-size:13px;margin:6px 0}}
table.med{{margin:6px 0 2px;font-size:12px;background:var(--med)}} table.med th{{position:static}} table.med td{{padding:3px 6px}}
@media print{{th{{position:static}}}}
</style></head><body>
<h1>{titulo}</h1><div class="sub">{sub}</div>
<div class="tot"><b>{total}</b><span>{que}</span>{aviso}</div>
{resumen}
<table><thead><tr><th>Ítem</th><th>Descripción</th><th>Und.</th><th>Metrado</th><th>P. unit.</th><th>Parcial</th></tr></thead><tbody>
{s}</tbody></table>
</body></html>"#,
        titulo = esc(&o.titulo),
        sub = esc(&subtitulo(o)),
        total = importe(total, 2),
        que = if o.certificacion { "Valorizado (lo certificado)" } else { "Presupuesto total (costo directo)" },
    )
}

/// **La tabla del presupuesto** para hojas de cálculo: capítulos y partidas con su número, unidad,
/// metrado, precio y parcial (los recursos no; sí el total al final).
pub fn obra_a_tabla(o: &Obra) -> Vec<Vec<String>> {
    let mut v = vec![["Ítem", "Código", "Descripción", "Und.", "Metrado", "P. unit.", "Parcial", "Nivel", "Capítulo"].iter().map(|s| s.to_string()).collect()];
    let num = |x: f64, d: usize| {
        let s = format!("{:.*}", d, x);
        if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
    };
    fn bajar(v: &mut Vec<Vec<String>>, nd: &Nodo, nivel: usize, calculado: &str, num: &dyn Fn(f64, usize) -> String) {
        let numero = numero_de(nd, calculado);
        if nd.es_capitulo {
            v.push(vec![numero.clone(), nd.codigo.clone(), nd.resumen.clone(), String::new(), String::new(), String::new(), num(nd.importe(), 2), nivel.to_string(), "Sí".into()]);
            for (i, h) in nd.hijos.iter().enumerate() {
                let sub = if numero.is_empty() { format!("{}", i + 1) } else { format!("{numero}.{:02}", i + 1) };
                bajar(v, h, nivel + 1, &sub, num);
            }
        } else {
            v.push(vec![
                numero,
                nd.codigo.clone(),
                nd.resumen.clone(),
                nd.unidad.clone(),
                num(nd.cantidad, 4),
                num(nd.precio, 2),
                num(nd.importe(), 2),
                nivel.to_string(),
                "No".into(),
            ]);
        }
    }
    for (i, h) in o.raiz.hijos.iter().enumerate() {
        bajar(&mut v, h, 0, &format!("{:02}", i + 1), &num);
    }
    v.push(vec![
        String::new(),
        o.raiz.codigo.clone(),
        if o.certificacion { "Total valorizado".into() } else { "Costo directo".into() },
        String::new(),
        String::new(),
        String::new(),
        num(o.raiz.importe(), 2),
        String::new(),
        String::new(),
    ]);
    v
}

// ----------------------------------------------------------------------------- las hojas

/// Una fila de la impresión.
enum FilaImpresa {
    Capitulo { numero: String, texto: Vec<String>, importe: f64, nivel: usize },
    Partida { numero: String, texto: Vec<String>, unidad: String, cantidad: f64, precio: f64, importe: f64, nivel: usize },
    Total { texto: String, importe: f64 },
    Titulo(String),
    Resumen { texto: String, importe: f64, pct: f64 },
}

/// Parte un texto en renglones de `max` puntos (por palabras; una palabra larga se corta).
fn partir<M: Medidor>(m: &M, s: &str, l: &Letra, max: f32) -> Vec<String> {
    let mut v = Vec::new();
    let mut actual = String::new();
    for p in s.split_whitespace() {
        let prueba = if actual.is_empty() { p.to_string() } else { format!("{actual} {p}") };
        if m.ancho(&prueba, l) <= max || actual.is_empty() {
            actual = prueba;
        } else {
            v.push(std::mem::take(&mut actual));
            actual = p.to_string();
        }
        // Una palabra que sola no cabe: se corta por letras.
        while m.ancho(&actual, l) > max && actual.chars().count() > 1 {
            let cs: Vec<char> = actual.chars().collect();
            let mut k = cs.len() - 1;
            while k > 1 && m.ancho(&cs[..k].iter().collect::<String>(), l) > max {
                k -= 1;
            }
            v.push(cs[..k].iter().collect());
            actual = cs[k..].iter().collect();
        }
    }
    if !actual.is_empty() || v.is_empty() {
        v.push(actual);
    }
    v
}

/// **El presupuesto imprimible** (A4 vertical): título y total, la tabla de capítulos y partidas (ítem,
/// descripción en varios renglones, unidad, metrado, precio unitario y parcial; los capítulos con su
/// subtotal), el costo directo y el resumen por capítulos con su porcentaje; cabecera repetida y
/// «Página N de M».
pub fn obra_a_hojas(o: &Obra) -> Hojas {
    obra_a_hojas_con(o, Libreria::global())
}

pub fn obra_a_hojas_con<M: Medidor>(o: &Obra, medidor: &M) -> Hojas {
    let (w, h, mg) = (595.28f32, 841.89f32, 36.0f32);
    let fam = "Arial";
    let normal = Letra::nueva(fam, 8.0);
    let negrita = Letra { negrita: true, ..normal.clone() };
    let pequena = Letra::nueva(fam, 7.0);
    let titulo_l = Letra { negrita: true, ..Letra::nueva(fam, 14.0) };
    let sub_l = Letra::nueva(fam, 8.5);
    let negro = Color::rgb(0x1d, 0x1d, 0x22);
    let gris = Color::rgb(0x6b, 0x6b, 0x76);
    let linea = Color::rgb(0xd5, 0xd9, 0xe2);
    let cab = Color::rgb(0xe8, 0xeb, 0xf2);
    let cap0 = Color::rgb(0xe3, 0xe8, 0xf5);
    let cap1 = Color::rgb(0xf1, 0xf3, 0xf9);
    let pad = 3.0;
    // Las columnas.
    let c_item = medidor.ancho("01.01.01.01", &normal) + 2.0 * pad;
    let c_und = medidor.ancho("glb.", &normal).max(medidor.ancho("Und.", &negrita)) + 2.0 * pad + 4.0;
    let c_num = medidor.ancho("999,999.99", &normal) + 2.0 * pad;
    let c_par = medidor.ancho("99,999,999.99", &negrita) + 2.0 * pad;
    let c_des = w - 2.0 * mg - c_item - c_und - 2.0 * c_num - c_par;
    let xs = [mg, mg + c_item, mg + c_item + c_des, mg + c_item + c_des + c_und, mg + c_item + c_des + c_und + c_num, mg + c_item + c_des + c_und + 2.0 * c_num];
    let fin_x = w - mg;
    let sangria = 8.0;

    // Las filas, en orden.
    let mut filas: Vec<FilaImpresa> = Vec::new();
    fn bajar<M: Medidor>(f: &mut Vec<FilaImpresa>, nd: &Nodo, nivel: usize, calculado: &str, m: &M, l: &Letra, lb: &Letra, ancho: f32, sangria: f32) {
        let numero = numero_de(nd, calculado);
        let max = ancho - 6.0 - nivel.min(6) as f32 * sangria;
        if nd.es_capitulo {
            f.push(FilaImpresa::Capitulo { numero: numero.clone(), texto: partir(m, &nd.resumen, lb, max), importe: nd.importe(), nivel });
            for (i, h) in nd.hijos.iter().enumerate() {
                let sub = if numero.is_empty() { format!("{}", i + 1) } else { format!("{numero}.{:02}", i + 1) };
                bajar(f, h, nivel + 1, &sub, m, l, lb, ancho, sangria);
            }
        } else {
            f.push(FilaImpresa::Partida {
                numero,
                texto: partir(m, &nd.resumen, l, max),
                unidad: nd.unidad.clone(),
                cantidad: nd.cantidad,
                precio: nd.precio,
                importe: nd.importe(),
                nivel,
            });
        }
    }
    for (i, nd) in o.raiz.hijos.iter().enumerate() {
        bajar(&mut filas, nd, 0, &format!("{:02}", i + 1), medidor, &normal, &negrita, c_des, sangria);
    }
    let total = o.raiz.importe();
    filas.push(FilaImpresa::Total { texto: if o.certificacion { "TOTAL VALORIZADO".into() } else { "COSTO DIRECTO".into() }, importe: total });
    let capitulos: Vec<&Nodo> = o.raiz.hijos.iter().filter(|c| c.es_capitulo).collect();
    if capitulos.len() > 1 {
        filas.push(FilaImpresa::Titulo("Resumen por capítulos".into()));
        for c in capitulos {
            filas.push(FilaImpresa::Resumen { texto: c.resumen.clone(), importe: c.importe(), pct: if total > 0.0 { c.importe() / total * 100.0 } else { 0.0 } });
        }
    }
    let renglon = 10.5f32;
    let alto_de = |f: &FilaImpresa| -> f32 {
        match f {
            FilaImpresa::Capitulo { texto, .. } | FilaImpresa::Partida { texto, .. } => texto.len() as f32 * renglon + 4.0,
            FilaImpresa::Total { .. } => renglon + 8.0,
            FilaImpresa::Titulo(_) => renglon + 18.0,
            FilaImpresa::Resumen { .. } => renglon + 3.0,
        }
    };

    // La paginación.
    let cab_y = mg + 52.0;
    let alto_cab = 16.0;
    let pie_y = h - mg - 14.0;
    let mut hojas: Vec<Vec<usize>> = vec![Vec::new()];
    let mut y = cab_y + alto_cab;
    for (i, f) in filas.iter().enumerate() {
        let a = alto_de(f);
        // Un capítulo no se queda solo al pie: con al menos la fila siguiente.
        let siguiente = if matches!(f, FilaImpresa::Capitulo { .. } | FilaImpresa::Titulo(_)) { filas.get(i + 1).map(alto_de).unwrap_or(0.0) } else { 0.0 };
        if y + a + siguiente > pie_y - 4.0 && !hojas.last().unwrap().is_empty() {
            hojas.push(Vec::new());
            y = cab_y + alto_cab;
        }
        hojas.last_mut().unwrap().push(i);
        y += a;
    }
    let total_hojas = hojas.len();
    let subt = subtitulo(o);
    let mut paginas = Vec::new();
    for (k, idx) in hojas.iter().enumerate() {
        let mut els: Vec<Elemento> = Vec::new();
        let mut texto = |els: &mut Vec<Elemento>, x: f32, y: f32, s: &str, l: &Letra, c: Color| -> f32 {
            if s.is_empty() {
                return 0.0;
            }
            let ancho = medidor.ancho(s, l);
            els.push(Elemento::Texto(Texto {
                x,
                y,
                letra: l.clone(),
                color: c,
                texto: s.to_string(),
                subrayado: None,
                tachado: false,
                espaciado: 0.0,
                extra_espacio: 0.0,
                ancho,
                campo: None,
                enlace: None,
            }));
            ancho
        };
        let der = |els: &mut Vec<Elemento>, texto: &mut dyn FnMut(&mut Vec<Elemento>, f32, f32, &str, &Letra, Color) -> f32, x: f32, y: f32, s: &str, l: &Letra, c: Color| {
            let a = medidor.ancho(s, l);
            texto(els, x - a, y, s, l, c);
        };
        let rect = |els: &mut Vec<Elemento>, x: f32, y: f32, w_: f32, h_: f32, c: Color| {
            els.push(Elemento::Rect { rect: Rect::nuevo(x, y, w_, h_), relleno: Some(Relleno::Solido(c)), borde: None });
        };
        let raya = |els: &mut Vec<Elemento>, x1: f32, y1: f32, x2: f32, y2: f32, c: Color, g: f32| {
            els.push(Elemento::Linea { desde: (x1, y1), hasta: (x2, y2), trazo: Trazo::solido(c, g) });
        };
        // El título y el total.
        texto(&mut els, mg, mg + 14.0, &o.titulo, &titulo_l, negro);
        texto(&mut els, mg, mg + 28.0, &subt, &sub_l, gris);
        let tot = format!("{}  {}", if o.certificacion { "Valorizado" } else { "Total" }, importe(total, 2));
        der(&mut els, &mut texto, fin_x, mg + 28.0, &tot, &Letra { negrita: true, ..sub_l.clone() }, negro);
        if o.descuadre() {
            let aviso = format!("El archivo dice {}: alguna partida no trae su descomposición completa.", m(o.total_del_archivo, 2));
            texto(&mut els, mg, mg + 40.0, &aviso, &pequena, Color::rgb(0xb4, 0x53, 0x09));
        }
        // La cabecera de la tabla.
        rect(&mut els, mg, cab_y, fin_x - mg, alto_cab, cab);
        let bc = cab_y + alto_cab / 2.0 + 8.0 * 0.36;
        texto(&mut els, xs[0] + pad, bc, "Ítem", &negrita, negro);
        texto(&mut els, xs[1] + pad, bc, "Descripción", &negrita, negro);
        texto(&mut els, xs[2] + pad, bc, "Und.", &negrita, negro);
        der(&mut els, &mut texto, xs[4] - pad, bc, "Metrado", &negrita, negro);
        der(&mut els, &mut texto, xs[5] - pad, bc, "P. unit.", &negrita, negro);
        der(&mut els, &mut texto, fin_x - pad, bc, "Parcial", &negrita, negro);
        let mut y = cab_y + alto_cab;
        for &i in idx {
            let f = &filas[i];
            let a = alto_de(f);
            let b0 = y + 2.0 + renglon * 0.72;
            match f {
                FilaImpresa::Capitulo { numero, texto: t, importe: im, nivel } => {
                    rect(&mut els, mg, y, fin_x - mg, a, if *nivel == 0 { cap0 } else { cap1 });
                    texto(&mut els, xs[0] + pad, b0, numero, &negrita, negro);
                    for (r, s) in t.iter().enumerate() {
                        texto(&mut els, xs[1] + pad + (*nivel).min(6) as f32 * sangria, b0 + r as f32 * renglon, s, &negrita, negro);
                    }
                    der(&mut els, &mut texto, fin_x - pad, b0, &importe(*im, 2), &negrita, negro);
                }
                FilaImpresa::Partida { numero, texto: t, unidad, cantidad, precio, importe: im, nivel } => {
                    texto(&mut els, xs[0] + pad, b0, numero, &normal, gris);
                    for (r, s) in t.iter().enumerate() {
                        texto(&mut els, xs[1] + pad + (*nivel).min(6) as f32 * sangria, b0 + r as f32 * renglon, s, &normal, negro);
                    }
                    texto(&mut els, xs[2] + pad, b0, unidad, &normal, negro);
                    der(&mut els, &mut texto, xs[4] - pad, b0, &importe(*cantidad, 2), &normal, negro);
                    der(&mut els, &mut texto, xs[5] - pad, b0, &importe(*precio, 2), &normal, negro);
                    der(&mut els, &mut texto, fin_x - pad, b0, &importe(*im, 2), &normal, negro);
                }
                FilaImpresa::Total { texto: t, importe: im } => {
                    raya(&mut els, mg, y + 2.0, fin_x, y + 2.0, negro, 0.8);
                    let b = y + 6.0 + renglon * 0.72;
                    der(&mut els, &mut texto, xs[5] - pad, b, t, &negrita, negro);
                    der(&mut els, &mut texto, fin_x - pad, b, &importe(*im, 2), &negrita, negro);
                }
                FilaImpresa::Titulo(t) => {
                    texto(&mut els, mg, y + 14.0 + renglon * 0.72, t, &Letra { negrita: true, ..Letra::nueva(fam, 10.0) }, negro);
                }
                FilaImpresa::Resumen { texto: t, importe: im, pct } => {
                    let b = y + 1.5 + renglon * 0.72;
                    let s = if medidor.ancho(t, &normal) > xs[4] - xs[1] { partir(medidor, t, &normal, xs[4] - xs[1] - 8.0)[0].clone() + "…" } else { t.clone() };
                    texto(&mut els, xs[1] + pad, b, &s, &normal, negro);
                    der(&mut els, &mut texto, xs[5] - pad, b, &format!("{} %", crate::numero(*pct, 2)), &normal, gris);
                    der(&mut els, &mut texto, fin_x - pad, b, &importe(*im, 2), &normal, negro);
                    let barra = (xs[5] - xs[4] - 2.0 * pad) * (*pct as f32 / 100.0).clamp(0.0, 1.0);
                    rect(&mut els, xs[1] + pad, y + a - 2.0, barra * 2.0, 1.2, Color::rgb(0x3b, 0x5b, 0xdb));
                }
            }
            if matches!(f, FilaImpresa::Partida { .. } | FilaImpresa::Capitulo { .. } | FilaImpresa::Resumen { .. }) {
                raya(&mut els, mg, y + a, fin_x, y + a, linea, 0.4);
            }
            y += a;
        }
        // El pie.
        raya(&mut els, mg, pie_y, fin_x, pie_y, linea, 0.6);
        texto(&mut els, mg, pie_y + 10.0, &o.titulo, &pequena, gris);
        der(&mut els, &mut texto, fin_x, pie_y + 10.0, &format!("Página {} de {}", k + 1, total_hojas), &pequena, negro);
        paginas.push(Arc::new(Pagina { ancho: w, alto: h, fondo: Some(Relleno::Solido(Color::BLANCO)), elementos: els, numero: (k + 1) as u32 }));
    }
    Hojas {
        paginas,
        recursos: Recursos::nuevo(),
        meta: Meta {
            titulo: Some(o.titulo.clone()),
            autor: None,
            asunto: Some(subt),
            creador: Some("Universal Converter PROMAX".into()),
            idioma: Some("es".into()),
        },
        origen: Origen::Otro,
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn lee(s: &str) -> Obra {
        leer_bc3(&encoding_rs::WINDOWS_1252.encode(s).0).unwrap()
    }

    /// `ObraTest.presupuestoBc3` de PixPin.
    #[test]
    fn presupuesto_bc3() {
        let bc3 = r"~V|S10|FIEBDC-3/2016|S10 Costos y Presupuestos||ANSI||3|
~C|OBRA##||Vivienda multifamiliar|||0|
~C|01#||Obras provisionales|||0|
~C|02#||Concreto armado|||0|
~C|01.01|glb|Cartel de obra|1500.00||0|
~C|02.01|m3|Concreto f'c=210 kg/cm² en zapatas||||
~C|MO01|hh|Operario|25.50||1|
~C|MA01|bol|Cemento portland|30.00||3|
~D|OBRA##|01#\1\1\02#\1\1\|
~D|01#|01.01\1\1\|
~D|02#|02.01\1\12.5\|
~D|02.01|MO01\1\2\MA01\1\9.73\|
~M|02#\02.01||12.50|\Z-1\2\1.5\1.5\0.6\\Z-2\3\1.5\1.5\0.6\|
~T|02.01|Incluye vaciado y curado.|
";
        let o = lee(bc3);
        assert_eq!(o.titulo, "Vivienda multifamiliar");
        let conc = &o.raiz.hijos[1].hijos[0];
        assert!((conc.cantidad - 12.5).abs() < 0.001);
        assert!((conc.precio - (2.0 * 25.5 + 9.73 * 30.0)).abs() < 0.001); // sin precio propio: el de sus recursos
        assert!((o.raiz.importe() - (1500.0 + 12.5 * (51.0 + 291.9))).abs() < 0.01);
        let med = conc.medicion.as_ref().unwrap();
        assert_eq!(med.lineas.len(), 2);
        assert!((med.lineas[0].parcial.unwrap() - 2.0 * 1.5 * 1.5 * 0.6).abs() < 0.0001);
        let html = obra_a_html(&o);
        assert!(html.contains("Concreto f'c=210 kg/cm² en zapatas"));
        assert!(html.contains("<details>") && html.contains("Z-1") && html.contains("hecho con S10"));
        assert!(o.certificacion && html.contains("Certificación (valorización)"));
        let t = obra_a_tabla(&o);
        assert_eq!(t[0][0], "Ítem");
        assert_eq!(t.last().unwrap()[6], format!("{:.2}", o.raiz.importe()));
        let hojas = obra_a_hojas(&o);
        assert_eq!(hojas.paginas.len(), 1);
    }

    /// Los de `Bc3NormaTest` de PixPin.
    #[test]
    fn porcentaje_sobre_las_lineas_anteriores_con_su_mascara() {
        let o = lee(r"~V|Prueba|FIEBDC-3/2024|Presto 25||ANSI||2|
~C|OBRA##||Obra|||0|
~C|01#||Tabiques|||0|
~C|P1|m2|Tabique de ladrillo||||
~C|OMO1|h|Oficial|20||1|
~C|OMO2|h|Peón|15||1|
~C|MAT1|ud|Ladrillo|0.5||3|
~C|O%N0001|%|Medios auxiliares|||
~C|%CI|%|Costes indirectos|||
~D|OBRA##|01#\\1\|
~D|01#|P1\\10\|
~D|P1|OMO1\\1\OMO2\\2\MAT1\\40\O%N0001\\0.03\%CI\\0.05\|
");
        let p = &o.raiz.hijos[0].hijos[0];
        let pct = p.hijos.iter().find(|x| x.codigo == "O%N0001").unwrap();
        assert!((pct.precio - 50.0).abs() < 1e-9); // solo OMO1 y OMO2: empiezan por O
        assert!((pct.importe() - 1.5).abs() < 1e-9);
        let ci = p.hijos.iter().find(|x| x.codigo == "%CI").unwrap();
        assert!((ci.precio - (20.0 + 30.0 + 20.0 + 1.5)).abs() < 1e-9); // sin máscara: todas las anteriores
        assert!((p.precio - 71.5 * 1.05).abs() < 1e-9);
        assert!((o.raiz.importe() - 10.0 * 71.5 * 1.05).abs() < 1e-9);
        assert_eq!(o.partidas, 1);
    }

    #[test]
    fn campo3_con_codigos_de_porcentaje_y_capitulos_sin_almohadilla() {
        let o = lee(r"~V||FIEBDC-3/2016\150126|TCQ 6.2||ANSI||2||||
~C|R##||Raíz|||0|
~C|CAP#||Capítulo|||0|
~C|U1|m3|Hormigón||||
~C|A|h|Mano de obra|10||1|
~C|B|t|Cemento|100||3|
~C|PCT1|%|Pérdidas|||
~D|R|CAP\\\\|
~D|CAP|U1\1\2\|
~D|U1||A\1\1\PCT1;\B\1\1\\PCT1\1\0.1\\|
");
        assert_eq!(o.raiz.hijos.len(), 1);
        let cap = &o.raiz.hijos[0];
        assert!(cap.es_capitulo);
        let u = &cap.hijos[0];
        assert!((u.cantidad - 2.0).abs() < 1e-9);
        assert!((u.hijos.iter().find(|x| x.codigo == "PCT1").unwrap().precio - 10.0).abs() < 1e-9); // solo la línea A
        assert!((u.precio - 111.0).abs() < 1e-9);
        assert!((o.raiz.importe() - 222.0).abs() < 1e-9);
    }

    #[test]
    fn multilinea_arquimedes_nulos_y_fin_de_archivo() {
        let texto = "~V|CYPE INGENIEROS, S.A.|FIEBDC-3/2012|ARQUIMEDES||ANSI|Presupuesto|2|\r\n~C|Q##||Vivienda|||0|\r\n~C|C1#||Uno|||0|\r\n~C|C2#||Dos|||0|\r\n~C|X|ud|Equis|7||0|\r\n~D|Q##\r\n|C1#\\\\1\r\n\\C2#\\\\1\r\n\\|\r\n~D|C1#\r\n|X\\\\3\r\n\\|\r\n~D|C2#|X\\\\1\\|\r\n\u{1A}";
        let con_nulos: String = texto.chars().flat_map(|c| [c, '\0']).collect();
        for t in [texto.to_string(), con_nulos] {
            let o = lee(&t);
            assert_eq!(o.raiz.hijos.iter().map(|h| h.resumen.as_str()).collect::<Vec<_>>(), vec!["Uno", "Dos"]);
            assert!((o.raiz.importe() - 28.0).abs() < 1e-9);
            assert_eq!(o.programa, "ARQUIMEDES");
        }
    }

    #[test]
    fn anadir_descomposicion_y_mediciones_subtotales_y_expresiones() {
        let lineas_x = ["", "Sala", "2", "3", "1", "", "1", "", "", "", "", "", "3", "a*b/2", "4", "3", "", ""].join("\\") + "\\";
        let s = format!(
            r"~V||FIEBDC-3/2020|Presto||ANSI||3|2|
~C|R##||Raíz|||0|
~C|C1#||Uno|||0|
~C|X|m2|Solera|10||0|
~C|Y|m|Zócalo|5||0|
~D|R##|C1#\\1\|
~D|C1#|X\\1\|
~Y|C1#|Y\\4\|
~M|C1#\X|1\1\|12|{lineas_x}|2.10|
~N|C1#\X|1\1\|0||
~M|C1#\Y|1\2\|4|\Pasillo\\4\\\|
~M|R\C1#|1\|1||A-27b|
"
        );
        let o = lee(&s);
        let c1 = &o.raiz.hijos[0];
        assert_eq!(c1.hijos[1].codigo, "Y"); // ~Y añadió la línea
        let x = &c1.hijos[0];
        let l = &x.medicion.as_ref().unwrap().lineas;
        assert!((l[0].parcial.unwrap() - 6.0).abs() < 1e-9); // 2 × 3 × 1
        assert!((l[1].parcial.unwrap() - 6.0).abs() < 1e-9);
        assert_eq!(l[1].tipo, "1"); // subtotal parcial
        assert!((l[2].parcial.unwrap() - 6.0).abs() < 1e-9); // a*b/2 con a=4, b=3
        assert!((x.cantidad - 12.0).abs() < 1e-9);
        assert_eq!(x.medicion.as_ref().unwrap().etiqueta, "2.10");
        assert!(o.certificacion);
        assert_eq!(o.numero_certificacion, "2");
        let html = obra_a_html(&o);
        assert!(html.contains(">2.10<") && html.contains(">A-27b<") && html.contains("Certificación n.º 2"));
        assert!((o.raiz.importe() - (12.0 * 10.0 + 4.0 * 5.0)).abs() < 1e-9);
    }

    #[test]
    fn expresiones() {
        assert!((expresion_valor("2*(a+b)", 3.0, 4.0, 0.0, 0.0).unwrap() - 14.0).abs() < 1e-9);
        assert!((expresion_valor("p*a^2", 2.0, 0.0, 0.0, 0.0).unwrap() - std::f64::consts::PI * 4.0).abs() < 1e-9);
        assert!((expresion_valor("SIN(90)", 0.0, 0.0, 0.0, 0.0).unwrap() - 1.0).abs() < 1e-9);
        assert!((expresion_valor("ROUND(3.14159,2)", 0.0, 0.0, 0.0, 0.0).unwrap() - 3.14).abs() < 1e-9);
        assert_eq!(expresion_valor("muro norte", 1.0, 1.0, 1.0, 1.0), None);
    }

    #[test]
    fn juego_de_caracteres_850_por_omision() {
        // «Peón» en 850: ó = 0xA2.
        let mut b = b"~V|X|FIEBDC-3/2016|Prog|||\r\n~C|R##||Pe".to_vec();
        b.push(0xA2);
        b.extend_from_slice(b"n|||0|\r\n~C|A|u|Uno|1||0|\r\n~D|R##|A\\1\\2\\|\r\n");
        let o = leer_bc3(&b).unwrap();
        assert_eq!(o.titulo, "Peón");
        assert!((o.raiz.importe() - 2.0).abs() < 1e-9);
    }
}
