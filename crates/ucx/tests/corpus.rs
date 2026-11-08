//! **Arnés del corpus**: cada archivo de una carpeta a cada destino que admite su formato.
//!
//! ```text
//! CARGO_TARGET_DIR=target/agente-qa cargo build --release -p ucx-cli
//! UCX_CORPUS=/ruta/al/corpus UCX_RESULTADOS=/ruta/resultados.tsv \
//!   CARGO_TARGET_DIR=target/agente-qa cargo test --release -p ucx --test corpus -- --ignored --nocapture
//! ```
//!
//! Variables:
//! * `UCX_CORPUS` (obligatoria): carpeta con los archivos (se recorre entera).
//! * `UCX_RESULTADOS`: TSV de salida (por defecto `<corpus>/../resultados.tsv`).
//! * `UCX_MODO`: `proceso` (por defecto: la CLI `ucx` por conversión, con memoria pico VmHWM) o
//!   `hilo` (`ucx::convertir` en un hilo con `catch_unwind`, sin memoria).
//! * `UCX_BIN`: la CLI (por defecto `target/agente-qa/release/ucx`).
//! * `UCX_TIEMPO_MAX`: segundos por conversión (30).
//! * `UCX_HILOS`: conversiones a la vez (2).
//! * `UCX_VALIDAR`: `0` para no validar las salidas con `pruebas/corpus/validar.py`.
//! * `UCX_GUARDAR`: carpeta donde dejar las salidas (si no, se borran tras validarlas).
//! * `UCX_FILTRO`: solo los archivos cuyo nombre contenga esto.
//!
//! Columnas del TSV: archivo, origen, destino, estado (BIEN/FALLO/PANICO/TIEMPO/INVALIDO), ms,
//! bytes de salida, VmHWM en kB, páginas de entrada (PDF), validación, mensaje.

mod comun;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use comun::*;
use ucx::Formato;

struct Trabajo {
    archivo: PathBuf,
    origen: Formato,
    destino: Formato,
    paginas: Option<u32>,
}

struct Fila {
    estado: String,
    ms: u128,
    bytes: usize,
    vmhwm: Option<u64>,
    validacion: String,
    mensaje: String,
}

fn paginas_pdf(p: &Path) -> Option<u32> {
    let o = Command::new("pdfinfo").arg(p).output().ok()?;
    String::from_utf8_lossy(&o.stdout).lines().find(|l| l.starts_with("Pages:"))?.split_whitespace().last()?.parse().ok()
}

fn validar(tipo: &str, salida: &Path) -> String {
    let guion = raiz().join("pruebas/corpus/validar.py");
    match Command::new("python3").arg("-I").arg(guion).arg(tipo).arg(salida).output() {
        Ok(o) => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        Err(e) => format!("ERR no se pudo validar: {e}"),
    }
}

/// Una conversión con la CLI en un proceso aparte.
fn por_proceso(bin: &Path, t: &Trabajo, salida: &Path, limite: Duration) -> Fila {
    let nombre = t.archivo.file_name().unwrap().to_string_lossy().into_owned();
    let r = cli_con_limite(bin, &t.archivo, salida, opciones_para(&nombre).contrasena.as_deref(), limite);
    let bytes = std::fs::metadata(salida).map(|m| m.len() as usize).unwrap_or(0);
    Fila { estado: r.estado, ms: r.ms, bytes, vmhwm: r.vmhwm, validacion: String::new(), mensaje: r.mensaje }
}

/// Una conversión en este proceso (hilo con `catch_unwind`).
fn por_hilo(t: &Trabajo, salida: &Path, limite: Duration) -> Fila {
    let nombre = t.archivo.file_name().unwrap().to_string_lossy().into_owned();
    let datos = std::fs::read(&t.archivo).unwrap_or_default();
    let (e, d, out) = convertir_con_limite(datos, t.archivo.to_string_lossy().into_owned(), t.destino, opciones_para(&nombre), limite);
    if let Some(o) = &out {
        let _ = std::fs::write(salida, o);
    }
    let mensaje = match &e {
        Estado::Fallo(m) | Estado::Panico(m) => m.replace(['\n', '\t'], " "),
        _ => String::new(),
    };
    Fila { estado: e.etiqueta().into(), ms: d.as_millis(), bytes: out.map(|o| o.len()).unwrap_or(0), vmhwm: None, validacion: String::new(), mensaje }
}

