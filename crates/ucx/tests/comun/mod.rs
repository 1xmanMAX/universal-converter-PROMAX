//! Lo que comparten las pruebas de calidad: convertir con tiempo límite y sin dejar que un pánico
//! tumbe el arnés, mutar archivos para la prueba de robustez y leer los archivos de prueba.

#![allow(dead_code)]

use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Once, mpsc};
use std::time::{Duration, Instant};

use ucx::{Formato, Opciones};

/// Cómo acabó una conversión.
#[derive(Debug, Clone)]
pub enum Estado {
    /// Bien: bytes de la salida.
    Bien(usize),
    /// `Err` del conversor (lo correcto ante un archivo roto).
    Fallo(String),
    /// Pánico: mensaje y sitio (`archivo:línea:columna`).
    Panico(String),
    /// No terminó en el tiempo dado (posible bucle infinito).
    Tiempo,
}

impl Estado {
    pub fn etiqueta(&self) -> &'static str {
        match self {
            Estado::Bien(_) => "BIEN",
            Estado::Fallo(_) => "FALLO",
            Estado::Panico(_) => "PANICO",
            Estado::Tiempo => "TIEMPO",
        }
    }
    pub fn es_grave(&self) -> bool {
        matches!(self, Estado::Panico(_) | Estado::Tiempo)
    }
}

/// Sitio y mensaje de los pánicos recientes (los de los hilos de rayon también).
static PANICOS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static GANCHO: Once = Once::new();

/// Un gancho de pánico que guarda dónde fue en vez de ensuciar la salida con cientos de trazas.
pub fn instalar_gancho() {
    GANCHO.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let sitio = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
            let msg = mensaje_de(info.payload());
            let mut v = PANICOS.lock().unwrap_or_else(|e| e.into_inner());
            v.push(format!("{msg} @ {sitio}"));
            if v.len() > 64 {
                v.remove(0);
            }
        }));
    });
}

fn mensaje_de(p: &(dyn Any + Send)) -> String {
    p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "(pánico sin mensaje)".into())
}

/// El sitio del último pánico con ese mensaje.
fn sitio_de(msg: &str) -> String {
    let v = PANICOS.lock().unwrap_or_else(|e| e.into_inner());
    v.iter().rev().find(|s| s.starts_with(msg)).cloned().unwrap_or_else(|| msg.to_string())
}

/// `ucx::convertir` en un hilo aparte, con `catch_unwind` y tiempo límite. Si se pasa del tiempo,
/// el hilo se abandona (no se puede matar) y se devuelve [`Estado::Tiempo`].
pub fn convertir_con_limite(bytes: Vec<u8>, nombre: String, destino: Formato, op: Opciones, limite: Duration) -> (Estado, Duration, Option<Vec<u8>>) {
    instalar_gancho();
    let (tx, rx) = mpsc::channel();
    let t0 = Instant::now();
    let _ = std::thread::Builder::new().name(format!("qa-{nombre}")).stack_size(64 << 20).spawn(move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ucx::convertir(&bytes, Some(&nombre), destino, &op)));
        let _ = tx.send(r);
    });
    match rx.recv_timeout(limite) {
        Ok(Ok(Ok(salida))) => (Estado::Bien(salida.len()), t0.elapsed(), Some(salida)),
        Ok(Ok(Err(e))) => (Estado::Fallo(e.to_string()), t0.elapsed(), None),
        Ok(Err(p)) => (Estado::Panico(sitio_de(&mensaje_de(&*p))), t0.elapsed(), None),
        Err(mpsc::RecvTimeoutError::Timeout) => (Estado::Tiempo, t0.elapsed(), None),
        Err(mpsc::RecvTimeoutError::Disconnected) => (Estado::Panico("el hilo murió sin responder".into()), t0.elapsed(), None),
    }
}

/// Raíz del repositorio.
pub fn raiz() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// Todos los archivos (recursivamente) de una carpeta, ordenados.
pub fn archivos_de(dir: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let mut pila = vec![dir.to_path_buf()];
    while let Some(d) = pila.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                pila.push(p);
            } else {
                v.push(p);
            }
        }
    }
    v.sort();
    v
}

