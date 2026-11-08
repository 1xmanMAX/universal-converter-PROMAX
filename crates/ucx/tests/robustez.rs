//! **Robustez**: ningún archivo, por roto que esté, debe tumbar ni colgar el conversor.
//!
//! * `fijos_a_todos_los_destinos` (rápida, siempre): los archivos pequeños de `pruebas/archivos` y
//!   `pruebas/corpus/fijos` a cada destino válido; ninguno puede entrar en pánico ni pasar del
//!   tiempo límite. Los fallos (`Err`) se cuentan pero no rompen la prueba: un archivo vacío o
//!   cifrado sin contraseña *debe* dar `Err`.
//! * `fijos_rotos_sin_panico` (rápida, siempre): unas pocas variantes truncadas y con bytes
//!   cambiados de cada archivo a PDF y a texto (los dos caminos de lectura).
//! * `fuzz_truncar_y_voltear` (`--ignored`): muchas variantes a todos los destinos, cada una con la
//!   CLI en un proceso que se mata al pasar del límite (si no está la CLI, en un hilo). Variables:
//!   `UCX_FUZZ_DIR` (por defecto los fijos), `UCX_FUZZ_CORTES` (24), `UCX_FUZZ_VOLTEOS` (24),
//!   `UCX_TIEMPO_MAX` (30 s), `UCX_FUZZ_TSV` (dónde escribir cada caso grave), `UCX_BIN`,
//!   `UCX_FUZZ_MODO` (`proceso` | `hilo`), `UCX_FUZZ_GUARDAR` (carpeta donde copiar cada
//!   entrada que da pánico o se cuelga, para reproducirla con `ucx ENTRADA SALIDA`).
//!
//! En un hilo, un cuelgue no se puede matar: el hilo sigue gastando CPU y memoria. Por eso las
//! pruebas rápidas paran en el primer cuelgue y los casos de [`CONOCIDOS`] ni se ejecutan.
//!
//! ```text
//! CARGO_TARGET_DIR=target/agente-qa cargo test --release -p ucx --test robustez -- --include-ignored --nocapture
//! ```

mod comun;

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use comun::*;
use ucx::Formato;

/// Cuelgues y pánicos conocidos, aún sin arreglar (ver docs/calidad.md): estos archivos no se
/// ejecutan en las pruebas rápidas (un cuelgue en un hilo no se puede parar). Quitar el nombre de
/// aquí cuando se arregle el fallo.
const CONOCIDOS: &[&str] = &[
    // B1: una hoja con celdas en A1048576 y XFD1 se pagina celda a celda (millones de páginas).
    "hoja_esquinas.xlsx",
    // B2: MediaBox de 200 000 pt → pánico en vello_common al pasar a PNG.
    "mediabox_ancho.pdf",
    // B3: w:gridSpan="99999999999" → reserva de 400 GB (aborta el proceso; no se puede atrapar).
    "gridspan_enorme.docx",
    // B7: w:pgSz w:w="-1" → pánico de f32::clamp en ucx-pdf/src/analisis.rs (márgenes).
    "pgsz_negativo.docx",
];

fn fijos() -> Vec<PathBuf> {
    let r = raiz();
    let mut v = archivos_de(&r.join("pruebas/archivos"));
    v.extend(archivos_de(&r.join("pruebas/corpus/fijos")));
    v.retain(|p| std::fs::metadata(p).is_ok_and(|m| m.len() <= 200 * 1024));
    v
}

fn conocido(nombre: &str) -> bool {
    CONOCIDOS.contains(&nombre)
}

fn limite() -> Duration {
    Duration::from_secs(std::env::var("UCX_TIEMPO_MAX").ok().and_then(|s| s.parse().ok()).unwrap_or(30))
}

#[test]
fn fijos_a_todos_los_destinos() {
    let mut graves = Vec::new();
    let (mut bien, mut fallos) = (0, 0);
    'archivos: for p in fijos() {
        let nombre = p.file_name().unwrap().to_string_lossy().into_owned();
        if conocido(&nombre) {
            eprintln!("OMITIDO {nombre} (fallo conocido)");
            continue;
        }
        let datos = std::fs::read(&p).unwrap();
        let Some(origen) = Formato::detectar(&datos, Some(&nombre)) else { continue };
        for d in ucx::destinos_de(origen) {
            let (e, t, _) = convertir_con_limite(datos.clone(), nombre.clone(), d, opciones_para(&nombre), limite());
            match &e {
                Estado::Bien(_) => bien += 1,
                Estado::Fallo(m) => {
                    fallos += 1;
                    eprintln!("FALLO {nombre} → {}: {m}", d.extension());
                }
                _ => {
                    eprintln!("{} {nombre} → {} ({} ms): {e:?}", e.etiqueta(), d.extension(), t.as_millis());
                    graves.push(format!("{nombre} → {}: {e:?}", d.extension()));
                    if matches!(e, Estado::Tiempo) {
                        break 'archivos;
                    }
                }
            }
        }
    }
    eprintln!("{bien} bien, {fallos} con Err, {} graves", graves.len());
    assert!(bien > 0, "no se encontró ningún archivo de prueba");
    assert!(graves.is_empty(), "pánicos o cuelgues:\n{}", graves.join("\n"));
}

