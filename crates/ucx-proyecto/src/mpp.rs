//! **El `.mpp` original de MS Project** (y el `.mpt`): un **archivo compuesto de OLE** (Compound File
//! Binary) con tablas propias de cada versión de Project (`   114/TBkndTask/…`), cerradas y sin publicar.
//!
//! 0. **Primero, `lector-project`** ([`crate::lector`], el lector propio de PinDesk): MPP8 (Project 98),
//!    MPP9 (2000–2003), MPP12 (2007) y MPP14 (2010–2024), en Rust, sin Java, en Windows, Android, iOS…
//!    Lo de abajo solo entra si ese lector no puede con el archivo.
//! 1. **El puente a MPXJ** (Jon Iles, LGPL-2.1, github.com/joniles/mpxj, que es Java): si hay Java (`UCX_JAVA`, `JAVA_HOME` o `java` en el `PATH`) y MPXJ
//!    (`UCX_MPXJ_JAR` o `tools/mpxj/lib/`), se ejecuta `tools/mpxj/ConvertirMpp.java` (Java 11+ lo corre sin
//!    compilar), que lo lee con `UniversalProjectReader` y lo escribe en MSPDI con `MSPDIWriter`, y eso lo
//!    lee el lector propio ([`crate::mspdi`]). Sirve también para todo lo demás que lee MPXJ.
//! 2. **Sin Java** (y si `lector-project` no pudo): se lee lo estándar del OLE (la ficha `SummaryInformation`: título, autor, fechas, y la
//!    versión del formato por la carpeta `   114`, `   112`, `   19`…) y se explica cómo activarlo.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::{Fecha, Formato, Proyecto};

/// El ayudante de Java, el mismo de `tools/mpxj/` (se escribe en una carpeta temporal y se ejecuta).
const AYUDANTE: &str = include_str!("../../../tools/mpxj/ConvertirMpp.java");

// ----------------------------------------------------------------------------- el archivo compuesto de OLE

/// Lo que se sabe de un `.mpp` sin MPXJ.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FichaOle {
    pub titulo: String,
    pub asunto: String,
    pub autor: String,
    pub empresa: String,
    pub aplicacion: String,
    pub creado: Option<Fecha>,
    pub guardado: Option<Fecha>,
    /// «MPP14 (Project 2010 a 2024)», «MPP12 (Project 2007)»…
    pub version: String,
    /// Los nombres de todas las entradas del archivo (carpetas y flujos).
    pub entradas: Vec<String>,
}

impl FichaOle {
    /// «Edificio X (autor Y), MPP14 (Project 2010 a 2024)».
    pub fn describir(&self) -> String {
        let mut s = String::new();
        if !self.titulo.is_empty() {
            s.push_str(&format!("«{}»", self.titulo));
        }
        if !self.autor.is_empty() {
            s.push_str(&format!("{}de {}", if s.is_empty() { "" } else { ", " }, self.autor));
        }
        if !self.version.is_empty() {
            s.push_str(&format!("{}formato {}", if s.is_empty() { "" } else { ", " }, self.version));
        }
        if let Some(g) = self.guardado {
            s.push_str(&format!(", guardado el {}", g.dma()));
        }
        s
    }
}

fn u16_en(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}
fn u32_en(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn u64_en(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?))
}

const FIN_DE_CADENA: u32 = 0xFFFF_FFFE;

struct Ole<'a> {
    b: &'a [u8],
    sector: usize,
    mini: usize,
    corte: u64,
    fat: Vec<u32>,
    minifat: Vec<u32>,
    /// (nombre, tipo, sector inicial, tamaño)
    entradas: Vec<(String, u8, u32, u64)>,
    mini_flujo: Vec<u8>,
}