#[test]
#[ignore = "necesita UCX_CORPUS (ver docs/calidad.md)"]
fn corpus_completo() {
    let Some(dir) = std::env::var_os("UCX_CORPUS").map(PathBuf::from) else {
        eprintln!("UCX_CORPUS no está definida: nada que hacer");
        return;
    };
    let resultados = std::env::var_os("UCX_RESULTADOS").map(PathBuf::from).unwrap_or_else(|| dir.join("../resultados.tsv"));
    let modo_hilo = std::env::var("UCX_MODO").is_ok_and(|m| m == "hilo");
    let bin = std::env::var_os("UCX_BIN").map(PathBuf::from).unwrap_or_else(|| raiz().join("target/agente-qa/release/ucx"));
    assert!(modo_hilo || bin.exists(), "no está la CLI en {} (cargo build --release -p ucx-cli)", bin.display());
    let limite = Duration::from_secs(std::env::var("UCX_TIEMPO_MAX").ok().and_then(|s| s.parse().ok()).unwrap_or(30));
    let hilos: usize = std::env::var("UCX_HILOS").ok().and_then(|s| s.parse().ok()).unwrap_or(2);
    let validar_salidas = std::env::var("UCX_VALIDAR").map(|v| v != "0").unwrap_or(true);
    let guardar = std::env::var_os("UCX_GUARDAR").map(PathBuf::from);
    let filtro = std::env::var("UCX_FILTRO").unwrap_or_default();
    let tmp = std::env::temp_dir().join(format!("ucx-qa-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();

    let mut trabajos = Vec::new();
    let mut sin_formato = Vec::new();
    for a in archivos_de(&dir) {
        let nombre = a.file_name().unwrap().to_string_lossy().into_owned();
        if !nombre.contains(&filtro) || nombre.starts_with('.') {
            continue;
        }
        let cabeza = std::fs::read(&a).unwrap_or_default();
        let origen = Formato::detectar(&cabeza, Some(&nombre));
        let destinos = origen.map(ucx::destinos_de).unwrap_or_default();
        if destinos.is_empty() {
            sin_formato.push(format!("{nombre}: {}", origen.map(|f| f.extension()).unwrap_or("desconocido")));
            continue;
        }
        let paginas = if origen == Some(Formato::Pdf) { paginas_pdf(&a) } else { None };
        for d in destinos {
            trabajos.push(Trabajo { archivo: a.clone(), origen: origen.unwrap(), destino: d, paginas });
        }
    }
    eprintln!("{} conversiones; sin destino: {sin_formato:?}", trabajos.len());

    let cola = Arc::new(Mutex::new(trabajos.into_iter().enumerate().collect::<Vec<_>>()));
    let tsv = Arc::new(Mutex::new(std::fs::File::create(&resultados).unwrap()));
    writeln!(tsv.lock().unwrap(), "archivo\torigen\tdestino\testado\tms\tbytes\tvmhwm_kb\tpaginas_entrada\tvalidacion\tmensaje").unwrap();
    for s in &sin_formato {
        writeln!(tsv.lock().unwrap(), "{s}\t-\t-\tSIN_DESTINO\t0\t0\t\t\t\t").unwrap();
    }
    let graves = Arc::new(Mutex::new(Vec::<String>::new()));
    std::thread::scope(|s| {
        for _ in 0..hilos {
            let (cola, tsv, graves, tmp, bin, guardar) = (cola.clone(), tsv.clone(), graves.clone(), tmp.clone(), bin.clone(), guardar.clone());
            s.spawn(move || {
                loop {
                    let Some((i, t)) = cola.lock().unwrap().pop() else { break };
                    let nombre = t.archivo.file_name().unwrap().to_string_lossy().into_owned();
                    let salida = tmp.join(format!("{i}-salida.{}", ext_cli(t.destino)));
                    let mut f = if modo_hilo { por_hilo(&t, &salida, limite) } else { por_proceso(&bin, &t, &salida, limite) };
                    if f.estado == "BIEN" && validar_salidas {
                        f.validacion = validar(ext_cli(t.destino), &salida);
                        if !f.validacion.starts_with("OK") {
                            f.estado = "INVALIDO".into();
                        }
                    }
                    if let (Some(g), true) = (&guardar, f.estado == "BIEN" || f.estado == "INVALIDO") {
                        let _ = std::fs::create_dir_all(g);
                        let _ = std::fs::copy(&salida, g.join(format!("{nombre}.{}", ext_cli(t.destino))));
                    }
                    let _ = std::fs::remove_file(&salida);
                    let linea = format!(
                        "{nombre}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                        t.origen.extension(),
                        ext_cli(t.destino),
                        f.estado,
                        f.ms,
                        f.bytes,
                        f.vmhwm.map(|m| m.to_string()).unwrap_or_default(),
                        t.paginas.map(|p| p.to_string()).unwrap_or_default(),
                        f.validacion.replace('\t', " "),
                        f.mensaje
                    );
                    eprintln!("{linea}");
                    writeln!(tsv.lock().unwrap(), "{linea}").unwrap();
                    if f.estado == "PANICO" || f.estado == "TIEMPO" {
                        graves.lock().unwrap().push(linea);
                    }
                }
            });
        }
    });
    let _ = std::fs::remove_dir_all(&tmp);
    let g = graves.lock().unwrap();
    eprintln!("\nresultados en {}\n{} pánicos/tiempos agotados", resultados.display(), g.len());
    for l in g.iter() {
        eprintln!("  {l}");
    }
}
