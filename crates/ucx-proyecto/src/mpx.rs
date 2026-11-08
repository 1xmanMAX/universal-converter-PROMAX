//! **MPX** (MS Project 4.0 a 98, «Microsoft Project Exchange»): texto, un registro por línea, campos
//! separados por el carácter que sigue a `MPX` en la cabecera (casi siempre la coma), entre comillas si lo
//! llevan dentro. El número del principio dice qué es la línea:
//!
//! | Registro | Qué es | Lo que se usa |
//! |---|---|---|
//! | `MPX` | cabecera | separador y juego de caracteres (`ANSI`, `437`, `850`) |
//! | `10` | moneda | separadores de miles y de decimales |
//! | `11` | opciones | horas por día |
//! | `12` | fecha y hora | orden de la fecha (0 MDA, 1 DMA, 2 AMD), separadores, am/pm |
//! | `30` | proyecto | título, inicio, fin, autor |
//! | `40`/`41`, `50` | recursos | nombre e ID |
//! | `60`/`61` | qué campos trae cada tarea | los números de campo (los de MPXJ, `MPXTaskField`) |
//! | `70` | una tarea | nombre, EDT, nivel, duración, % , fechas, predecesoras, hito, crítica, resumen… |
//! | `75` | asignación | el recurso de la tarea de antes |
//!
//! Los textos (`Yes`/`Sí`, `FS`/`FC`) y el separador decimal van en el idioma de Project: se aceptan los
//! de inglés, castellano, alemán, francés, italiano y portugués.

use std::collections::HashMap;

use crate::{Fecha, Formato, Juego, Predecesora, Proyecto, Tarea, TipoVinculo};

// Los números de los campos de tarea en el registro 61 (los mismos que MPXJ, `MPXTaskField`).
const NOMBRE: u32 = 1;
const WBS: u32 = 2;
const NIVEL: u32 = 3;
const COSTO: u32 = 30;
const DURACION: u32 = 40;
const AVANCE: u32 = 44;
const COMIENZO: u32 = 50;
const FIN: u32 = 51;
const COMIENZO_TEMPRANO: u32 = 52;
const FIN_TEMPRANO: u32 = 53;
const COMIENZO_REAL: u32 = 58;
const FIN_REAL: u32 = 59;
const PREDECESORAS: u32 = 70;
const NOMBRES_RECURSOS: u32 = 72;
const UID_PREDECESORAS: u32 = 74;
const HITO: u32 = 81;
const CRITICA: u32 = 82;
const ID: u32 = 90;
const HOLGURA_TOTAL: u32 = 94;
const UID: u32 = 98;
const NUMERO_ESQUEMA: u32 = 99;
const RESUMEN: u32 = 120;

/// Los nombres de los campos (registro 60, en inglés) para cuando falta el 61.
fn campo_por_nombre(n: &str) -> Option<u32> {
    Some(match n.trim().to_ascii_lowercase().as_str() {
        "name" | "nombre" => NOMBRE,
        "wbs" | "edt" => WBS,
        "outline level" | "nivel de esquema" => NIVEL,
        "cost" | "costo" => COSTO,
        "duration" | "duración" => DURACION,
        "% complete" | "% completado" => AVANCE,
        "start" | "comienzo" => COMIENZO,
        "finish" | "fin" => FIN,
        "predecessors" | "predecesoras" => PREDECESORAS,
        "resource names" | "nombres de los recursos" => NOMBRES_RECURSOS,
        "unique id predecessors" => UID_PREDECESORAS,
        "milestone" | "hito" => HITO,
        "critical" | "crítico" | "crítica" => CRITICA,
        "id" => ID,
        "total slack" | "margen de demora total" => HOLGURA_TOTAL,
        "unique id" | "id único" => UID,
        "outline number" | "número de esquema" => NUMERO_ESQUEMA,
        "summary" | "resumen" => RESUMEN,
        _ => return None,
    })
}

/// Parte una línea en campos, con comillas (`""` dentro es una comilla).
fn campos(linea: &str, sep: char) -> Vec<String> {
    let mut v = Vec::new();
    let mut actual = String::new();
    let mut comillas = false;
    let mut cs = linea.chars().peekable();
    while let Some(c) = cs.next() {
        if comillas {
            if c == '"' {
                if cs.peek() == Some(&'"') {
                    actual.push('"');
                    cs.next();
                } else {
                    comillas = false;
                }
            } else {
                actual.push(c);
            }
        } else if c == '"' && actual.trim().is_empty() {
            actual.clear();
            comillas = true;
        } else if c == sep {
            v.push(std::mem::take(&mut actual));
        } else {
            actual.push(c);
        }
    }
    v.push(actual);
    v
}

