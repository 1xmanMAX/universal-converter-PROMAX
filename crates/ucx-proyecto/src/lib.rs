//! **Los cronogramas y los presupuestos de obra** (port a Rust de `CronogramaDeObra.kt`, `CronogramaMpp.kt`
//! y `Presupuesto.kt` de PixPin): leerlos en su formato original y sacarlos como Gantt imprimible (hojas
//! para el PDF), como página HTML autónoma y como tabla para hojas de cálculo.
//!
//! | Formato | Programa | Cómo |
//! |---|---|---|
//! | `.xml` (MSPDI) | MS Project, ProjectLibre, GanttProject | `lector-project` ([`lector`]); si falla, el propio ([`mspdi`]) |
//! | `.xer` | Primavera P6 | lector propio ([`xer`]); si falla, `lector-project` |
//! | `.mpx` | MS Project 4–98 (texto) | `lector-project` ([`lector`]); si falla, el propio ([`mpx`]) y MPXJ |
//! | `.mpp` / `.mpt` | MS Project 98–2024 | `lector-project` ([`lector`]), sin Java; si falla, MPXJ con Java ([`mpp`]) |
//! | `.bc3` | Presto, Arquímedes, TCQ, S10… (FIEBDC-3) | lector propio ([`bc3`]) |
//!
//! ```text
//!   bytes ─► leer() ─► Proyecto ─┬─► a_hojas()  ─► Hojas (A3 apaisado: tabla + Gantt) ─► PDF
//!                                ├─► a_html()   ─► página autónoma (día y noche, sin JavaScript)
//!                                └─► a_tabla()  ─► filas para XLSX / CSV
//! ```

pub mod bc3;
pub mod escribir_mspdi;
pub mod fecha;
mod gantt;
mod html;
pub mod lector;
pub mod mpp;
pub mod mpx;
pub mod mspdi;
mod paginas_de_codigos;
pub mod xer;

pub use fecha::Fecha;
pub use gantt::{OpcionesGantt, a_hojas, a_hojas_con};

/// El tipo de un vínculo entre tareas (con los nombres de MS Project en castellano).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TipoVinculo {
    /// Fin a comienzo (FS): el de casi todos; no se escribe.
    #[default]
    FC,
    /// Comienzo a comienzo (SS).
    CC,
    /// Fin a fin (FF).
    FF,
    /// Comienzo a fin (SF).
    CF,
}

impl TipoVinculo {
    pub fn texto(&self) -> &'static str {
        match self {
            TipoVinculo::FC => "FC",
            TipoVinculo::CC => "CC",
            TipoVinculo::FF => "FF",
            TipoVinculo::CF => "CF",
        }
    }
    /// De lo que escriben MS Project en inglés o castellano, MPX y Primavera (`FS`, `CC`, `PR_SS`…).
    pub fn de_texto(s: &str) -> Option<TipoVinculo> {
        Some(match s.trim().trim_start_matches("PR_").to_ascii_uppercase().as_str() {
            "FS" | "FC" | "EA" | "FD" => TipoVinculo::FC,
            "SS" | "CC" | "AA" | "DD" => TipoVinculo::CC,
            "FF" | "EE" => TipoVinculo::FF,
            "SF" | "CF" | "AE" | "DF" => TipoVinculo::CF,
            _ => return None,
        })
    }
}

/// Un vínculo con una predecesora.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Predecesora {
    /// El identificador único de la tarea predecesora ([`Tarea::uid`]).
    pub uid: String,
    pub tipo: TipoVinculo,
    /// La posposición (o adelanto si es negativa), en días laborables.
    pub lag_dias: f64,
}

/// Una tarea (o un resumen, o un hito) del cronograma.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tarea {
    /// Identificador único (el `UID` de Project, el `task_id` de Primavera).
    pub uid: String,
    /// El número de fila que enseña el programa (el `ID` de Project; en Primavera, el orden).
    pub id: String,
    /// La EDT (WBS) o, en Primavera, el código de la actividad.
    pub wbs: String,
    pub nombre: String,
    /// Nivel de esquema desde 0.
    pub nivel: u32,
    pub inicio: Option<Fecha>,
    pub fin: Option<Fecha>,
    /// La duración en días laborables (según las horas por día del proyecto).
    pub duracion_dias: Option<f64>,
    /// El % completado, de 0 a 100.
    pub avance: f64,
    pub hito: bool,
    pub resumen: bool,
    pub critica: bool,
    pub predecesoras: Vec<Predecesora>,
    /// Los nombres de los recursos asignados, separados por comas.
    pub recursos: String,
    pub costo: Option<f64>,
    /// La holgura total en días.
    pub holgura_dias: Option<f64>,
}