impl<'a> Ole<'a> {
    fn abrir(b: &'a [u8]) -> Option<Ole<'a>> {
        if !b.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
            return None;
        }
        let sector = 1usize << u16_en(b, 0x1E)?.min(16);
        let mini = 1usize << u16_en(b, 0x20)?.min(16);
        let dir0 = u32_en(b, 0x30)?;
        let corte = u32_en(b, 0x38)? as u64;
        let minifat0 = u32_en(b, 0x3C)?;
        let difat0 = u32_en(b, 0x44)?;
        // Los sectores de la FAT: los 109 de la cabecera y los de la cadena DIFAT.
        let mut sectores_fat: Vec<u32> = (0..109).filter_map(|k| u32_en(b, 0x4C + k * 4)).filter(|s| *s < 0xFFFF_FFFA).collect();
        let mut d = difat0;
        let mut guarda = 0;
        while d < 0xFFFF_FFFA && guarda < 10_000 {
            let off = (d as usize + 1) * sector;
            let por = sector / 4 - 1;
            for k in 0..por {
                if let Some(s) = u32_en(b, off + k * 4).filter(|s| *s < 0xFFFF_FFFA) {
                    sectores_fat.push(s);
                }
            }
            d = u32_en(b, off + por * 4).unwrap_or(FIN_DE_CADENA);
            guarda += 1;
        }
        let mut fat = Vec::new();
        for s in sectores_fat {
            let off = (s as usize + 1) * sector;
            for k in 0..sector / 4 {
                fat.push(u32_en(b, off + k * 4).unwrap_or(FIN_DE_CADENA));
            }
        }
        let mut ole = Ole { b, sector, mini, corte, fat, minifat: Vec::new(), entradas: Vec::new(), mini_flujo: Vec::new() };
        let dir = ole.cadena(dir0, u64::MAX);
        for e in dir.chunks_exact(128) {
            let largo = (u16_en(e, 0x40).unwrap_or(0) as usize).min(64);
            let nombre: String =
                char::decode_utf16(e[..largo.saturating_sub(2)].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]))).filter_map(|c| c.ok()).collect();
            let tipo = e[0x42];
            if tipo == 0 {
                continue;
            }
            ole.entradas.push((nombre, tipo, u32_en(e, 0x74).unwrap_or(FIN_DE_CADENA), u64_en(e, 0x78).unwrap_or(0) & 0xFFFF_FFFF));
        }
        let mf = ole.cadena(minifat0, u64::MAX);
        ole.minifat = mf.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        if let Some(raiz) = ole.entradas.iter().find(|e| e.1 == 5).cloned() {
            ole.mini_flujo = ole.cadena(raiz.2, raiz.3);
        }
        Some(ole)
    }

    /// Los bytes de una cadena de sectores (hasta `tam`).
    fn cadena(&self, mut s: u32, tam: u64) -> Vec<u8> {
        let mut v = Vec::new();
        let mut guarda = 0;
        while s < 0xFFFF_FFFA && (v.len() as u64) < tam && guarda < 1_000_000 {
            let off = (s as usize + 1) * self.sector;
            match self.b.get(off..off + self.sector) {
                Some(x) => v.extend_from_slice(x),
                None => break,
            }
            s = *self.fat.get(s as usize).unwrap_or(&FIN_DE_CADENA);
            guarda += 1;
        }
        if tam != u64::MAX {
            v.truncate(tam as usize);
        }
        v
    }

    fn flujo(&self, nombre: &str) -> Option<Vec<u8>> {
        let e = self.entradas.iter().find(|e| e.1 == 2 && e.0 == nombre)?;
        if e.3 < self.corte {
            let mut v = Vec::new();
            let mut s = e.2;
            let mut guarda = 0;
            while s < 0xFFFF_FFFA && (v.len() as u64) < e.3 && guarda < 1_000_000 {
                let off = s as usize * self.mini;
                v.extend_from_slice(self.mini_flujo.get(off..off + self.mini)?);
                s = *self.minifat.get(s as usize).unwrap_or(&FIN_DE_CADENA);
                guarda += 1;
            }
            v.truncate(e.3 as usize);
            Some(v)
        } else {
            Some(self.cadena(e.2, e.3))
        }
    }
}