/// Cómo escribe este MPX los números y las fechas.
struct Formatos {
    decimal: char,
    miles: char,
    moneda: String,
    /// 0 MDA, 1 DMA, 2 AMD.
    orden: u32,
    pm: String,
    am: String,
    horas_dia: f64,
    horas_semana: f64,
}

impl Formatos {
    fn numero(&self, s: &str) -> Option<f64> {
        let mut t: String = s.trim().replace(&self.moneda, "");
        if self.miles != self.decimal {
            t = t.replace(self.miles, "");
        }
        let t: String = t.replace(self.decimal, ".").chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-').collect();
        if t.is_empty() { None } else { t.parse().ok() }
    }

    /// `5d`, `40h`, `2.5w`, `1ed`, `30m`, `0d` → días laborables.
    fn duracion(&self, s: &str) -> Option<f64> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        let corte = s.find(|c: char| c.is_alphabetic() || c == '%').unwrap_or(s.len());
        let v = self.numero(&s[..corte])?;
        let u = s[corte..].trim().to_lowercase();
        let u = u.strip_prefix('e').filter(|r| !r.is_empty()).unwrap_or(&u).to_string();
        let hd = self.horas_dia;
        Some(match u.as_str() {
            "m" | "min" => v / 60.0 / hd,
            "h" | "hr" | "hrs" => v / hd,
            "" | "d" | "dy" | "día" | "días" | "t" => v,
            "w" | "wk" | "s" | "sem" => v * self.horas_semana / hd,
            "mo" | "mon" | "ms" | "mes" => v * 20.0,
            "y" | "yr" | "a" => v * 260.0,
            "%" => return None,
            _ => v,
        })
    }

    fn fecha(&self, s: &str) -> Option<Fecha> {
        let s = s.trim();
        if s.is_empty() || s.eq_ignore_ascii_case("NA") || s.eq_ignore_ascii_case("ND") {
            return None;
        }
        let (dp, hp) = match s.split_once(' ') {
            Some((a, b)) => (a, b.trim()),
            None => (s, ""),
        };
        let partes: Vec<i64> = dp.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).filter_map(|x| x.parse().ok()).collect();
        if partes.len() < 3 {
            return None;
        }
        let (mut a, m, d) = match self.orden {
            0 => (partes[2], partes[0], partes[1]),
            2 => (partes[0], partes[1], partes[2]),
            _ => (partes[2], partes[1], partes[0]),
        };
        if a < 100 {
            a += if a < 70 { 2000 } else { 1900 };
        }
        let (mut h, mut mi) = (0i64, 0i64);
        if !hp.is_empty() {
            let num: Vec<i64> = hp.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).filter_map(|x| x.parse().ok()).collect();
            h = *num.first().unwrap_or(&0);
            mi = *num.get(1).unwrap_or(&0);
            let l = hp.to_lowercase();
            let pm = !self.pm.is_empty() && l.ends_with(&self.pm.to_lowercase());
            let am = !self.am.is_empty() && l.ends_with(&self.am.to_lowercase());
            if pm && h < 12 {
                h += 12;
            } else if am && h == 12 {
                h = 0;
            }
        }
        Fecha::nueva(a, m as u32, d as u32, h as u32, mi as u32)
    }
}

fn si(s: &str) -> bool {
    // MPXJ escribe «Sí» con un guion blando (U+00AD) detrás: solo cuentan las letras y cifras.
    let s: String = s.chars().filter(|c| c.is_alphanumeric()).collect();
    matches!(s.to_lowercase().as_str(), "yes" | "sí" | "si" | "ja" | "oui" | "sim" | "1" | "true" | "y" | "s")
}