/// De qué formato salió un proyecto (cambia cómo se escriben las predecesoras: Project por su número de
/// fila, Primavera por el código de actividad).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Formato {
    #[default]
    Mspdi,
    Mpp,
    Mpx,
    Xer,
}

/// Un cronograma de obra.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Proyecto {
    pub titulo: String,
    pub autor: String,
    pub inicio: Option<Fecha>,
    pub fin: Option<Fecha>,
    pub horas_por_dia: f64,
    pub formato: Formato,
    /// El programa y el formato, para enseñarlo («MS Project (XML)», «Primavera P6 (.xer)»).
    pub origen: String,
    pub tareas: Vec<Tarea>,
}

impl Proyecto {
    /// El plazo en días calendario (contando el primero y el último).
    pub fn plazo_dias(&self) -> Option<i64> {
        let (i, f) = (self.inicio?, self.fin?);
        Some((f.dia_absoluto() - i.dia_absoluto()).max(0) + 1)
    }

    /// El avance físico: el % de cada actividad (no resumen) ponderado por su duración.
    pub fn avance_fisico(&self) -> Option<f64> {
        let (mut s, mut d) = (0.0, 0.0);
        for t in self.tareas.iter().filter(|t| !t.resumen) {
            if let Some(du) = t.duracion_dias.filter(|x| *x > 0.0) {
                s += t.avance * du;
                d += du;
            }
        }
        (d > 0.0).then(|| s / d)
    }

    /// Cuántas actividades (no resúmenes) son críticas.
    pub fn criticas(&self) -> usize {
        self.tareas.iter().filter(|t| t.critica && !t.resumen).count()
    }

    /// Cuántas actividades (no resúmenes).
    pub fn actividades(&self) -> usize {
        self.tareas.iter().filter(|t| !t.resumen).count()
    }

    /// Las predecesoras como las escribe el programa: `4`, `4CC+2 días`, `A1010 CC` (Primavera).
    pub fn texto_predecesoras(&self, t: &Tarea) -> String {
        let mut v = Vec::new();
        for p in &t.predecesoras {
            let otra = self.tareas.iter().find(|x| x.uid == p.uid);
            let mut s = match (otra, self.formato) {
                (Some(o), Formato::Xer) if !o.wbs.is_empty() => o.wbs.clone(),
                (Some(o), _) if !o.id.is_empty() => o.id.clone(),
                _ => p.uid.clone(),
            };
            let sep = if self.formato == Formato::Xer { " " } else { "" };
            if p.tipo != TipoVinculo::FC {
                s.push_str(sep);
                s.push_str(p.tipo.texto());
            } else if p.lag_dias != 0.0 {
                s.push_str(sep);
                s.push_str("FC");
            }
            if p.lag_dias != 0.0 {
                let d = numero(p.lag_dias, 1);
                let unidad = if d == "1" || d == "-1" { "día" } else { "días" };
                s.push_str(&format!("{}{d} {unidad}", if p.lag_dias > 0.0 { "+" } else { "" }));
            }
            v.push(s);
        }
        v.join(if self.formato == Formato::Xer { ", " } else { ";" })
    }