/// Las propiedades de un `SummaryInformation` (o `DocumentSummaryInformation`): pid → texto o fecha.
fn propiedades(b: &[u8]) -> Vec<(u32, String, Option<Fecha>)> {
    let mut v = Vec::new();
    let Some(off) = u32_en(b, 44).map(|x| x as usize) else { return v };
    let n = u32_en(b, off + 4).unwrap_or(0).min(1000) as usize;
    let mut pares = Vec::new();
    for k in 0..n {
        if let (Some(pid), Some(o)) = (u32_en(b, off + 8 + k * 8), u32_en(b, off + 12 + k * 8)) {
            pares.push((pid, off + o as usize));
        }
    }
    let codigo = pares.iter().find(|(p, _)| *p == 1).and_then(|(_, o)| u16_en(b, o + 4)).unwrap_or(1252);
    for (pid, o) in pares {
        let Some(tipo) = u32_en(b, o) else { continue };
        match tipo {
            30 => {
                let l = u32_en(b, o + 4).unwrap_or(0) as usize;
                if let Some(x) = b.get(o + 8..o + 8 + l.min(100_000)) {
                    let x: Vec<u8> = x.iter().copied().take_while(|c| *c != 0).collect();
                    let s = if codigo == 65001 { String::from_utf8_lossy(&x).into_owned() } else { crate::decodificar(&x, crate::Juego::Windows1252) };
                    v.push((pid, s.trim().to_string(), None));
                }
            }
            31 => {
                let l = u32_en(b, o + 4).unwrap_or(0) as usize;
                if let Some(x) = b.get(o + 8..o + 8 + (l * 2).min(200_000)) {
                    let s: String = char::decode_utf16(x.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])))
                        .filter_map(|c| c.ok())
                        .take_while(|c| *c != '\0')
                        .collect();
                    v.push((pid, s.trim().to_string(), None));
                }
            }
            64 => {
                if let Some(ft) = u64_en(b, o + 4).filter(|x| *x > 0) {
                    let minutos = (ft / 600_000_000) as i64 - 194_074_560;
                    v.push((pid, String::new(), Some(Fecha { minutos })));
                }
            }
            _ => {}
        }
    }
    v
}

/// La ficha de un archivo compuesto de OLE (`None` si no lo es).
pub fn ficha(bytes: &[u8]) -> Option<FichaOle> {
    let ole = Ole::abrir(bytes)?;
    let mut f = FichaOle { entradas: ole.entradas.iter().map(|e| e.0.clone()).collect(), ..Default::default() };
    if let Some(si) = ole.flujo("\u{5}SummaryInformation") {
        for (pid, s, fecha) in propiedades(&si) {
            match pid {
                2 => f.titulo = s,
                3 => f.asunto = s,
                4 => f.autor = s,
                12 => f.creado = fecha,
                13 => f.guardado = fecha,
                18 => f.aplicacion = s,
                _ => {}
            }
        }
    }
    if let Some(dsi) = ole.flujo("\u{5}DocumentSummaryInformation") {
        for (pid, s, _) in propiedades(&dsi) {
            if pid == 15 {
                f.empresa = s;
            }
        }
    }
    let carpetas: Vec<&str> = ole.entradas.iter().filter(|e| e.1 == 1).map(|e| e.0.trim()).collect();
    // La carpeta de la versión (MPXJ: «   114» MPP14, «   112» MPP12, «   19» MPP9, «   1» / «   8» MPP8).
    f.version = if carpetas.contains(&"114") || carpetas.contains(&"115") {
        "MPP14 (Project 2010 a 2024)".into()
    } else if carpetas.contains(&"112") || carpetas.contains(&"113") {
        "MPP12 (Project 2007)".into()
    } else if carpetas.contains(&"19") || carpetas.contains(&"111") {
        "MPP9 (Project 2000 a 2003)".into()
    } else if carpetas.contains(&"1") || carpetas.contains(&"8") {
        "MPP8 (Project 98)".into()
    } else {
        String::new()
    };
    Some(f)
}

// ----------------------------------------------------------------------------- el puente a MPXJ

/// Dónde están Java y MPXJ.
#[derive(Debug, Clone)]
pub struct Puente {
    pub java: PathBuf,
    pub classpath: String,
}

fn ejecutable(nombre: &str) -> String {
    if cfg!(windows) { format!("{nombre}.exe") } else { nombre.to_string() }
}

/// Java: `UCX_JAVA` (el ejecutable o su carpeta), `JAVA_HOME/bin/java` o `java` en el `PATH`.
pub fn buscar_java() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("UCX_JAVA") {
        let p = PathBuf::from(v);
        if p.is_dir() {
            for c in [p.join("bin").join(ejecutable("java")), p.join(ejecutable("java"))] {
                if c.is_file() {
                    return Some(c);
                }
            }
        }
        return p.is_file().then_some(p);
    }
    if let Some(h) = std::env::var_os("JAVA_HOME") {
        let c = PathBuf::from(h).join("bin").join(ejecutable("java"));
        if c.is_file() {
            return Some(c);
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(ejecutable("java"))).find(|c| c.is_file())
}