/// La extensión con la que la CLI reconoce el destino (`xml` no basta para MSPDI).
pub fn ext_cli(f: Formato) -> &'static str {
    if f == Formato::Mspdi { "mspdi" } else { f.extension() }
}

/// Opciones para un archivo del corpus: los cifrados de prueba llevan la contraseña `qa`.
pub fn opciones_para(nombre: &str) -> Opciones {
    let mut op = Opciones::default();
    if nombre.contains("usuario_qa") {
        op.contrasena = Some("qa".into());
    }
    op
}

/// Generador pseudoaleatorio pequeño y reproducible (xorshift).
pub struct Azar(u64);
impl Azar {
    pub fn new(semilla: u64) -> Self {
        Azar(semilla.max(1))
    }
    pub fn sig(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn hasta(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.sig() % n as u64) as usize }
    }
}

/// Variantes rotas de un archivo: truncado en `cortes` sitios y con bytes volteados (`volteos`
/// variantes de 1 a 16 bytes). Para un ZIP (Office) también rompe las partes XML de dentro y lo
/// vuelve a empaquetar, para que el daño llegue a los lectores y no se quede en el ZIP.
pub fn mutaciones(datos: &[u8], cortes: usize, volteos: usize, semilla: u64) -> Vec<(String, Vec<u8>)> {
    let mut v = Vec::new();
    let n = datos.len();
    let mut offs: Vec<usize> = (0..cortes).map(|i| n * i / cortes.max(1)).chain([1, 4, 9, 64, n.saturating_sub(1), n.saturating_sub(30)]).filter(|&o| o < n).collect();
    offs.sort();
    offs.dedup();
    for o in offs {
        v.push((format!("truncado@{o}"), datos[..o].to_vec()));
    }
    let mut az = Azar::new(semilla);
    for i in 0..volteos {
        let mut d = datos.to_vec();
        let k = 1 + az.hasta(16);
        for _ in 0..k {
            let p = az.hasta(n);
            if let Some(b) = d.get_mut(p) {
                *b ^= 1 << az.hasta(8);
                if az.hasta(4) == 0 {
                    *b = [0x00, 0xFF, b'(', b'[', b'<', b'0', b'9', b'-'][az.hasta(8)];
                }
            }
        }
        v.push((format!("volteo{i}x{k}"), d));
    }
    if datos.starts_with(b"PK\x03\x04") {
        v.extend(mutaciones_zip(datos, &mut az, volteos));
    }
    v
}

fn mutaciones_zip(datos: &[u8], az: &mut Azar, n: usize) -> Vec<(String, Vec<u8>)> {
    use std::io::{Read, Write};
    let Ok(mut z) = zip::ZipArchive::new(std::io::Cursor::new(datos)) else { return vec![] };
    let mut partes: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..z.len() {
        let Ok(mut f) = z.by_index(i) else { return vec![] };
        let mut b = Vec::new();
        if f.read_to_end(&mut b).is_err() {
            return vec![];
        }
        partes.push((f.name().to_string(), b));
    }
    let xml: Vec<usize> = partes.iter().enumerate().filter(|(_, (n, _))| n.ends_with(".xml") || n.ends_with(".rels")).map(|(i, _)| i).collect();
    if xml.is_empty() {
        return vec![];
    }
    let mut v = Vec::new();
    for k in 0..n {
        let mut ps = partes.clone();
        let cual = xml[az.hasta(xml.len())];
        let (nombre, cont) = &mut ps[cual];
        let etiqueta = match k % 4 {
            0 => {
                let c = az.hasta(cont.len());
                cont.truncate(c);
                format!("zip:{nombre}:truncado@{c}")
            }
            1 => {
                // Números enormes, negativos o vacíos en los atributos (anchos, tamaños, índices).
                let s = String::from_utf8_lossy(cont).into_owned();
                let mut az2 = Azar::new(az.sig());
                let r = s.split('"').enumerate().map(|(i, t)| if i % 2 == 1 && t.parse::<f64>().is_ok() && az2.hasta(3) == 0 { ["-1", "0", "99999999999", "1e309", "", "NaN"][az2.hasta(6)].to_string() } else { t.to_string() }).collect::<Vec<_>>().join("\"");
                *cont = r.into_bytes();
                format!("zip:{nombre}:numeros")
            }
            2 => {
                cont.clear();
                format!("zip:{nombre}:vacio")
            }
            _ => {
                for _ in 0..8 {
                    let p = az.hasta(cont.len());
                    if let Some(b) = cont.get_mut(p) {
                        *b = [b'<', b'>', b'"', b'&', 0, 0xC3][az.hasta(6)];
                    }
                }
                format!("zip:{nombre}:bytes")
            }
        };
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            for (n, d) in &ps {
                if w.start_file(n.as_str(), o).is_err() || w.write_all(d).is_err() {
                    return v;
                }
            }
            if w.finish().is_err() {
                return v;
            }
        }
        v.push((etiqueta, buf.into_inner()));
    }
    v
}