    /// Completa lo que falte en los resúmenes con lo de sus tareas (las que siguen con más nivel): fechas,
    /// duración (días laborables), avance ponderado y costo; y el inicio y fin del proyecto.
    pub fn completar(&mut self) {
        let n = self.tareas.len();
        for i in 0..n {
            if !self.tareas[i].resumen {
                continue;
            }
            let nivel = self.tareas[i].nivel;
            let (mut ini, mut fin): (Option<Fecha>, Option<Fecha>) = (None, None);
            let (mut s, mut d, mut costo, mut critica) = (0.0, 0.0, 0.0, false);
            let mut j = i + 1;
            while j < n && self.tareas[j].nivel > nivel {
                let h = &self.tareas[j];
                ini = min_opt(ini, h.inicio);
                fin = max_opt(fin, h.fin);
                if !h.resumen {
                    if let Some(du) = h.duracion_dias.filter(|x| *x > 0.0) {
                        s += h.avance * du;
                        d += du;
                    }
                    costo += h.costo.unwrap_or(0.0);
                    critica |= h.critica;
                }
                j += 1;
            }
            let t = &mut self.tareas[i];
            if t.inicio.is_none() {
                t.inicio = ini;
            }
            if t.fin.is_none() {
                t.fin = fin;
            }
            if t.duracion_dias.is_none()
                && let (Some(a), Some(b)) = (t.inicio, t.fin)
            {
                t.duracion_dias = Some(fecha::laborables(a, b));
            }
            if t.avance == 0.0 && d > 0.0 {
                t.avance = s / d;
            }
            if t.costo.is_none() && costo > 0.0 {
                t.costo = Some(costo);
            }
            if self.formato == Formato::Xer {
                t.critica = critica;
            }
        }
        if self.inicio.is_none() {
            self.inicio = self.tareas.iter().filter_map(|t| t.inicio).min();
        }
        if self.fin.is_none() {
            self.fin = self.tareas.iter().filter_map(|t| t.fin).max();
        }
        if self.horas_por_dia <= 0.0 {
            self.horas_por_dia = 8.0;
        }
    }
}

fn min_opt(a: Option<Fecha>, b: Option<Fecha>) -> Option<Fecha> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, None) => x,
        (None, y) => y,
    }
}
fn max_opt(a: Option<Fecha>, b: Option<Fecha>) -> Option<Fecha> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, None) => x,
        (None, y) => y,
    }
}

/// Un número con `dec` decimales como mucho, sin ceros de más, con coma decimal («2,5», «10»).
pub fn numero(v: f64, dec: usize) -> String {
    let s = format!("{:.*}", dec, v);
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    let s = if s == "-0" { "0".to_string() } else { s };
    s.replace('.', ",")
}

/// Un importe con separador de miles y dos decimales, como en los presupuestos: `12,345.67`.
pub fn importe(v: f64, dec: usize) -> String {
    let s = format!("{:.*}", dec, v.abs());
    let (ent, frac) = match s.split_once('.') {
        Some((e, f)) => (e.to_string(), Some(f.to_string())),
        None => (s.clone(), None),
    };
    let mut con = String::new();
    for (i, c) in ent.chars().enumerate() {
        if i > 0 && (ent.len() - i) % 3 == 0 {
            con.push(',');
        }
        con.push(c);
    }
    let neg = v < 0.0 && s.chars().any(|c| c.is_ascii_digit() && c != '0');
    format!("{}{}{}", if neg { "-" } else { "" }, con, frac.map(|f| format!(".{f}")).unwrap_or_default())
}

/// Las juegos de caracteres de los formatos de obra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Juego {
    Utf8,
    Windows1252,
    Cp850,
    Cp437,
}

/// Pasa bytes a texto con el juego dado (los de MS-DOS con las tablas propias).
pub fn decodificar(bytes: &[u8], juego: Juego) -> String {
    match juego {
        Juego::Utf8 => {
            let b = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
            String::from_utf8_lossy(b).into_owned()
        }
        Juego::Windows1252 => encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes).0.into_owned(),
        Juego::Cp850 | Juego::Cp437 => {
            let tabla = if juego == Juego::Cp850 { &paginas_de_codigos::CP850 } else { &paginas_de_codigos::CP437 };
            bytes.iter().map(|&b| if b < 0x80 { b as char } else { tabla[(b - 0x80) as usize] }).collect()
        }
    }
}

/// UTF-8 si los bytes lo son (y traen algo que no sea ASCII, o una marca), si no Windows-1252: lo que
/// exportan P6 y MS Project según la versión.
pub fn texto_ansi_o_utf8(bytes: &[u8]) -> String {
    if bytes.starts_with(b"\xEF\xBB\xBF") || std::str::from_utf8(bytes).is_ok() {
        decodificar(bytes, Juego::Utf8)
    } else {
        decodificar(bytes, Juego::Windows1252)
    }
}