fn tiene_mpxj(d: &Path) -> bool {
    std::fs::read_dir(d)
        .map(|it| {
            it.filter_map(|e| e.ok()).any(|e| {
                let n = e.file_name().to_string_lossy().to_lowercase();
                n.starts_with("mpxj") && n.ends_with(".jar")
            })
        })
        .unwrap_or(false)
}

/// La carpeta con `mpxj.jar` y sus dependencias: `UCX_MPXJ_JAR` (el jar o su carpeta) o `tools/mpxj/lib`
/// junto al ejecutable, en la carpeta actual o en el repositorio.
pub fn buscar_mpxj() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("UCX_MPXJ_JAR") {
        let p = PathBuf::from(v);
        let d = if p.is_file() { p.parent().map(Path::to_path_buf)? } else { p };
        return tiene_mpxj(&d).then_some(d);
    }
    let mut candidatos = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        for a in exe.ancestors().skip(1).take(6) {
            candidatos.push(a.join("tools").join("mpxj").join("lib"));
            candidatos.push(a.join("mpxj").join("lib"));
        }
    }
    if let Ok(c) = std::env::current_dir() {
        for a in c.ancestors().take(4) {
            candidatos.push(a.join("tools").join("mpxj").join("lib"));
        }
    }
    candidatos.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/mpxj/lib"));
    candidatos.into_iter().find(|d| tiene_mpxj(d))
}

/// Java y MPXJ, o lo que falta y cómo ponerlo.
pub fn puente() -> Result<Puente, String> {
    let java = buscar_java();
    let mpxj = buscar_mpxj();
    match (java, mpxj) {
        (Some(java), Some(d)) => {
            let sep = if cfg!(windows) { ";" } else { ":" };
            let mut cp = d.join("*").to_string_lossy().into_owned();
            if let Some(extra) = std::env::var_os("UCX_MPXJ_CLASSPATH") {
                cp = format!("{}{sep}{cp}", extra.to_string_lossy());
            }
            Ok(Puente { java, classpath: cp })
        }
        (j, m) => {
            let mut falta = Vec::new();
            if j.is_none() {
                falta.push("Java 11 o posterior (no está en el PATH ni en UCX_JAVA / JAVA_HOME)");
            }
            if m.is_none() {
                falta.push("MPXJ (no está en UCX_MPXJ_JAR ni en tools/mpxj/lib)");
            }
            Err(format!(
                "Falta {}. Para activarlo: instala Java y ejecuta tools/mpxj/obtener.sh (descarga MPXJ en tools/mpxj/lib), \
                 o pon en UCX_MPXJ_JAR la ruta de mpxj.jar con sus dependencias en la misma carpeta. Mientras tanto, \
                 guarda el cronograma desde MS Project como XML (Archivo → Guardar como → XML), que se lee sin nada más",
                falta.join(" y ")
            ))
        }
    }
}