/// `29,30`, `4SS+2d`, `35FF`, `17CC-1d` → (número, tipo, lag en días).
fn vinculos(s: &str, f: &Formatos) -> Vec<(String, TipoVinculo, f64)> {
    let mut v = Vec::new();
    // El separador de listas es la coma, o el punto y coma si la coma es el decimal.
    for parte in s.split([',', ';']) {
        let p = parte.trim();
        if p.is_empty() {
            continue;
        }
        let fin_num = p.find(|c: char| !c.is_ascii_digit()).unwrap_or(p.len());
        if fin_num == 0 {
            continue;
        }
        let num = p[..fin_num].to_string();
        let resto = &p[fin_num..];
        let fin_tipo = resto.find(['+', '-']).unwrap_or(resto.len());
        let tipo = TipoVinculo::de_texto(&resto[..fin_tipo]).unwrap_or_default();
        let lag = if fin_tipo < resto.len() {
            let signo = if resto[fin_tipo..].starts_with('-') { -1.0 } else { 1.0 };
            f.duracion(&resto[fin_tipo + 1..]).unwrap_or(0.0) * signo
        } else {
            0.0
        };
        v.push((num, tipo, lag));
    }
    v
}

pub fn leer(bytes: &[u8], nombre: Option<&str>) -> Result<Proyecto, String> {
    let cab: String = bytes.iter().take(200).map(|&b| b as char).collect();
    let cab = cab.trim_start_matches('\u{FEFF}').trim_start_matches("\u{EF}\u{BB}\u{BF}");
    if !cab.starts_with("MPX") {
        return Err("No es un MPX (falta la cabecera «MPX»)".into());
    }
    let sep = cab.chars().nth(3).filter(|c| !c.is_alphanumeric()).unwrap_or(',');
    let primera = cab.lines().next().unwrap_or("");
    let juego_txt = campos(primera, sep).get(3).map(|s| s.trim().to_uppercase()).unwrap_or_default();
    let juego = match juego_txt.as_str() {
        "437" => Juego::Cp437,
        "850" => Juego::Cp850,
        _ if std::str::from_utf8(bytes).is_ok() => Juego::Utf8,
        _ => Juego::Windows1252,
    };
    let texto = crate::decodificar(bytes, juego);

    let mut f = Formatos {
        decimal: '.',
        miles: ',',
        moneda: "$".into(),
        orden: 0,
        pm: "pm".into(),
        am: "am".into(),
        horas_dia: 8.0,
        horas_semana: 40.0,
    };
    let mut titulo = String::new();
    let mut autor = String::new();
    let (mut ini_p, mut fin_p) = (None, None);
    let mut def_tarea: Vec<u32> = Vec::new();
    let mut def_recurso: Vec<u32> = Vec::new();
    let mut recursos: HashMap<String, String> = HashMap::new();
    let mut filas: Vec<(HashMap<u32, String>, Vec<String>)> = Vec::new();

    for linea in texto.lines() {
        let l = linea.trim_end_matches('\r');
        if l.is_empty() {
            continue;
        }
        let c = campos(l, sep);
        let g = |i: usize| c.get(i).map(|s| s.trim()).unwrap_or("");
        match g(0) {
            "10" => {
                f.moneda = g(1).to_string();
                if let Some(x) = g(4).chars().next() {
                    f.miles = x;
                }
                if let Some(x) = g(5).chars().next() {
                    f.decimal = x;
                }
            }
            "11" => {
                if let Some(h) = f.numero(g(4)).filter(|h| *h > 0.0) {
                    f.horas_dia = h;
                }
                if let Some(h) = f.numero(g(5)).filter(|h| *h > 0.0) {
                    f.horas_semana = h;
                }
            }
            "12" => {
                f.orden = g(1).parse().unwrap_or(0);
                f.am = g(6).to_string();
                f.pm = g(7).to_string();
            }
            "30" => {
                titulo = g(1).to_string();
                ini_p = f.fecha(g(5));
                fin_p = f.fecha(g(6));
                autor = g(28).to_string();
            }
            "40" if def_recurso.is_empty() => {
                def_recurso = c[1..].iter().map(|n| match n.trim().to_ascii_lowercase().as_str() {
                    "name" | "nombre" => 1,
                    "id" => 40,
                    _ => 0,
                }).collect();
            }
            "41" => def_recurso = c[1..].iter().map(|n| n.trim().parse().unwrap_or(0)).collect(),
            "50" => {
                let mut nombre_r = String::new();
                let mut id_r = String::new();
                for (k, cod) in def_recurso.iter().enumerate() {
                    match cod {
                        1 => nombre_r = g(k + 1).to_string(),
                        40 => id_r = g(k + 1).to_string(),
                        _ => {}
                    }
                }
                if !id_r.is_empty() {
                    recursos.insert(id_r, nombre_r);
                }
            }
            "60" if def_tarea.is_empty() => def_tarea = c[1..].iter().map(|n| campo_por_nombre(n).unwrap_or(0)).collect(),
            "61" => def_tarea = c[1..].iter().map(|n| n.trim().parse().unwrap_or(0)).collect(),
            "70" => {
                let mut m = HashMap::new();
                for (k, cod) in def_tarea.iter().enumerate() {
                    if *cod != 0 {
                        m.insert(*cod, g(k + 1).to_string());
                    }
                }
                filas.push((m, Vec::new()));
            }
            "75" => {
                if let (Some(u), Some(r)) = (filas.last_mut(), recursos.get(g(1)))
                    && !r.is_empty()
                    && !u.1.contains(r)
                {
                    u.1.push(r.clone());
                }
            }
            _ => {}
        }
    }
    if def_tarea.is_empty() && !filas.is_empty() {
        return Err("El MPX no dice qué campos traen las tareas (registros 60/61)".into());
    }

    let mut por_id: HashMap<String, String> = HashMap::new();
    for (m, _) in &filas {
        let id = m.get(&ID).cloned().unwrap_or_default();
        let uid = m.get(&UID).cloned().filter(|s| !s.is_empty()).unwrap_or_else(|| id.clone());
        por_id.insert(id, uid);
    }
    let mut tareas = Vec::new();
    let con_resumen = def_tarea.contains(&RESUMEN);
    for (m, rs) in &filas {
        let s = |k: u32| m.get(&k).map(|x| x.trim()).unwrap_or("");
        let id = s(ID).to_string();
        let uid = if s(UID).is_empty() { id.clone() } else { s(UID).to_string() };
        let nivel_esq: i64 = s(NIVEL).parse().unwrap_or_else(|_| {
            if s(NUMERO_ESQUEMA).is_empty() { 1 } else { s(NUMERO_ESQUEMA).split('.').count() as i64 }
        });
        if nivel_esq == 0 || (id == "0" && s(NIVEL).is_empty()) {
            if titulo.is_empty() {
                titulo = s(NOMBRE).to_string();
            }
            continue;
        }
        let predecesoras = if !s(UID_PREDECESORAS).is_empty() {
            vinculos(s(UID_PREDECESORAS), &f).into_iter().map(|(u, tipo, lag_dias)| Predecesora { uid: u, tipo, lag_dias }).collect()
        } else {
            vinculos(s(PREDECESORAS), &f)
                .into_iter()
                .map(|(i, tipo, lag_dias)| Predecesora { uid: por_id.get(&i).cloned().unwrap_or(i), tipo, lag_dias })
                .collect()
        };
        let recursos_t = if !s(NOMBRES_RECURSOS).is_empty() { s(NOMBRES_RECURSOS).replace(';', ", ") } else { rs.join(", ") };
        tareas.push(Tarea {
            uid,
            id,
            wbs: if s(WBS).is_empty() { s(NUMERO_ESQUEMA).to_string() } else { s(WBS).to_string() },
            nombre: s(NOMBRE).to_string(),
            nivel: (nivel_esq - 1).max(0) as u32,
            inicio: f.fecha(s(COMIENZO)).or(f.fecha(s(COMIENZO_REAL))).or(f.fecha(s(COMIENZO_TEMPRANO))),
            fin: f.fecha(s(FIN)).or(f.fecha(s(FIN_REAL))).or(f.fecha(s(FIN_TEMPRANO))),
            duracion_dias: f.duracion(s(DURACION)),
            avance: f.numero(s(AVANCE)).unwrap_or(0.0),
            hito: si(s(HITO)),
            resumen: si(s(RESUMEN)),
            critica: si(s(CRITICA)),
            predecesoras,
            recursos: recursos_t,
            costo: f.numero(s(COSTO)).filter(|c| *c > 0.0),
            holgura_dias: f.duracion(s(HOLGURA_TOTAL)),
        });
    }
    if tareas.is_empty() {
        return Err("El MPX no trae tareas".into());
    }
    // Sin el campo «Resumen»: lo es la tarea que tiene debajo otra de más nivel.
    if !con_resumen {
        for i in 0..tareas.len().saturating_sub(1) {
            if tareas[i + 1].nivel > tareas[i].nivel {
                tareas[i].resumen = true;
            }
        }
    }
    // La hora de una fecha sin hora: el comienzo a las 8 y el fin a las 17, como el calendario estándar.
    for t in &mut tareas {
        if t.hito && t.inicio.is_some() && t.inicio.map(|f| f.dia_absoluto()) == t.fin.map(|f| f.dia_absoluto()) {
            t.fin = t.inicio;
            continue;
        }
        if let Some(i) = t.inicio
            && i.hora() == 0
            && i.minuto() == 0
        {
            t.inicio = Some(i.mas_minutos(8 * 60));
        }
        if let Some(x) = t.fin
            && x.hora() == 0
            && x.minuto() == 0
        {
            t.fin = Some(x.mas_minutos(17 * 60));
        }
    }
    Ok(Proyecto {
        titulo: if titulo.is_empty() { crate::base(nombre) } else { titulo },
        autor,
        inicio: ini_p.or_else(|| tareas.iter().filter_map(|t| t.inicio).min()),
        fin: fin_p.map(|x| if x.hora() == 0 { x.mas_minutos(17 * 60) } else { x }),
        horas_por_dia: f.horas_dia,
        formato: Formato::Mpx,
        origen: "MS Project (.mpx)".into(),
        tareas,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const MPX: &str = "MPX,Microsoft Project for Windows,4.0,ANSI\r
10,$,1,2,\",\",.\r
11,2,0,1,8.00,40.00,,,1,0\r
12,1,0,480,/,:,am,pm,20,20\r
30,Casa de campo,,,Standard,02/03/2026,13/03/2026,0,08/11/2026,,,,,,,,,10d,,,,,,,,0d,0d,,Ing. Pérez\r
40,Name,ID,Unique ID\r
41,1,40,49\r
50,Albañil,1,1\r
60,Name,WBS,Outline Level,Cost,Duration,% Complete,Start,Finish,Predecessors,Milestone,Critical,ID,Unique ID,Summary\r
61,1,2,3,30,40,44,50,51,70,81,82,90,98,120\r
70,Casa de campo,1,1,,10d,,02/03/2026,13/03/2026,,No,Yes,1,1,Yes\r
70,\"Muros, tabiques\",1.1,2,$1500.00,5d,100%,02/03/2026,06/03/2026,,No,Yes,2,2,No\r
75,1,1,5d\r
70,Techo,1.2,2,,1w,50%,09/03/2026 08:00 am,13/03/2026 05:00 pm,2FS+1d,No,Yes,3,3,No\r
70,Entrega,1.3,2,,0d,,13/03/2026,13/03/2026,\"2,3SS\",Yes,Yes,4,4,No\r
";

    #[test]
    fn lee_un_mpx() {
        let bytes = encoding_rs::WINDOWS_1252.encode(MPX).0;
        let p = crate::leer(&bytes, Some("casa.mpx")).unwrap();
        assert_eq!(p.titulo, "Casa de campo");
        assert_eq!(p.autor, "Ing. Pérez");
        assert_eq!(p.tareas.len(), 4);
        let muros = &p.tareas[1];
        assert_eq!(muros.nombre, "Muros, tabiques");
        assert_eq!(muros.recursos, "Albañil");
        assert_eq!(muros.costo, Some(1500.0));
        assert_eq!(muros.inicio, Fecha::nueva(2026, 3, 2, 8, 0));
        assert_eq!(muros.fin, Fecha::nueva(2026, 3, 6, 17, 0));
        let techo = &p.tareas[2];
        assert_eq!(techo.duracion_dias, Some(5.0));
        assert_eq!(techo.fin, Fecha::nueva(2026, 3, 13, 17, 0));
        assert_eq!(techo.predecesoras, vec![Predecesora { uid: "2".into(), tipo: TipoVinculo::FC, lag_dias: 1.0 }]);
        assert_eq!(p.texto_predecesoras(techo), "2FC+1 día");
        let entrega = &p.tareas[3];
        assert!(entrega.hito);
        assert_eq!(p.texto_predecesoras(entrega), "2;3CC");
        assert!(p.tareas[0].resumen && !muros.resumen);
        assert_eq!(muros.nivel, 1);
    }
}