/// Qué es un archivo, mirando su contenido (y, si hace falta, la extensión).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    Mspdi,
    Xer,
    Mpx,
    /// Un archivo compuesto de OLE (`.mpp`, `.mpt`).
    Ole,
    Bc3,
    /// Otro XML (PMXML de Primavera, GanttProject…): solo con MPXJ.
    OtroXml,
    Desconocido,
}

pub fn tipo(bytes: &[u8], nombre: Option<&str>) -> Tipo {
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        return Tipo::Ole;
    }
    let cab = &bytes[..bytes.len().min(8192)];
    let cab = cab.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(cab);
    let sin_nulos: Vec<u8> = cab.iter().copied().filter(|b| *b != 0).collect();
    let texto = String::from_utf8_lossy(&sin_nulos);
    let t = texto.trim_start();
    if t.starts_with("MPX") {
        return Tipo::Mpx;
    }
    if t.starts_with("ERMHDR") || texto.contains("\n%T\t") || t.starts_with("%T\t") {
        return Tipo::Xer;
    }
    if t.starts_with("~V") || t.starts_with("~C") || (texto.contains("\n~V|") && texto.contains("~C|")) {
        return Tipo::Bc3;
    }
    if t.starts_with('<') {
        if texto.contains("schemas.microsoft.com/project") || (texto.contains("<Project") && texto.contains("<Tasks")) {
            return Tipo::Mspdi;
        }
        return Tipo::OtroXml;
    }
    // Por la extensión, lo que no se reconoce por dentro.
    match nombre.and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase()).as_deref() {
        Some("xer") => Tipo::Xer,
        Some("mpx") => Tipo::Mpx,
        Some("bc3") => Tipo::Bc3,
        Some("xml") => Tipo::OtroXml,
        _ => Tipo::Desconocido,
    }
}

/// El nombre sin extensión ni carpetas.
pub(crate) fn base(nombre: Option<&str>) -> String {
    let n = nombre.unwrap_or("Cronograma");
    let n = n.rsplit(['/', '\\']).next().unwrap_or(n);
    n.rsplit_once('.').map(|(a, _)| a).unwrap_or(n).to_string()
}

/// **Lee un cronograma** en cualquiera de sus formatos, mirando qué es por dentro. Qué lector va primero
/// en cada formato (comparados con las muestras de `tests/datos`, `pruebas/corpus` y el juego de pruebas
/// público de MPXJ; ver `docs/formatos-de-pixpin.md`):
///
/// | Formato | Primero | Si falla |
/// |---|---|---|
/// | `.mpp` / `.mpt` | `lector-project` ([`lector`]): sin Java, Project 98 a 2024 | MPXJ con Java, si está |
/// | MSPDI | `lector-project`: duraciones transcurridas bien, resúmenes por la jerarquía, ruta crítica calculada | el propio ([`mspdi`]) |
/// | MPX | `lector-project`: fechas con día de la semana, orden de fecha y nueve idiomas | el propio ([`mpx`]), luego MPXJ |
/// | XER | el propio ([`xer`]): hitos, código de actividad, la EDT como la enseña P6 | `lector-project` |
pub fn leer(bytes: &[u8], nombre: Option<&str>) -> Result<Proyecto, String> {
    let mut p = match tipo(bytes, nombre) {
        Tipo::Mspdi => lector::leer(bytes, nombre).or_else(|e| mspdi::leer(bytes, nombre).map_err(|e2| format!("{e2} ({e})")))?,
        Tipo::Xer => xer::leer(bytes, nombre).or_else(|e| lector::leer(bytes, nombre).map_err(|_| e))?,
        Tipo::Mpx => match lector::leer(bytes, nombre).or_else(|_| mpx::leer(bytes, nombre)) {
            Ok(p) => p,
            // El MPX es de muchos dialectos (idiomas, separadores): si los propios no pueden, MPXJ.
            // MPXJ solo como tercera opción, y solo si está: si no, el error es del archivo.
            Err(e) if mpp::puente().is_ok() => mpp::con_mpxj(bytes, nombre, Formato::Mpx).map_err(|e2| format!("{e} (MPXJ tampoco pudo: {e2})"))?,
            Err(e) => return Err(e),
        },
        Tipo::Ole => mpp::leer(bytes, nombre)?,
        Tipo::Bc3 => return Err("Es un presupuesto BC3 (FIEBDC-3), no un cronograma: se lee con bc3::leer_bc3".into()),
        Tipo::OtroXml => mpp::con_mpxj(bytes, nombre, Formato::Mspdi)
            .map_err(|e| format!("El XML no es de MS Project (MSPDI); para otros cronogramas en XML hace falta MPXJ: {e}"))?,
        Tipo::Desconocido => match lector::leer(bytes, nombre) {
            Ok(p) => p,
            Err(_) => mpp::con_mpxj(bytes, nombre, Formato::Mpp).map_err(|e| format!("No es un cronograma que se sepa leer ({e})"))?,
        },
    };
    p.completar();
    Ok(p)
}