static CONTADOR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Pasa cualquier cronograma que lea MPXJ a MSPDI (los bytes del XML).
pub fn a_mspdi_con_mpxj(bytes: &[u8], nombre: Option<&str>) -> Result<Vec<u8>, String> {
    let pu = puente()?;
    let n = CONTADOR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ucx-mpxj-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("No se pudo crear la carpeta temporal: {e}"))?;
    let resultado = (|| {
        let ext = nombre.and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_else(|| "mpp".into());
        let entrada = dir.join(format!("entrada.{ext}"));
        let salida = dir.join("salida.xml");
        let fuente = dir.join("ConvertirMpp.java");
        std::fs::write(&entrada, bytes).map_err(|e| e.to_string())?;
        std::fs::write(&fuente, AYUDANTE).map_err(|e| e.to_string())?;
        let mut hijo = Command::new(&pu.java)
            .arg("-Djava.awt.headless=true")
            .arg("-cp")
            .arg(&pu.classpath)
            .arg(&fuente)
            .arg(&entrada)
            .arg(&salida)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("No se pudo ejecutar Java ({}): {e}", pu.java.display()))?;
        let limite = Instant::now() + Duration::from_secs(std::env::var("UCX_MPXJ_SEGUNDOS").ok().and_then(|s| s.parse().ok()).unwrap_or(180));
        let estado = loop {
            match hijo.try_wait() {
                Ok(Some(e)) => break e,
                Ok(None) if Instant::now() > limite => {
                    let _ = hijo.kill();
                    return Err("MPXJ tardó demasiado en leer el archivo".to_string());
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(40)),
                Err(e) => return Err(e.to_string()),
            }
        };
        let mut err = String::new();
        if let Some(mut s) = hijo.stderr.take() {
            use std::io::Read;
            let _ = s.read_to_string(&mut err);
        }
        // Lo que MPXJ dice de verdad (sin los avisos de Java ni de Log4j).
        let motivo: String = err
            .lines()
            .filter(|l| !l.starts_with("Picked up ") && !l.contains("Log4j") && !l.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(300)
            .collect();
        match estado.code() {
            Some(0) => std::fs::read(&salida).map_err(|e| format!("MPXJ no escribió el XML: {e}")),
            Some(4) => Err("El archivo de Project tiene contraseña".into()),
            _ => Err(format!("MPXJ no pudo leer el archivo: {}", if motivo.is_empty() { "sin motivo".into() } else { motivo })),
        }
    })();
    let _ = std::fs::remove_dir_all(&dir);
    resultado
}

/// Un cronograma leído por MPXJ (pasado a MSPDI y leído con el lector propio).
pub fn con_mpxj(bytes: &[u8], nombre: Option<&str>, formato: Formato) -> Result<Proyecto, String> {
    let xml = a_mspdi_con_mpxj(bytes, nombre)?;
    let mut p = crate::mspdi::leer(&xml, nombre)?;
    let ext = nombre.and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase());
    p.formato = formato;
    p.origen = match formato {
        Formato::Mpx => "MS Project (.mpx, con MPXJ)".into(),
        _ => format!("MS Project (.{}, con MPXJ)", ext.unwrap_or_else(|| "mpp".into())),
    };
    if p.titulo == "project" || p.titulo == "entrada" {
        p.titulo = crate::base(nombre);
    }
    Ok(p)
}

/// **Lee un `.mpp` / `.mpt`**: con MPXJ si se puede; si no, un error que dice qué es el archivo (su ficha)
/// y cómo activar la lectura.
pub fn leer(bytes: &[u8], nombre: Option<&str>) -> Result<Proyecto, String> {
    let f = ficha(bytes).ok_or("No es un archivo compuesto de OLE (no es un .mpp)")?;
    let es_project = f.entradas.iter().any(|e| e.starts_with("   ") || e.contains("TBkndTask") || e == "Props")
        || f.aplicacion.to_lowercase().contains("project");
    if !es_project && !f.entradas.is_empty() {
        return Err(format!(
            "Es un archivo de Office antiguo ({}), no un cronograma de MS Project",
            if f.aplicacion.is_empty() { "OLE".to_string() } else { f.aplicacion.clone() }
        ));
    }
    let completar = |mut p: Proyecto| {
        if (p.titulo.is_empty() || p.titulo == crate::base(nombre)) && !f.titulo.is_empty() {
            p.titulo = f.titulo.clone();
        }
        if p.autor.is_empty() {
            p.autor = f.autor.clone();
        }
        p
    };
    // Primero el lector propio (sin Java, en todas las plataformas); MPXJ solo si ese no puede y está.
    let propio = match crate::lector::leer(bytes, nombre) {
        Ok(p) => return Ok(completar(p)),
        Err(e) => e,
    };
    if puente().is_err() {
        let quien = f.describir();
        return Err(format!(
            "Este .mpp{} no se pudo leer: {propio}",
            if quien.is_empty() { String::new() } else { format!(" ({quien})") }
        ));
    }
    match con_mpxj(bytes, nombre, Formato::Mpp) {
        Ok(p) => Ok(completar(p)),
        Err(e) => {
            let quien = f.describir();
            Err(format!(
                "Este .mpp{} no se pudo leer: {propio} (MPXJ tampoco pudo: {e})",
                if quien.is_empty() { String::new() } else { format!(" ({quien})") }
            ))
        }
    }
}