#[test]
fn fijos_rotos_sin_panico() {
    let mut graves = Vec::new();
    let mut n = 0;
    'archivos: for p in fijos() {
        let nombre = p.file_name().unwrap().to_string_lossy().into_owned();
        if conocido(&nombre) {
            continue;
        }
        let datos = std::fs::read(&p).unwrap();
        for (etiqueta, roto) in mutaciones(&datos, 4, 3, datos.len() as u64) {
            for d in [Formato::Pdf, Formato::Texto] {
                n += 1;
                let (e, _, _) = convertir_con_limite(roto.clone(), nombre.clone(), d, opciones_para(&nombre), limite());
                if e.es_grave() {
                    graves.push(format!("{nombre} [{etiqueta}] → {}: {e:?}", d.extension()));
                    if matches!(e, Estado::Tiempo) {
                        break 'archivos;
                    }
                }
            }
        }
    }
    eprintln!("{n} variantes rotas, {} graves", graves.len());
    assert!(graves.is_empty(), "pánicos o cuelgues con archivos rotos:\n{}", graves.join("\n"));
}

#[test]
#[ignore = "larga: cientos de variantes por archivo"]
fn fuzz_truncar_y_voltear() {
    let dir = std::env::var_os("UCX_FUZZ_DIR").map(PathBuf::from);
    let archivos: Vec<PathBuf> = match &dir {
        Some(d) => archivos_de(d).into_iter().filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() <= 300 * 1024)).collect(),
        None => fijos(),
    };
    let cortes = std::env::var("UCX_FUZZ_CORTES").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
    let volteos = std::env::var("UCX_FUZZ_VOLTEOS").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
    let bin = cli();
    let por_proceso = std::env::var("UCX_FUZZ_MODO").map(|m| m != "hilo").unwrap_or(true) && bin.exists();
    let tmp = std::env::temp_dir().join(format!("ucx-fuzz-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let guardar = std::env::var_os("UCX_FUZZ_GUARDAR").map(PathBuf::from);
    let mut tsv = std::env::var_os("UCX_FUZZ_TSV").and_then(|p| std::fs::File::create(p).ok());
    let (mut n, mut errs, mut colgados_en_hilo) = (0usize, 0usize, 0usize);
    let mut graves: Vec<String> = Vec::new();
    eprintln!("modo: {}", if por_proceso { "proceso" } else { "hilo" });
    for p in archivos {
        let nombre = p.file_name().unwrap().to_string_lossy().into_owned();
        // Los conocidos se saltan siempre: en un proceso no tumban el arnés, pero cada variante
        // agota el tiempo o la memoria de la máquina (B1 llega a varios GB).
        if conocido(&nombre) {
            continue;
        }
        let datos = std::fs::read(&p).unwrap();
        let Some(origen) = Formato::detectar(&datos, Some(&nombre)) else { continue };
        let destinos = ucx::destinos_de(origen);
        for (etiqueta, roto) in mutaciones(&datos, cortes, volteos, 0x9E37_79B9 ^ datos.len() as u64) {
            let entrada = tmp.join(&nombre);
            if por_proceso {
                std::fs::write(&entrada, &roto).unwrap();
            }
            for &d in &destinos {
                n += 1;
                let (estado, ms, msg) = if por_proceso {
                    let salida = tmp.join(format!("salida.{}", ext_cli(d)));
                    let r = cli_con_limite(&bin, &entrada, &salida, opciones_para(&nombre).contrasena.as_deref(), limite());
                    let _ = std::fs::remove_file(&salida);
                    (r.estado, r.ms, r.mensaje)
                } else {
                    let (e, t, _) = convertir_con_limite(roto.clone(), nombre.clone(), d, opciones_para(&nombre), limite());
                    if matches!(e, Estado::Tiempo) {
                        colgados_en_hilo += 1;
                    }
                    let m = match &e {
                        Estado::Fallo(m) | Estado::Panico(m) => m.clone(),
                        _ => String::new(),
                    };
                    (e.etiqueta().to_string(), t.as_millis(), m)
                };
                match estado.as_str() {
                    "FALLO" => errs += 1,
                    "BIEN" => {}
                    _ => {
                        let l = format!("{estado}\t{nombre}\t{etiqueta}\t{}\t{ms}\t{}", d.extension(), msg.replace(['\t', '\n'], " "));
                        eprintln!("{l}");
                        if let Some(f) = tsv.as_mut() {
                            let _ = writeln!(f, "{l}");
                        }
                        graves.push(l);
                        if let Some(g) = &guardar {
                            let _ = std::fs::create_dir_all(g);
                            let limpio: String = etiqueta.chars().map(|c| if c.is_ascii_alphanumeric() || c == '@' { c } else { '_' }).collect();
                            let _ = std::fs::write(g.join(format!("{limpio}-{nombre}")), &roto);
                        }
                    }
                }
            }
            // En un hilo, un cuelgue sigue gastando CPU y memoria: con varios, parar.
            if colgados_en_hilo >= 3 {
                break;
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    eprintln!("{n} conversiones de variantes rotas: {errs} Err, {} pánicos/cuelgues", graves.len());
    assert!(graves.is_empty(), "{} pánicos o cuelgues (ver arriba)", graves.len());
}