/// **El cronograma en MSPDI** (el XML de MS Project) desde sus bytes (`.mpp`, `.mpx`, `.xer`…): con
/// `lector-project`, sin Java; MPXJ solo si ese no puede ([`escribir_mspdi`]).
pub fn a_mspdi(bytes: &[u8], nombre: Option<&str>) -> Result<Vec<u8>, String> {
    escribir_mspdi::convertir(bytes, nombre)
}

/// **La tabla** del cronograma para hojas de cálculo o CSV: la cabecera y una fila por tarea.
pub fn a_tabla(p: &Proyecto) -> Vec<Vec<String>> {
    let mut v = vec![
        [
            "ID", "EDT", "Nombre", "Nivel", "Duración (días)", "Comienzo", "Fin", "% completado", "Predecesoras", "Recursos", "Costo",
            "Holgura total (días)", "Resumen", "Hito", "Crítica",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>(),
    ];
    let num = |x: f64, d: usize| {
        let s = format!("{:.*}", d, x);
        if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
    };
    let si = |b: bool| if b { "Sí" } else { "No" }.to_string();
    for t in &p.tareas {
        v.push(vec![
            t.id.clone(),
            t.wbs.clone(),
            format!("{}{}", "  ".repeat(t.nivel as usize), t.nombre),
            t.nivel.to_string(),
            t.duracion_dias.map(|d| num(d, 2)).unwrap_or_default(),
            t.inicio.map(|f| f.dma_hora()).unwrap_or_default(),
            t.fin.map(|f| f.dma_hora()).unwrap_or_default(),
            num(t.avance, 1),
            p.texto_predecesoras(t),
            t.recursos.clone(),
            t.costo.map(|c| num(c, 2)).unwrap_or_default(),
            t.holgura_dias.map(|d| num(d, 2)).unwrap_or_default(),
            si(t.resumen),
            si(t.hito),
            si(t.critica),
        ]);
    }
    v
}

/// **La página HTML** del cronograma: resumen, tabla con su EDT y la Gantt (día y noche, sin JavaScript).
pub fn a_html(p: &Proyecto) -> String {
    html::cronograma(p)
}

/// Escapa para HTML.
pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn numeros() {
        assert_eq!(numero(2.5, 1), "2,5");
        assert_eq!(numero(10.0, 1), "10");
        assert_eq!(importe(1234567.891, 2), "1,234,567.89");
        assert_eq!(importe(-12.0, 2), "-12.00");
        assert_eq!(importe(999.0, 0), "999");
    }

    #[test]
    fn codificaciones() {
        assert_eq!(decodificar(&[0xA4, 0x82, 0xA0], Juego::Cp850), "ñéá");
        assert_eq!(decodificar(&[0xA4, 0x82], Juego::Cp437), "ñé");
        assert_eq!(decodificar(&[0xF1, 0xB2], Juego::Windows1252), "ñ²");
        assert_eq!(texto_ansi_o_utf8("Álamos".as_bytes()), "Álamos");
        assert_eq!(texto_ansi_o_utf8(&[0xC1, b'l']), "Ál");
    }

    #[test]
    fn tipos() {
        assert_eq!(tipo(b"MPX,Microsoft Project for Windows,4.0,ANSI\r\n", None), Tipo::Mpx);
        assert_eq!(tipo(b"ERMHDR\t19.12\n%T\tTASK\n", None), Tipo::Xer);
        assert_eq!(tipo(b"<?xml version=\"1.0\"?><Project xmlns=\"http://schemas.microsoft.com/project\">", None), Tipo::Mspdi);
        assert_eq!(tipo(b"~V|S10|FIEBDC-3/2016|", None), Tipo::Bc3);
        assert_eq!(tipo(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0], None), Tipo::Ole);
    }
}