/// Lo que dice una conversión hecha con la CLI en un proceso aparte.
pub struct ResultadoCli {
    /// BIEN, FALLO, PANICO (código 101, «panicked at» o una señal) o TIEMPO.
    pub estado: String,
    pub ms: u128,
    /// Memoria pico (VmHWM de /proc) en kB, leída mientras corre.
    pub vmhwm: Option<u64>,
    pub mensaje: String,
}

fn vmhwm(pid: u32) -> Option<u64> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    s.lines().find(|l| l.starts_with("VmHWM:"))?.split_whitespace().nth(1)?.parse().ok()
}

/// La CLI que se usa por defecto: `UCX_BIN` o `target/agente-qa/release/ucx`.
pub fn cli() -> PathBuf {
    std::env::var_os("UCX_BIN").map(PathBuf::from).unwrap_or_else(|| raiz().join("target/agente-qa/release/ucx"))
}

/// `ucx ENTRADA SALIDA` en un proceso que se mata si pasa del límite: un cuelgue o un pánico no
/// afectan al arnés y se mide la memoria pico.
pub fn cli_con_limite(bin: &Path, entrada: &Path, salida: &Path, contrasena: Option<&str>, limite: Duration) -> ResultadoCli {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut c = Command::new(bin);
    c.arg(entrada).arg(salida).stdout(Stdio::null()).stderr(Stdio::piped()).env("RUST_BACKTRACE", "0");
    if let Some(pw) = contrasena {
        c.arg("--contrasena").arg(pw);
    }
    let t0 = Instant::now();
    let mut hijo = match c.spawn() {
        Ok(h) => h,
        Err(e) => return ResultadoCli { estado: "FALLO".into(), ms: 0, vmhwm: None, mensaje: format!("no arranca {}: {e}", bin.display()) },
    };
    let pid = hijo.id();
    let mut pico = None;
    // stderr en otro hilo, para que el hijo no se bloquee con la tubería llena.
    let mut err = hijo.stderr.take().unwrap();
    let lector = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = err.read_to_string(&mut s);
        s
    });
    let fin = loop {
        if let Some(m) = vmhwm(pid) {
            pico = Some(m);
        }
        match hijo.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if t0.elapsed() > limite => {
                let _ = hijo.kill();
                let _ = hijo.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => break None,
        }
    };
    let ms = t0.elapsed().as_millis();
    let stderr = lector.join().unwrap_or_default();
    let una_linea = |s: &str| s.replace(['\n', '\t'], " ").chars().take(400).collect::<String>();
    let (estado, mensaje) = match fin {
        None => ("TIEMPO".to_string(), format!("> {} s", limite.as_secs())),
        Some(st) if st.success() => ("BIEN".to_string(), String::new()),
        Some(st) if st.code() == Some(101) || stderr.contains("panicked at") => {
            ("PANICO".to_string(), una_linea(&stderr.lines().skip_while(|l| !l.contains("panicked")).take(3).collect::<Vec<_>>().join(" | ")))
        }
        Some(st) if st.code().is_none() => ("PANICO".to_string(), format!("señal ({st}) {}", una_linea(&stderr))),
        Some(_) => ("FALLO".to_string(), una_linea(stderr.trim().trim_start_matches("✘ "))),
    };
    ResultadoCli { estado, ms, vmhwm: pico, mensaje }
}
